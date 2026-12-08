//! Git hooks: listing, editing, turning on and off, and running them.
//!
//! Hooks live in the folder `git rev-parse --git-path hooks` names, which
//! follows `core.hooksPath` and is shared by all worktrees. A hook runs when
//! a file with its exact name is there and (on Unix) executable. Turning one
//! off removes the executable bit on Unix; on Windows, where git does not
//! look at that bit, the file is renamed to `NAME.disabled`.
//!
//! Before a hook is overwritten or deleted, its old text is copied to
//! `<common dir>/ferrum/hook-backups/NAME.<unix seconds>`, from where the
//! editor can restore it.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::cli::Git;
use crate::{Error, Result};

/// Suffix of a hook turned off by renaming (Windows).
pub const DISABLED_SUFFIX: &str = ".disabled";
/// Folder, inside the shared `.git` folder, holding copies of replaced hooks.
pub const BACKUP_DIR: &str = "ferrum/hook-backups";

/// The hooks git knows (githooks(5)), the everyday client-side ones first.
pub const NAMES: &[&str] = &[
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-push",
    "pre-rebase",
    "post-checkout",
    "post-merge",
    "post-rewrite",
    "pre-merge-commit",
    "pre-auto-gc",
    "reference-transaction",
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "post-index-change",
    "push-to-checkout",
    "sendemail-validate",
    "fsmonitor-watchman",
    "pre-receive",
    "update",
    "proc-receive",
    "post-receive",
    "post-update",
    "p4-changelist",
    "p4-prepare-changelist",
    "p4-post-changelist",
    "p4-pre-submit",
];

