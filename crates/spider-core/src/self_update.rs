//! Installs a newer release in place, for the formats that can update
//! themselves: the AppImage, the Windows installer and the macOS app.
//! Everything else (Flatpak, .deb/.rpm, Homebrew, winget, Scoop) is left to
//! its package manager, and a copy from `get.sh` / `get.ps1` is updated by
//! running that command again.
//!
//! Every download is checked against the release's `SHA256SUMS` before
//! anything is replaced.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::update::{Asset, Release};
use crate::{Error, Result};

/// The checksums file every release carries.
pub const CHECKSUMS: &str = "SHA256SUMS";

/// How this copy of Spider was installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Install {
    /// An AppImage at this path (`$APPIMAGE`).
    AppImage(PathBuf),
    /// Installed by the Windows installer into this folder.
    WindowsInstaller(PathBuf),
    /// A `Spider.app` bundle at this path.
    MacApp(PathBuf),
    /// Installed per user by `get.sh` (Linux) or `get.ps1` (Windows); the
    /// path is the program (`~/.local/bin/spider`, `%LOCALAPPDATA%\Spider\spider.exe`).
    Script(PathBuf),
    /// Updated by something else; the name says by what.
    Managed(&'static str),
}

impl Install {
    /// How the running program was installed.
    pub fn current() -> Install {
        let exe = std::env::current_exe().unwrap_or_default();
        detect(
            &exe,
            std::env::var_os("APPIMAGE").map(PathBuf::from).as_deref(),
            std::env::var_os("FLATPAK_ID").is_some(),
        )
    }

    /// Whether Spider can install the update by itself.
    pub fn can_update(&self) -> bool {
        match self {
            Install::Managed(_) => false,
            Install::Script(_) => asset_name(self).is_some(),
            _ => true,
        }
    }
}

/// Works out the install kind from the executable path and the environment.
pub fn detect(exe: &Path, appimage: Option<&Path>, flatpak: bool) -> Install {
    if flatpak {
        return Install::Managed("Flatpak");
    }
    if let Some(a) = appimage.filter(|a| a.is_file()) {
        return Install::AppImage(a.to_path_buf());
    }
    let text = exe.to_string_lossy().replace('\\', "/").to_lowercase();
    if text.contains("/scoop/apps/") {
        return Install::Managed("Scoop");
    }
    if text.contains("/cellar/") || text.contains("/caskroom/") {
        return Install::Managed("Homebrew");
    }
    // .../Spider.app/Contents/MacOS/spider
    let bundle = exe.parent().and_then(Path::parent).and_then(Path::parent);
    if let Some(b) = bundle
        && exe.parent().and_then(Path::file_name) == Some("MacOS".as_ref())
        && b.extension().is_some_and(|e| e == "app")
    {
        return Install::MacApp(b.to_path_buf());
    }
    // The installer puts its uninstaller next to the program.
    if let Some(dir) = exe.parent()
        && dir.join("unins000.exe").is_file()
    {
        return Install::WindowsInstaller(dir.to_path_buf());
    }
    // get.sh: ~/.local/bin/spider; get.ps1: %LOCALAPPDATA%\Spider\spider.exe.
    if text.ends_with("/.local/bin/spider") || text.ends_with("/appdata/local/spider/spider.exe") {
        return Install::Script(exe.to_path_buf());
    }
    if cfg!(target_os = "linux") {
        Install::Managed("your package manager")
    } else {
        Install::Managed("manual download")
    }
}

/// The release file for this install kind, e.g. `spider-linux-x86_64.AppImage`
/// (the names carry no version, so `releases/latest/download/NAME` works).
pub fn asset_name(install: &Install) -> Option<String> {
    let arch = std::env::consts::ARCH;
    match install {
        Install::AppImage(_) => Some(format!("spider-linux-{arch}.AppImage")),
        Install::WindowsInstaller(_) => Some(format!("spider-windows-{arch}-setup.exe")),
        Install::MacApp(_) => Some("spider-macos-universal.zip".into()),
        // The same archives get.sh and get.ps1 install from.
        Install::Script(_) if cfg!(target_os = "linux") => {
            Some(format!("spider-linux-{arch}.tar.gz"))
        }
        Install::Script(_) if cfg!(windows) => Some(format!("spider-windows-{arch}.zip")),
        Install::Managed(_) | Install::Script(_) => None,
    }
}

