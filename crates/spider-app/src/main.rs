// A window app on Windows: no console window opens with Spider. Debug
// builds keep the console for logs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[macro_use]
mod i18n;

mod accent;
mod ai;
#[cfg(test)]
mod ai_tests;
mod app;
mod assistant;
#[cfg(test)]
mod assistant_tests;
mod batch;
mod benchmark;
#[cfg(test)]
mod chrome_tests;
mod cleanup_ops;
mod cloud;
#[cfg(test)]
mod cloud_tests;
mod command;
#[cfg(test)]
mod commands_tests;
mod commit_prefs;
mod custom_commands;
mod desktop_notify;
#[cfg(test)]
mod details_tests;
mod dev_hover;
#[cfg(test)]
mod diff_tests;
#[cfg(test)]
mod dnd_tests;
mod external;
#[cfg(test)]
mod file_history_tests;
mod flow;
#[cfg(test)]
mod flow_tests;
mod fonts;
#[cfg(test)]
mod fork_tools_tests;
#[cfg(test)]
mod health_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod hooks_tests;
mod hosted;
#[cfg(test)]
mod hosted_tests;
mod icon;
mod icons;
mod jobs;
mod keymap;
#[cfg(test)]
mod main_menu_tests;
mod palettes;
#[cfg(test)]
mod parts_tests;
mod prefs;
mod ref_ops;
mod refresh;
#[cfg(test)]
mod refs_tests;
mod repo_parts;
mod repo_settings;
mod repos;
#[cfg(test)]
mod repos_tests;
#[cfg(test)]
mod review_tests;
mod safety;
#[cfg(test)]
mod safety_tests;
mod settings;
#[cfg(test)]
mod setup_tests;
mod single_instance;
mod stack_ops;
#[cfg(test)]
mod stacks_tests;
#[cfg(all(test, feature = "all-languages"))]
mod structural_tests;
mod sync;
#[cfg(test)]
mod sync_tests;
mod tab;
mod terminal;
#[cfg(test)]
mod terminal_tests;
mod theme;
mod timeline;
mod ui;
#[cfg(test)]
mod ui_tests;
#[cfg(test)]
mod update_tests;
mod util;
#[cfg(test)]
mod views_tests;
#[cfg(test)]
mod visual_tests;
mod watcher;

/// When the process started, for `SPIDER_TIMING` (time to the first frame).
pub static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn main() -> eframe::Result {
    STARTED.get_or_init(std::time::Instant::now);
    // Run by git or ssh to ask for a password (see spider_core::askpass).
    if std::env::var_os(spider_core::askpass::ENV).is_some() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let prompt = match args.as_slice() {
            [flag, p, ..] if flag == "--askpass" => p.clone(),
            [p, ..] => p.clone(),
            [] => String::new(),
        };
        std::process::exit(spider_core::askpass::client(&prompt));
    }
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let paths: Vec<std::path::PathBuf> = args.iter().map(Into::into).collect();
    match args.first().and_then(|a| a.to_str()) {
        Some("--version" | "-V") => {
            attach_console();
            println!("spider {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--help" | "-h") => {
            attach_console();
            println!(
                "Spider {} - a fast Git client\n\n\
                 Usage:\n  \
                 spider [REPOSITORY...]     open these repositories\n  \
                 spider log -- FILE         open the history of a file\n  \
                 spider --benchmark REPO    time loading a repository\n  \
                 spider --version           print the version\n  \
                 spider --help              print this help",
                env!("CARGO_PKG_VERSION")
            );
            return Ok(());
        }
        _ => {}
    }
    if paths
        .first()
        .is_some_and(|a| a.as_os_str() == "--benchmark")
    {
        attach_console();
        let repo = paths.get(1).cloned().unwrap_or_else(|| ".".into());
        let runs = paths
            .get(2)
            .and_then(|r| r.to_str()?.parse().ok())
            .unwrap_or(3);
        std::process::exit(benchmark::main(&repo, runs));
    }

    migrate_data_dir();
    spider_core::self_update::remove_leftovers();

    // `spider PATH`, `spider log -- FILE` and "Open in Desktop" links.
    let cwd = std::env::current_dir().unwrap_or_default();
    let requests = repos::parse_args(&args, &cwd);
    let mut listener = None;
    if single_instance::enabled()
        && let Some(dir) = instance_dir()
    {
        match single_instance::start(&dir, &requests) {
            single_instance::Start::Forwarded => return Ok(()),
            single_instance::Start::Serve(l) => listener = Some(l),
            single_instance::Start::Alone => {}
        }
    }
    let (open, other): (Vec<repos::Request>, Vec<repos::Request>) = requests
        .into_iter()
        .partition(|r| matches!(r, repos::Request::Open(p) if spider_core::Repo::open(p).is_ok()));
    let paths: Vec<std::path::PathBuf> = open
        .into_iter()
        .filter_map(|r| match r {
            repos::Request::Open(p) => Some(p),
            _ => None,
        })
        .collect();

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Spider")
            .with_app_id("spider")
            .with_inner_size(window_size())
            .with_min_inner_size([900.0, 560.0])
            .with_icon(std::sync::Arc::new(eframe::egui::IconData {
                rgba: icon::rgba(128),
                width: 128,
                height: 128,
            })),
        persistence_path: data_dir(),
        ..Default::default()
    };

    eframe::run_native(
        "Spider",
        options,
        Box::new(move |cc| {
            let app = app::SpiderApp::new(cc, paths).with_launch(other, listener);
            Ok(Box::new(app))
        }),
    )
}

/// Copies the settings folder of Spider's former name, Ferrum, the first time
/// Spider runs, so accounts, tabs and preferences carry over. The old folder
/// is left alone.
fn migrate_data_dir() {
    if data_dir().is_some() {
        return;
    }
    let (Some(new), Some(old)) = (eframe::storage_dir("Spider"), eframe::storage_dir("Ferrum"))
    else {
        return;
    };
    if new.exists() || !old.is_dir() || new == old {
        return;
    }
    if let Err(e) = copy_dir(&old, &new) {
        eprintln!(
            "spider: could not copy {} to {}: {e}",
            old.display(),
            new.display()
        );
    }
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Folder of the single-instance socket: the data folder.
fn instance_dir() -> Option<std::path::PathBuf> {
    match data_dir() {
        Some(file) => file.parent().map(Into::into),
        None => eframe::storage_dir("Spider"),
    }
}

/// Where settings are saved. `SPIDER_DATA_DIR` overrides it, and screenshot
/// runs use a throwaway folder so development never touches real settings.
fn data_dir() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("SPIDER_DATA_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("SPIDER_SCREENSHOT")
                .map(|_| std::env::temp_dir().join("spider-screenshot"))
        })?;
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("app.ron"))
}

/// The first window size; dev aid: `SPIDER_WINDOW_SIZE=1000x700`.
fn window_size() -> [f32; 2] {
    std::env::var("SPIDER_WINDOW_SIZE")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some([w.parse().ok()?, h.parse().ok()?])
        })
        .unwrap_or([1360.0, 860.0])
}

/// Prints to the terminal Spider was started from: a window app on Windows
/// has no console of its own.
fn attach_console() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn AttachConsole(process: u32) -> i32;
        }
        const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
        // SAFETY: a plain Win32 call with no pointers; failing is fine.
        unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