/// Hooks that only run in a repository that is pushed to.
pub fn server_side(name: &str) -> bool {
    matches!(
        name,
        "pre-receive" | "update" | "proc-receive" | "post-receive" | "post-update"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookState {
    /// Runs.
    Active,
    /// The file is there but not executable (Unix): git skips it.
    NotExecutable,
    /// Renamed to `NAME.disabled`.
    Disabled,
    /// Only git's `NAME.sample` example is there.
    SampleOnly,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookInfo {
    pub name: String,
    pub state: HookState,
    /// The hook file (`NAME` or `NAME.disabled`), when there is one.
    pub path: Option<PathBuf>,
    /// git's example, `NAME.sample`, when there is one.
    pub sample: Option<PathBuf>,
    /// A known git hook (not some other file in the folder).
    pub known: bool,
}

impl HookInfo {
    pub fn exists(&self) -> bool {
        self.path.is_some()
    }
}

/// The hooks folder (`core.hooksPath` or `.git/hooks`), absolute.
pub fn dir(git: &Git) -> Result<PathBuf> {
    let out = git.run(&["rev-parse", "--git-path", "hooks"])?;
    let p = PathBuf::from(out.trim());
    Ok(if p.is_absolute() {
        p
    } else {
        git.dir().join(p)
    })
}

/// `core.hooksPath`, when set.
pub fn hooks_path_setting(git: &Git) -> Option<String> {
    git.run(&["config", "--get", "core.hooksPath"])
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// Every known hook, plus other hook files found in `dir`.
pub fn list(dir: &Path) -> Vec<HookInfo> {
    let mut out: Vec<HookInfo> = NAMES.iter().map(|n| info(dir, n, true)).collect();
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut extra: Vec<String> = entries
            .flatten()
            .filter(|e| e.path().is_file())
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            .map(|n| n.trim_end_matches(DISABLED_SUFFIX).to_owned())
            .filter(|n| !n.ends_with(".sample") && !n.starts_with('.') && !n.contains('.'))
            .filter(|n| !NAMES.contains(&n.as_str()))
            .collect();
        extra.sort();
        extra.dedup();
        out.extend(extra.iter().map(|n| info(dir, n, false)));
    }
    out
}

fn info(dir: &Path, name: &str, known: bool) -> HookInfo {
    let file = dir.join(name);
    let disabled = dir.join(format!("{name}{DISABLED_SUFFIX}"));
    let sample = dir.join(format!("{name}.sample"));
    let sample = sample.is_file().then_some(sample);
    let (state, path) = if file.is_file() {
        let state = if is_executable(&file) {
            HookState::Active
        } else {
            HookState::NotExecutable
        };
        (state, Some(file))
    } else if disabled.is_file() {
        (HookState::Disabled, Some(disabled))
    } else if sample.is_some() {
        (HookState::SampleOnly, None)
    } else {
        (HookState::Missing, None)
    };
    HookInfo {
        name: name.to_owned(),
        state,
        path,
        sample,
        known,
    }
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(_path: &Path) -> bool {
    true
}

#[cfg(unix)]
fn set_executable(path: &Path, on: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perm = std::fs::metadata(path)?.permissions();
    let mode = perm.mode();
    perm.set_mode(if on {
        mode | ((mode & 0o444) >> 2) | 0o100
    } else {
        mode & !0o111
    });
    std::fs::set_permissions(path, perm)?;
    Ok(())
}

#[cfg(not(unix))]
fn set_executable(_path: &Path, _on: bool) -> Result<()> {
    Ok(())
}

fn valid_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(Error::Other(format!("Not a valid hook name: {name}")))
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Where copies of replaced hooks go.
pub fn backup_dir(common_dir: &Path) -> PathBuf {
    common_dir.join(BACKUP_DIR)
}

/// Copies `file` to the backups as `NAME.<seconds>`.
fn backup(file: &Path, name: &str, backups: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(backups)?;
    let mut t = now();
    let mut to = backups.join(format!("{name}.{t}"));
    while to.exists() {
        t += 1;
        to = backups.join(format!("{name}.{t}"));
    }
    std::fs::copy(file, &to)?;
    Ok(to)
}

/// A saved copy of a hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub path: PathBuf,
    /// Seconds since the Unix epoch.
    pub time: u64,
}

/// Saved copies of a hook, newest first.
pub fn backups(backups: &Path, name: &str) -> Vec<Backup> {
    let Ok(entries) = std::fs::read_dir(backups) else {
        return Vec::new();
    };
    let prefix = format!("{name}.");
    let mut out: Vec<Backup> = entries
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_str()?.to_owned();
            let time = file.strip_prefix(&prefix)?.parse().ok()?;
            Some(Backup {
                path: e.path(),
                time,
            })
        })
        .collect();
    out.sort_by_key(|b| std::cmp::Reverse(b.time));
    out
}

/// Writes a hook (a new one is made executable). An existing hook with
/// other text is backed up first; the backup is returned.
pub fn write(dir: &Path, name: &str, text: &str, backups: &Path) -> Result<Option<PathBuf>> {
    valid_name(name)?;
    std::fs::create_dir_all(dir)?;
    let current = info(dir, name, true);
    let path = current.path.clone().unwrap_or_else(|| dir.join(name));
    let mut saved = None;
    if let Some(old) = &current.path {
        let before = std::fs::read(old)?;
        if before == text.as_bytes() {
            return Ok(None);
        }
        saved = Some(backup(old, name, backups)?);
    }
    std::fs::write(&path, text)?;
    if current.path.is_none() {
        set_executable(&path, true)?;
    }
    Ok(saved)
}

/// Turns a hook on or off (see the module docs).
pub fn set_enabled(dir: &Path, name: &str, on: bool) -> Result<()> {
    valid_name(name)?;
    let file = dir.join(name);
    let disabled = dir.join(format!("{name}{DISABLED_SUFFIX}"));
    if on {
        if !file.exists() && disabled.is_file() {
            std::fs::rename(&disabled, &file)?;
        }
        if !file.is_file() {
            return Err(Error::Other(format!("There is no {name} hook")));
        }
        set_executable(&file, true)
    } else {
        if !file.is_file() {
            return Ok(());
        }
        if cfg!(unix) {
            set_executable(&file, false)
        } else {
            std::fs::rename(&file, &disabled)?;
            Ok(())
        }
    }
}

/// Deletes a hook after backing it up; returns the backup.
pub fn delete(dir: &Path, name: &str, backups: &Path) -> Result<Option<PathBuf>> {
    valid_name(name)?;
    let Some(path) = info(dir, name, true).path else {
        return Ok(None);
    };
    let saved = backup(&path, name, backups)?;
    std::fs::remove_file(path)?;
    Ok(Some(saved))
}

/// Puts a backup back as the hook (backing up the current one).
pub fn restore(dir: &Path, name: &str, from: &Path, backups: &Path) -> Result<()> {
    let text = std::fs::read_to_string(from)?;
    write(dir, name, &text, backups)?;
    Ok(())
}

/// Something that installs and owns the hooks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Manager {
    Husky,
    Lefthook,
    /// The pre-commit framework (pre-commit.com).
    PreCommit,
    /// `core.hooksPath` names a folder inside the working tree, so the
    /// hooks are versioned with the code.
    Versioned(String),
}