/// The SHA-256 of `name` in a `sha256sum` style list.
pub fn checksum_for(list: &str, name: &str) -> Option<String> {
    list.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        // `sha256sum -b` marks binary files with a leading `*`.
        let file = file.trim().trim_start_matches('*');
        (file == name && hash.len() == 64).then(|| hash.to_lowercase())
    })
}

/// Progress of a download, shared with the UI.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    pub done: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
    pub cancel: Arc<AtomicBool>,
}

impl Progress {
    /// 0.0..=1.0, or None while the size is unknown.
    pub fn fraction(&self) -> Option<f32> {
        let total = self.total.load(Ordering::Relaxed);
        (total > 0).then(|| self.done.load(Ordering::Relaxed) as f32 / total as f32)
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .user_agent("spider-git-client")
        .build()
        .into()
}

fn net(e: impl std::fmt::Display) -> Error {
    Error::Other(format!("network error: {e}"))
}

/// Copies `reader` into `out`, returning the SHA-256 of what was copied.
fn copy_hashed(mut reader: impl Read, out: &mut impl Write, progress: &Progress) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        progress.done.fetch_add(n as u64, Ordering::Relaxed);
    }
    out.flush()?;
    Ok(format!("{:x}", hasher.finalize()))
}

/// Downloads the release file for `install` next to where it goes, checks
/// its checksum and returns its path.
pub fn download(install: &Install, release: &Release, progress: &Progress) -> Result<PathBuf> {
    let name = asset_name(install).ok_or_else(|| {
        Error::Other("this installation is updated by its package manager".into())
    })?;
    let find = |n: &str| {
        release
            .assets
            .iter()
            .find(|a| a.name == n)
            .ok_or_else(|| Error::Other(format!("the release has no {n}")))
    };
    let asset = find(&name)?;
    let sums = find(CHECKSUMS)?;
    let list = fetch_text(&sums.url)?;
    let want = checksum_for(&list, &name)
        .ok_or_else(|| Error::Other(format!("{CHECKSUMS} does not list {name}")))?;
    let dest = staging_dir(install)?.join(format!(".{name}.part"));
    download_checked(asset, &want, &dest, progress)?;
    Ok(dest)
}

/// A small text file (a checksum list).
pub fn fetch_text(url: &str) -> Result<String> {
    agent()
        .get(url)
        .call()
        .map_err(net)?
        .body_mut()
        .read_to_string()
        .map_err(net)
}

/// Downloads `asset` to `dest` and checks that its SHA-256 is `want`; on
/// any failure `dest` is removed.
pub fn download_checked(asset: &Asset, want: &str, dest: &Path, progress: &Progress) -> Result<()> {
    let response = agent().get(&asset.url).call().map_err(net)?;
    let total = response.body().content_length().unwrap_or(asset.size);
    progress.total.store(total, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);
    let mut file = std::fs::File::create(dest)?;
    let got = copy_hashed(response.into_body().into_reader(), &mut file, progress);
    drop(file);
    match got {
        Ok(got) if got == want => Ok(()),
        Ok(got) => {
            let _ = std::fs::remove_file(dest);
            Err(Error::Other(format!(
                "checksum mismatch for {}: expected {want}, got {got}",
                asset.name
            )))
        }
        Err(e) => {
            let _ = std::fs::remove_file(dest);
            Err(e)
        }
    }
}

/// Where the download is written: next to the installed files, so the
/// final rename stays on one disk. The Windows installer goes to temp.
fn staging_dir(install: &Install) -> Result<PathBuf> {
    let dir = match install {
        Install::AppImage(p) | Install::MacApp(p) => p.parent().map(Path::to_path_buf),
        Install::Script(exe) => exe.parent().map(Path::to_path_buf),
        Install::WindowsInstaller(_) => Some(std::env::temp_dir()),
        Install::Managed(_) => None,
    };
    dir.ok_or_else(|| Error::Other("no folder for the download".into()))
}

/// What to run to start the updated version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restart {
    /// Start this program (the replaced AppImage or app bundle).
    Program(PathBuf),
    /// The installer was started and restarts Spider itself: just quit.
    Quit,
}