impl Manager {
    pub fn name(&self) -> String {
        match self {
            Manager::Husky => "husky".into(),
            Manager::Lefthook => "lefthook".into(),
            Manager::PreCommit => "pre-commit".into(),
            Manager::Versioned(p) => p.clone(),
        }
    }
}

/// Tools that manage this repository's hooks: their own config files are
/// where hooks should be changed, and they may overwrite edits made here.
pub fn managers(workdir: &Path, dir: &Path, hooks_path: Option<&str>) -> Vec<Manager> {
    let mut out = Vec::new();
    let has = |f: &str| workdir.join(f).exists();
    let in_hooks = |needle: &str| {
        std::fs::read_dir(dir).is_ok_and(|entries| {
            entries.flatten().any(|e| {
                let n = e.file_name();
                let n = n.to_string_lossy();
                !n.ends_with(".sample")
                    && std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains(needle))
            })
        })
    };
    if has(".husky") || hooks_path.is_some_and(|p| p.contains(".husky")) || in_hooks("husky") {
        out.push(Manager::Husky);
    }
    if [
        "lefthook.yml",
        ".lefthook.yml",
        "lefthook.yaml",
        ".lefthook.yaml",
        "lefthook.toml",
        "lefthook.json",
    ]
    .iter()
    .any(|f| has(f))
        || in_hooks("lefthook")
    {
        out.push(Manager::Lefthook);
    }
    if has(".pre-commit-config.yaml") || in_hooks("pre-commit.com") {
        out.push(Manager::PreCommit);
    }
    if let Some(p) = hooks_path
        && out.is_empty()
    {
        let abs = if Path::new(p).is_absolute() {
            PathBuf::from(p)
        } else {
            workdir.join(p)
        };
        let inside = abs.starts_with(workdir) && !abs.starts_with(workdir.join(".git"));
        if inside {
            out.push(Manager::Versioned(p.to_owned()));
        }
    }
    out
}

/// A starting point for a new hook.
#[derive(Debug, Clone, Copy)]
pub struct Template {
    pub title: &'static str,
    pub hook: &'static str,
    pub text: &'static str,
}

pub const TEMPLATES: &[Template] = &[
    Template {
        title: "Block commits on main and master",
        hook: "pre-commit",
        text: r#"#!/bin/sh
# Refuses commits made directly on main or master.
branch=$(git symbolic-ref --short -q HEAD)
case "$branch" in
  main|master)
    echo "Commits on $branch are not allowed: create a branch first." >&2
    exit 1
    ;;
esac
"#,
    },
    Template {
        title: "Conventional commit message",
        hook: "commit-msg",
        text: r#"#!/bin/sh
# Checks that the subject follows Conventional Commits, e.g. "feat(ui): add a button".
subject=$(head -n 1 "$1")
case "$subject" in
  Merge*|Revert*|fixup!*|squash!*|amend!*) exit 0 ;;
esac
if ! echo "$subject" | grep -Eq '^(build|chore|ci|docs|feat|fix|perf|refactor|revert|style|test)(\([a-z0-9._/-]+\))?!?: .+'; then
  echo "The subject must look like \"type(scope): description\"." >&2
  echo "Types: build chore ci docs feat fix perf refactor revert style test" >&2
  exit 1
fi
"#,
    },
    Template {
        title: "Rust: cargo fmt --check",
        hook: "pre-commit",
        text: r#"#!/bin/sh
# Refuses the commit when the Rust code is not formatted.
if ! cargo fmt --all -- --check; then
  echo "Run cargo fmt --all and stage the changes." >&2
  exit 1
fi
"#,
    },
    Template {
        title: "Node: npm test before pushing",
        hook: "pre-push",
        text: r#"#!/bin/sh
# Runs the tests before anything is pushed.
npm test
"#,
    },
    Template {
        title: "Reject conflict markers",
        hook: "pre-commit",
        text: r#"#!/bin/sh
# Refuses staged files that still hold conflict markers.
if git diff --cached --name-only --diff-filter=ACM -z |
   xargs -0 grep -lE '^(<<<<<<<|>>>>>>>)( |$)' -- 2>/dev/null; then
  echo "These files still have conflict markers." >&2
  exit 1
fi
"#,
    },
    Template {
        title: "Add the issue number from the branch name",
        hook: "prepare-commit-msg",
        text: r#"#!/bin/sh
# Branch "feature/ABC-123-thing" adds "ABC-123: " in front of new messages.
case "$2" in
  message|template|"") ;;
  *) exit 0 ;;
esac
issue=$(git symbolic-ref --short -q HEAD | grep -Eo '[A-Z]+-[0-9]+' | head -n 1)
[ -n "$issue" ] || exit 0
if ! grep -q "$issue" "$1"; then
  sed -i.bak "1s/^/$issue: /" "$1" && rm -f "$1.bak"
fi
"#,
    },
    Template {
        title: "Empty shell script",
        hook: "",
        text: "#!/bin/sh\n\n",
    },
];

/// Example arguments for running a hook by hand.
pub fn sample_args(name: &str) -> &'static str {
    match name {
        "commit-msg" | "applypatch-msg" => "{message file}",
        "prepare-commit-msg" => "{message file} message",
        "pre-push" => "origin origin",
        "pre-rebase" => "HEAD",
        "post-checkout" => "HEAD HEAD 1",
        "post-merge" => "0",
        "post-rewrite" => "amend",
        "pre-auto-gc" | "pre-commit" | "post-commit" | "pre-merge-commit" => "",
        _ => "",
    }
}