/// Puts the downloaded file in place.
pub fn install(install: &Install, downloaded: &Path) -> Result<Restart> {
    match install {
        Install::AppImage(target) => {
            replace_file(downloaded, target)?;
            Ok(Restart::Program(target.clone()))
        }
        Install::WindowsInstaller(_) => {
            // Inno Setup: no questions, closes the running Spider, then
            // starts it again (see packaging/windows/spider.iss).
            let setup = downloaded.with_file_name("spider-setup.exe");
            std::fs::rename(downloaded, &setup)?;
            std::process::Command::new(&setup)
                .args([
                    "/SILENT",
                    "/SUPPRESSMSGBOXES",
                    "/NORESTART",
                    "/CLOSEAPPLICATIONS",
                    "/RELAUNCH=1",
                ])
                .spawn()?;
            Ok(Restart::Quit)
        }
        Install::MacApp(bundle) => {
            replace_bundle(downloaded, bundle)?;
            Ok(Restart::Program(bundle.clone()))
        }
        Install::Managed(by) => Err(Error::Other(format!("updated by {by}"))),
        Install::Script(exe) => {
            replace_script_install(downloaded, exe)?;
            Ok(Restart::Program(exe.clone()))
        }
    }
}

/// Unpacks the archive get.sh / get.ps1 install from and puts it in place of
/// the running copy: on Linux its `install.sh` (program, menu entry, icon),
/// on Windows the files of the zip, the locked `spider.exe` renamed aside
/// first (see [`remove_leftovers`]).
fn replace_script_install(archive: &Path, exe: &Path) -> Result<()> {
    let dir = exe
        .parent()
        .ok_or_else(|| Error::Other("no folder for the program".into()))?;
    let unpacked = dir.join(".spider-update");
    let _ = std::fs::remove_dir_all(&unpacked);
    std::fs::create_dir_all(&unpacked)?;
    let result = (|| -> Result<()> {
        // tar reads .tar.gz everywhere and .zip on Windows 10 and later.
        let mut tar = std::process::Command::new("tar");
        crate::cli::no_window(&mut tar);
        let status = tar
            .arg("-xf")
            .arg(archive)
            .arg("-C")
            .arg(&unpacked)
            .status()?;
        if !status.success() {
            return Err(Error::Other("could not unpack the update".into()));
        }
        if cfg!(windows) {
            replace_files_beside(&unpacked, dir, exe)
        } else {
            let script = std::fs::read_dir(&unpacked)?
                .filter_map(|e| e.ok().map(|e| e.path().join("install.sh")))
                .find(|p| p.is_file())
                .ok_or_else(|| Error::Other("the update holds no install.sh".into()))?;
            let out = std::process::Command::new("bash").arg(&script).output()?;
            if out.status.success() {
                Ok(())
            } else {
                Err(Error::Other(format!(
                    "install.sh failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                )))
            }
        }
    })();
    let _ = std::fs::remove_dir_all(&unpacked);
    let _ = std::fs::remove_file(archive);
    result
}

/// Copies the files of `from` into `dir`. The running program cannot be
/// overwritten on Windows but can be renamed, so `exe` moves to `exe.old`.
fn replace_files_beside(from: &Path, dir: &Path, exe: &Path) -> Result<()> {
    for entry in std::fs::read_dir(from)? {
        let path = entry?.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        if !path.is_file() {
            continue;
        }
        let target = dir.join(name);
        if target == exe {
            let old = old_copy(exe);
            let _ = std::fs::remove_file(&old);
            std::fs::rename(exe, &old)?;
            if let Err(e) = std::fs::rename(&path, exe) {
                let _ = std::fs::rename(&old, exe);
                return Err(e.into());
            }
        } else {
            std::fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

fn old_copy(exe: &Path) -> PathBuf {
    let mut old = exe.as_os_str().to_owned();
    old.push(".old");
    PathBuf::from(old)
}

/// Removes what an update left next to the program (`spider.exe.old` on
/// Windows, which stays locked until the old copy exits). Called at start.
pub fn remove_leftovers() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(old_copy(&exe));
        if let Some(dir) = exe.parent() {
            let _ = std::fs::remove_dir_all(dir.join(".spider-update"));
        }
    }
}

/// Replaces `target` with `new` (same folder), keeping it executable.
pub fn replace_file(new: &Path, target: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(new, std::fs::Permissions::from_mode(0o755))?;
    }
    // A rename over the old file is atomic; the running copy keeps its inode.
    std::fs::rename(new, target)?;
    Ok(())
}

/// Unpacks the zipped `Spider.app` and swaps it with `bundle`.
fn replace_bundle(zip: &Path, bundle: &Path) -> Result<()> {
    let parent = bundle
        .parent()
        .ok_or_else(|| Error::Other("no folder for the app".into()))?;
    let unpacked = parent.join(".spider-update");
    let _ = std::fs::remove_dir_all(&unpacked);
    // `ditto` ships with macOS and keeps the bundle's attributes.
    let status = std::process::Command::new("ditto")
        .arg("-x")
        .arg("-k")
        .arg(zip)
        .arg(&unpacked)
        .status()?;
    let _ = std::fs::remove_file(zip);
    if !status.success() {
        let _ = std::fs::remove_dir_all(&unpacked);
        return Err(Error::Other("could not unpack the update".into()));
    }
    let new_app = std::fs::read_dir(&unpacked)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .ok_or_else(|| Error::Other("the update holds no app".into()))?;
    swap_dirs(&new_app, bundle)?;
    let _ = std::fs::remove_dir_all(&unpacked);
    Ok(())
}

/// Moves `new` to `target`, keeping the old one until the move worked.
pub fn swap_dirs(new: &Path, target: &Path) -> Result<()> {
    let mut old = target.as_os_str().to_owned();
    old.push(".old");
    let old = PathBuf::from(old);
    let _ = std::fs::remove_dir_all(&old);
    std::fs::rename(target, &old)?;
    if let Err(e) = std::fs::rename(new, target) {
        // Put the old version back.
        let _ = std::fs::rename(&old, target);
        return Err(e.into());
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

/// Starts the updated program.
pub fn restart(restart: &Restart) -> Result<()> {
    if let Restart::Program(path) = restart {
        if cfg!(target_os = "macos") && path.extension().is_some_and(|e| e == "app") {
            std::process::Command::new("open")
                .arg("-n")
                .arg(path)
                .spawn()?;
        } else {
            std::process::Command::new(path).spawn()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_the_install_kind() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("Spider.AppImage");
        std::fs::write(&image, b"").unwrap();
        let exe = Path::new("/tmp/.mount_x/usr/bin/spider");
        assert_eq!(detect(exe, Some(&image), false), Install::AppImage(image));
        assert_eq!(detect(exe, None, true), Install::Managed("Flatpak"));
        // $APPIMAGE pointing nowhere is ignored.
        assert!(!detect(exe, Some(Path::new("/nope")), false).can_update());

        let app = Path::new("/Applications/Spider.app/Contents/MacOS/spider");
        assert_eq!(
            detect(app, None, false),
            Install::MacApp("/Applications/Spider.app".into())
        );
        let brew =
            Path::new("/opt/homebrew/Caskroom/spider/0.2.0/Spider.app/Contents/MacOS/spider");
        assert_eq!(detect(brew, None, false), Install::Managed("Homebrew"));
        let scoop = Path::new("C:\\Users\\me\\scoop\\apps\\spider\\current\\spider.exe");
        assert_eq!(detect(scoop, None, false), Install::Managed("Scoop"));

        let local = Path::new("/home/me/.local/bin/spider");
        assert_eq!(detect(local, None, false), Install::Script(local.into()));
        let get = Path::new("C:\\Users\\me\\AppData\\Local\\Spider\\spider.exe");
        assert_eq!(detect(get, None, false), Install::Script(get.into()));
        // get.sh / get.ps1 copies update themselves where a release archive exists.
        assert_eq!(
            Install::Script(local.into()).can_update(),
            cfg!(any(target_os = "linux", windows))
        );

        let win = dir.path().join("Programs").join("Spider");
        std::fs::create_dir_all(&win).unwrap();
        std::fs::write(win.join("unins000.exe"), b"").unwrap();
        assert_eq!(
            detect(&win.join("spider.exe"), None, false),
            Install::WindowsInstaller(win.clone())
        );
        assert!(!detect(Path::new("/usr/bin/spider"), None, false).can_update());
    }

    /// A get.sh copy: the archive's install.sh puts the new program in place.
    #[cfg(target_os = "linux")]
    #[test]
    fn updates_a_get_sh_copy() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("spider");
        std::fs::write(&exe, b"old").unwrap();

        // spider-linux-x86_64/{spider,install.sh}, as package-linux.sh packs it;
        // this install.sh copies to the folder the update unpacks next to.
        let stage = dir.path().join("stage");
        let inner = stage.join("spider-linux-x86_64");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("spider"), b"new").unwrap();
        std::fs::write(
            inner.join("install.sh"),
            "here=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\ncp \"$here/spider\" \"$here/../../spider\"\n",
        )
        .unwrap();
        let archive = bin.join(".update.tar.gz");
        let ok = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&stage)
            .arg("spider-linux-x86_64")
            .status()
            .unwrap()
            .success();
        assert!(ok);

        let restart = install(&Install::Script(exe.clone()), &archive).unwrap();
        assert_eq!(restart, Restart::Program(exe.clone()));
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert!(!archive.exists(), "the download is removed");
        assert!(
            !bin.join(".spider-update").exists(),
            "the unpacked files too"
        );
    }

    #[test]
    fn names_the_release_file() {
        let arch = std::env::consts::ARCH;
        let image = Install::AppImage("/x".into());
        assert_eq!(
            asset_name(&image).unwrap(),
            format!("spider-linux-{arch}.AppImage")
        );
        let win = Install::WindowsInstaller("/x".into());
        assert_eq!(
            asset_name(&win).unwrap(),
            format!("spider-windows-{arch}-setup.exe")
        );
        let mac = Install::MacApp("/x".into());
        assert_eq!(asset_name(&mac).unwrap(), "spider-macos-universal.zip");
        assert!(asset_name(&Install::Managed("Flatpak")).is_none());
        let script = asset_name(&Install::Script("/x".into()));
        if cfg!(target_os = "linux") {
            assert_eq!(script.unwrap(), format!("spider-linux-{arch}.tar.gz"));
        } else if cfg!(windows) {
            assert_eq!(script.unwrap(), format!("spider-windows-{arch}.zip"));
        } else {
            assert!(script.is_none());
        }
    }

    #[test]
    fn reads_the_checksum_list() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let list = format!("{a}  Spider-1.0.0-x86_64.AppImage\n{b} *spider.zip\nbad line\n");
        assert_eq!(checksum_for(&list, "Spider-1.0.0-x86_64.AppImage"), Some(a));
        assert_eq!(checksum_for(&list, "spider.zip"), Some("b".repeat(64)));
        assert_eq!(checksum_for(&list, "missing"), None);
    }

    #[test]
    fn hashes_while_copying() {
        let progress = Progress::default();
        let mut out = Vec::new();
        let hash = copy_hashed(&b"abc"[..], &mut out, &progress).unwrap();
        assert_eq!(
            hash,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(out, b"abc");
        assert_eq!(progress.done.load(Ordering::Relaxed), 3);

        progress.cancel.store(true, Ordering::Relaxed);
        let err = copy_hashed(&b"abc"[..], &mut Vec::new(), &progress).unwrap_err();
        assert!(matches!(err, Error::Cancelled));
    }

    #[test]
    fn replaces_files_and_folders() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("Spider.AppImage");
        let new = dir.path().join(".new.part");
        std::fs::write(&target, b"old").unwrap();
        std::fs::write(&new, b"new").unwrap();
        replace_file(&new, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert!(!new.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111);
        }

        let app = dir.path().join("Spider.app");
        let fresh = dir.path().join("unpacked/Spider.app");
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        std::fs::write(app.join("Contents/v"), b"1").unwrap();
        std::fs::create_dir_all(fresh.join("Contents")).unwrap();
        std::fs::write(fresh.join("Contents/v"), b"2").unwrap();
        swap_dirs(&fresh, &app).unwrap();
        assert_eq!(std::fs::read(app.join("Contents/v")).unwrap(), b"2");
        assert!(!dir.path().join("Spider.app.old").exists());
    }
}