/// Runs a hook as git would (`git hook run`), streaming its output.
/// `{message file}` in `args` becomes a temporary file holding `message`.
pub fn run(
    git: &Git,
    name: &str,
    args: &str,
    message: &str,
    progress: &mut dyn FnMut(&str),
) -> Result<()> {
    valid_name(name)?;
    let needs_file = args.contains("{message file}");
    let file = if needs_file {
        let path =
            std::env::temp_dir().join(format!("ferrum-hook-{}-{}.txt", std::process::id(), now()));
        std::fs::write(&path, message)?;
        Some(path)
    } else {
        None
    };
    let file_arg = file
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let words: Vec<String> = args
        .replace("{message file}", "\u{0}")
        .split_whitespace()
        .map(|w| w.replace('\u{0}', &file_arg))
        .collect();
    let mut cmd = vec!["hook", "run", "--ignore-missing", name, "--"];
    cmd.extend(words.iter().map(String::as_str));
    let result = git.run_streaming(&cmd, |l| progress(l));
    if let Some(f) = &file {
        if let Ok(text) = std::fs::read_to_string(f)
            && text != message
        {
            progress("");
            progress("The hook changed the message to:");
            for l in text.lines() {
                progress(l);
            }
        }
        let _ = std::fs::remove_file(f);
    }
    let out = result?;
    for l in out.lines() {
        progress(l);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestRepo;

    #[test]
    fn lists_writes_disables_and_deletes() {
        let t = TestRepo::new();
        let d = dir(&t.git).unwrap();
        assert!(d.ends_with(".git/hooks"));
        let bk = backup_dir(t.repo().common_dir());
        let hooks = list(&d);
        let pc = hooks.iter().find(|h| h.name == "pre-commit").unwrap();
        // `git init` copies the samples.
        assert!(matches!(
            pc.state,
            HookState::SampleOnly | HookState::Missing
        ));

        assert_eq!(
            write(&d, "pre-commit", "#!/bin/sh\nexit 0\n", &bk).unwrap(),
            None
        );
        let pc = info(&d, "pre-commit", true);
        assert_eq!(pc.state, HookState::Active);

        // Overwriting keeps a copy of the old text.
        let saved = write(&d, "pre-commit", "#!/bin/sh\nexit 1\n", &bk)
            .unwrap()
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(saved).unwrap(),
            "#!/bin/sh\nexit 0\n"
        );
        assert_eq!(backups(&bk, "pre-commit").len(), 1);

        set_enabled(&d, "pre-commit", false).unwrap();
        let state = info(&d, "pre-commit", true).state;
        if cfg!(unix) {
            assert_eq!(state, HookState::NotExecutable);
        } else {
            assert_eq!(state, HookState::Disabled);
        }
        // A turned-off hook does not stop the commit.
        t.commit("a.txt", "a", "first");
        set_enabled(&d, "pre-commit", true).unwrap();
        assert_eq!(info(&d, "pre-commit", true).state, HookState::Active);
        t.write("b.txt", "b");
        t.git.run(&["add", "-A"]).unwrap();
        assert!(t.git.run(&["commit", "-q", "-m", "blocked"]).is_err());

        let older = backups(&bk, "pre-commit")[0].path.clone();
        restore(&d, "pre-commit", &older, &bk).unwrap();
        t.git.run(&["commit", "-q", "-m", "allowed"]).unwrap();

        delete(&d, "pre-commit", &bk).unwrap();
        assert_ne!(info(&d, "pre-commit", true).state, HookState::Active);
        assert_eq!(backups(&bk, "pre-commit").len(), 3);
        assert!(write(&d, "../x", "", &bk).is_err());
    }

    #[test]
    fn follows_hooks_path_and_spots_managers() {
        let t = TestRepo::new();
        t.git
            .run(&["config", "core.hooksPath", ".githooks"])
            .unwrap();
        let d = dir(&t.git).unwrap();
        assert!(d.ends_with(".githooks"), "{}", d.display());
        let path = hooks_path_setting(&t.git);
        assert_eq!(path.as_deref(), Some(".githooks"));
        assert_eq!(
            managers(t.path(), &d, path.as_deref()),
            [Manager::Versioned(".githooks".into())]
        );
        t.write(".pre-commit-config.yaml", "repos: []\n");
        assert_eq!(
            managers(t.path(), &d, path.as_deref()),
            [Manager::PreCommit]
        );
        t.write(".husky/pre-commit", "npm test\n");
        assert!(managers(t.path(), &d, None).contains(&Manager::Husky));
    }

    #[test]
    fn runs_a_hook_with_a_message_file() {
        let t = TestRepo::new();
        t.commit("a.txt", "a", "first");
        let d = dir(&t.git).unwrap();
        let b = backup_dir(t.repo().common_dir());
        let text = "#!/bin/sh\necho \"checking $(cat \"$1\")\"\necho fixed > \"$1\"\n";
        write(&d, "commit-msg", text, &b).unwrap();
        let mut lines = Vec::new();
        run(&t.git, "commit-msg", "{message file}", "hello", &mut |l| {
            lines.push(l.to_owned())
        })
        .unwrap();
        let all = lines.join("\n");
        assert!(all.contains("checking hello"), "{all}");
        assert!(all.contains("fixed"), "{all}");

        write(&d, "pre-commit", "#!/bin/sh\necho no >&2\nexit 3\n", &b).unwrap();
        assert!(run(&t.git, "pre-commit", "", "", &mut |_| {}).is_err());
        // Missing hooks are fine.
        run(&t.git, "post-merge", "0", "", &mut |_| {}).unwrap();
    }
}
