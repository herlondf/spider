//! The first-run setup assistant: language and look, Google sync, git
//! identity, SSH keys, hosted accounts, AI and repositories, one step at a
//! time. Opens by itself the first time Spider runs (never for settings that
//! already existed, e.g. carried over from Ferrum) and again from
//! Help > Setup wizard… or the palette.

use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};
use spider_core::config::GlobalIdentity;

use crate::command::{Command, Commands};
use crate::i18n::Language;
use crate::icons;
use crate::keymap::Action;
use crate::settings::{Settings, ThemeChoice};
use crate::theme::{self, Density};
use crate::ui::accounts;
use crate::ui::dialogs::Dialog;

/// Saved with the settings, on this computer only (not synced).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetupPrefs {
    /// Finished or dismissed for good.
    pub done: bool,
    /// Opened on the first run and closed with "Finish later": it opens
    /// again at `step` on the next start.
    pub started: bool,
    pub step: usize,
}

/// What to do about the assistant when Spider starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// Open it (at `SetupPrefs::step`).
    Open,
    /// Settings existed before the assistant: say once where it is.
    Hint,
    Nothing,
}

/// Decides on start. `loaded`: settings were read from disk (not a first
/// run). `automatic`: off for tests and screenshot runs.
pub fn on_start(prefs: &mut SetupPrefs, loaded: bool, automatic: bool) -> Start {
    if prefs.done || !automatic {
        return Start::Nothing;
    }
    if prefs.started {
        return Start::Open;
    }
    if loaded {
        // Someone who used Spider (or Ferrum) before this assistant existed.
        prefs.done = true;
        return Start::Hint;
    }
    prefs.started = true;
    prefs.step = 0;
    Start::Open
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Welcome,
    Sync,
    Identity,
    Ssh,
    Accounts,
    Ai,
    Repos,
    Done,
}

impl Step {
    pub const ALL: [Step; 8] = [
        Step::Welcome,
        Step::Sync,
        Step::Identity,
        Step::Ssh,
        Step::Accounts,
        Step::Ai,
        Step::Repos,
        Step::Done,
    ];

    pub fn index(self) -> usize {
        Step::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    pub fn at(i: usize) -> Step {
        Step::ALL[i.min(Step::ALL.len() - 1)]
    }

    pub fn title(self) -> String {
        match self {
            Step::Welcome => t!("Welcome"),
            Step::Sync => t!("Sync"),
            Step::Identity => t!("Git identity"),
            Step::Ssh => t!("SSH keys"),
            Step::Accounts => t!("Accounts"),
            Step::Ai => t!("AI"),
            Step::Repos => t!("Repositories"),
            Step::Done => t!("Ready"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Step::Welcome => icons::SPARKLE,
            Step::Sync => icons::CLOUD,
            Step::Identity => icons::USER,
            Step::Ssh => icons::KEY,
            Step::Accounts => icons::USERS,
            Step::Ai => icons::ROBOT,
            Step::Repos => icons::FOLDER_OPEN,
            Step::Done => icons::CHECK_CIRCLE,
        }
    }
}

/// The open assistant (not saved).
#[derive(Default)]
pub struct Wizard {
    pub open: bool,
    step: usize,
    /// Global identity as read and as edited.
    identity: Option<(GlobalIdentity, GlobalIdentity)>,
    accounts: accounts::State,
    /// The GitHub CLI is signed in (read once per opening).
    gh: Option<bool>,
    /// There are SSH keys (read when a step is shown).
    ssh: Option<bool>,
    /// Signed in to Google while the assistant was open.
    signed_in_here: bool,
    icon: Option<egui::TextureHandle>,
}

impl Wizard {
    pub fn open_at(&mut self, step: usize) {
        self.open = true;
        self.step = step.min(Step::ALL.len() - 1);
        self.identity = None;
        self.gh = None;
        self.ssh = None;
    }

    pub fn step(&self) -> Step {
        Step::at(self.step)
    }

    fn go(&mut self, settings: &mut Settings, step: usize) {
        self.step = step.min(Step::ALL.len() - 1);
        self.ssh = None;
        settings.setup.step = self.step;
    }

    /// "Finish later": closes; the next start opens it here again.
    fn later(&mut self, settings: &mut Settings) {
        self.open = false;
        settings.setup.step = self.step;
        if !settings.setup.done {
            settings.setup.started = true;
        }
    }

    fn finish(&mut self, settings: &mut Settings) {
        self.open = false;
        settings.setup = SetupPrefs {
            done: true,
            started: false,
            step: 0,
        };
    }
}

/// What has been set up, for the side bar and the summary.
fn configured(step: Step, w: &Wizard, settings: &Settings) -> bool {
    match step {
        Step::Welcome | Step::Done => false,
        Step::Sync => settings.cloud.signed_in(),
        Step::Identity => w
            .identity
            .as_ref()
            .is_some_and(|(saved, _)| !saved.name.trim().is_empty() && !saved.email.is_empty()),
        Step::Ssh => w.ssh == Some(true),
        Step::Accounts => !settings.accounts.is_empty() || w.gh == Some(true),
        Step::Ai => settings.ai.enabled,
        Step::Repos => !settings.library.sources.is_empty() || !settings.library.repos.is_empty(),
    }
}

pub fn show(
    ctx: &egui::Context,
    w: &mut Wizard,
    settings: &mut Settings,
    cloud: &crate::cloud::Runtime,
    cmds: &mut Commands,
) {
    if !w.open {
        return;
    }
    if w.identity.is_none() {
        let id =
            spider_core::config::global_identity(&spider_core::cli::Git::new(std::env::temp_dir()));
        w.identity = Some((id.clone(), id));
    }
    if w.ssh.is_none() {
        let dir = spider_core::ssh::ssh_dir();
        w.ssh = Some(dir.is_some_and(|d| !spider_core::ssh::list_keys(&d).is_empty()));
    }
    if settings.cloud.signed_in() && !w.signed_in_here && w.step() == Step::Sync {
        w.signed_in_here = true;
    }
    let screen = ctx.content_rect();
    let size = egui::vec2(
        (screen.width() - 80.0).clamp(560.0, 900.0),
        (screen.height() - 80.0).clamp(420.0, 640.0),
    );
    let mut open = true;
    egui::Window::new(t!("Set up Spider"))
        .id(egui::Id::unique("setup-wizard"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size(size)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .frame({
            let style = ctx.global_style();
            theme::dialog_frame(&style).fill(style.visuals.window_fill.to_opaque())
        })
        .show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                steps_bar(ui, w, settings);
                ui.separator();
                ui.vertical(|ui| {
                    let body = ui.available_height() - 44.0;
                    egui::ScrollArea::vertical()
                        .id_salt("setup-body")
                        .max_height(body)
                        .auto_shrink([false, false])
                        .show(ui, |ui| page(ui, w, settings, cloud, cmds));
                    ui.separator();
                    buttons(ui, w, settings);
                });
            });
        });
    if !open {
        w.later(settings);
    }
}

fn steps_bar(ui: &mut egui::Ui, w: &mut Wizard, settings: &mut Settings) {
    ui.vertical(|ui| {
        ui.set_width(170.0);
        let total = Step::ALL.len();
        ui.add(
            egui::ProgressBar::new((w.step + 1) as f32 / total as f32)
                .desired_width(160.0)
                .text(t!("Step {} of {}", w.step + 1, total)),
        );
        ui.add_space(theme::SPACE_M);
        for (i, s) in Step::ALL.into_iter().enumerate() {
            let done = configured(s, w, settings);
            let mark = if done { icons::CHECK } else { s.icon() };
            let text = RichText::new(format!("{mark}  {}", s.title()));
            let text = if i == w.step {
                text.strong().color(theme::accent(ui))
            } else {
                text
            };
            if ui.selectable_label(i == w.step, text).clicked() {
                w.go(settings, i);
            }
        }
    });
}

fn buttons(ui: &mut egui::Ui, w: &mut Wizard, settings: &mut Settings) {
    let last = w.step + 1 == Step::ALL.len();
    ui.horizontal(|ui| {
        if ui.button(t!("Finish later")).clicked() {
            w.later(settings);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if last {
                let open =
                    egui::Button::new(RichText::new(t!("Open Spider")).color(theme::on_accent()))
                        .fill(theme::accent(ui));
                if ui.add(open).clicked() {
                    w.finish(settings);
                }
            } else {
                let next = egui::Button::new(
                    RichText::new(format!("{} {}", t!("Next"), icons::ARROW_RIGHT))
                        .color(theme::on_accent()),
                )
                .fill(theme::accent(ui));
                if ui.add(next).clicked() {
                    w.go(settings, w.step + 1);
                }
                if w.step() != Step::Welcome && ui.button(t!("Skip")).clicked() {
                    w.go(settings, w.step + 1);
                }
            }
            if w.step > 0
                && ui
                    .button(format!("{} {}", icons::ARROW_LEFT, t!("Back")))
                    .clicked()
            {
                w.go(settings, w.step - 1);
            }
        });
    });
}

fn heading(ui: &mut egui::Ui, title: String, text: String) {
    ui.label(theme::strong(title).size(18.0));
    ui.add_space(theme::SPACE_S);
    ui.label(text);
    ui.add_space(theme::SPACE_L);
}

fn page(
    ui: &mut egui::Ui,
    w: &mut Wizard,
    settings: &mut Settings,
    cloud: &crate::cloud::Runtime,
    cmds: &mut Commands,
) {
    match w.step() {
        Step::Welcome => welcome(ui, w, settings),
        Step::Sync => sync(ui, w, settings, cloud, cmds),
        Step::Identity => identity(ui, w, settings, cmds),
        Step::Ssh => {
            heading(
                ui,
                t!("SSH keys"),
                t!(
                    "With an SSH key, git talks to GitHub, GitLab and other servers without asking for passwords. Use a key you have or generate a new one."
                ),
            );
            accounts::ssh_keys(ui, &mut w.accounts, settings, cmds);
            ui.add_space(theme::SPACE_M);
            if ui
                .button(t!("Add a key to my account…"))
                .on_hover_text(t!(
                    "Generates or picks a key and uploads it to GitHub, GitLab or Gitea"
                ))
                .clicked()
            {
                cmds.push(Command::Hosted(crate::hosted::HostedCmd::SshSetup));
            }
        }
        Step::Accounts => {
            heading(
                ui,
                t!("Accounts"),
                t!(
                    "Sign in to GitHub, GitLab, Bitbucket, Azure DevOps or Gitea to see pull requests, issues and CI, and to clone your repositories."
                ),
            );
            let gh = *w
                .gh
                .get_or_insert_with(|| spider_core::forge::gh_cli_token("github.com").is_some());
            if gh {
                ui.label(
                    RichText::new(icons::text(
                        icons::CHECK,
                        t!("The GitHub CLI is signed in: Spider uses that login for github.com."),
                    ))
                    .color(crate::util::added_color(ui)),
                );
                ui.add_space(theme::SPACE_M);
            }
            accounts::accounts(ui, &mut w.accounts, settings, cmds);
        }
        Step::Ai => {
            heading(
                ui,
                t!("AI"),
                t!(
                    "Optional. Spider can write commit messages and pull request descriptions, explain changes and review branches with the provider you pick. Nothing is sent until you turn it on."
                ),
            );
            ui.checkbox(&mut settings.ai.enabled, t!("Use AI features"));
            if settings.ai.enabled {
                ui.add_space(theme::SPACE_M);
                crate::ui::ai_settings::ai_setup(ui, &mut settings.ai);
            } else {
                ui.weak(t!(
                    "Not now? \"Skip\" goes on; Settings > AI has the same choices later."
                ));
            }
        }
        Step::Repos => repos(ui, settings, cmds),
        Step::Done => done(ui, w, settings),
    }
}

fn welcome(ui: &mut egui::Ui, w: &mut Wizard, settings: &mut Settings) {
    let tex = w.icon.get_or_insert_with(|| {
        let size = 128;
        let img = egui::ColorImage::from_rgba_unmultiplied(
            [size as usize, size as usize],
            &crate::icon::rgba(size),
        );
        ui.ctx()
            .load_texture("setup-icon", img, egui::TextureOptions::LINEAR)
    });
    ui.horizontal(|ui| {
        ui.add(egui::Image::new((tex.id(), egui::vec2(72.0, 72.0))));
        ui.vertical(|ui| {
            ui.add_space(theme::SPACE_M);
            ui.label(theme::strong(t!("Welcome to Spider")).size(22.0));
            ui.label(t!("A few steps and you are ready. Every step can be skipped and changed later in Settings."));
        });
    });
    ui.add_space(theme::SPACE_XL);

    ui.label(theme::strong(t!("Language")));
    ui.horizontal(|ui| {
        for l in Language::ALL {
            ui.selectable_value(&mut settings.language, l, l.native_name());
        }
    });
    ui.add_space(theme::SPACE_L);
    ui.label(theme::strong(t!("Theme")));
    ui.horizontal(|ui| {
        for t in ThemeChoice::ALL {
            ui.selectable_value(&mut settings.theme, t, t.label());
        }
    });
    ui.add_space(theme::SPACE_L);
    ui.label(theme::strong(t!("Density")));
    ui.horizontal(|ui| {
        for d in [Density::Compact, Density::Comfortable] {
            ui.selectable_value(&mut settings.prefs.density, d, d.label());
        }
    });
}

fn sync(
    ui: &mut egui::Ui,
    w: &mut Wizard,
    settings: &mut Settings,
    cloud: &crate::cloud::Runtime,
    cmds: &mut Commands,
) {
    heading(
        ui,
        t!("Sync"),
        t!(
            "Sign in with Google to keep Spider's settings the same on every computer. They are kept in a hidden folder of your own Google Drive that only Spider can see; there is no Spider server."
        ),
    );
    crate::ui::sync::account_card(ui, settings, cloud, cmds);
    if w.signed_in_here && settings.cloud.last_sync > 0 && !cloud.busy() {
        ui.add_space(theme::SPACE_L);
        ui.label(t!(
            "Your settings were brought from Google Drive. The steps they cover can be skipped."
        ));
        if ui.button(t!("Go to the end")).clicked() {
            w.go(settings, Step::Done.index());
        }
    } else if !settings.cloud.signed_in() {
        ui.add_space(theme::SPACE_M);
        ui.weak(t!(
            "Not now? \"Skip\" goes on; File > Account & Sync… has it later."
        ));
    }
}

fn identity(ui: &mut egui::Ui, w: &mut Wizard, settings: &Settings, cmds: &mut Commands) {
    heading(
        ui,
        t!("Git identity"),
        t!("Your name and email go into every commit (git config --global)."),
    );
    let Some((saved, edit)) = w.identity.as_mut() else {
        return;
    };
    if let Some(acc) = &settings.cloud.account
        && edit.name.trim().is_empty()
        && edit.email.trim().is_empty()
        && ui
            .button(t!("Use my Google account ({})", acc.email))
            .clicked()
    {
        edit.name = acc.name.clone();
        edit.email = acc.email.clone();
    }
    egui::Grid::new("setup-identity")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(t!("Name"));
            ui.add(
                egui::TextEdit::singleline(&mut edit.name)
                    .hint_text(t!("Your Name"))
                    .desired_width(300.0),
            );
            ui.end_row();
            ui.label(t!("Email"));
            ui.add(
                egui::TextEdit::singleline(&mut edit.email)
                    .hint_text("you@example.com")
                    .desired_width(300.0),
            );
            ui.end_row();
        });
    let problem = identity_problem(edit);
    if let Some(p) = &problem {
        ui.colored_label(ui.visuals().warn_fg_color, p);
    }
    ui.add_space(theme::SPACE_M);
    let changed = saved != edit;
    if ui
        .add_enabled(
            changed && problem.is_none(),
            egui::Button::new(t!("Save global identity")),
        )
        .clicked()
    {
        cmds.push(Command::SetGlobalIdentity(edit.clone()));
        *saved = edit.clone();
    }
    if !changed && !saved.name.trim().is_empty() && !saved.email.is_empty() {
        ui.label(
            RichText::new(icons::text(icons::CHECK, t!("Saved")))
                .color(crate::util::added_color(ui)),
        );
    }
}

/// Why the identity cannot be saved, if it cannot.
pub fn identity_problem(id: &GlobalIdentity) -> Option<String> {
    let email = id.email.trim();
    if id.name.trim().is_empty() {
        Some(t!("Type your name."))
    } else if email.is_empty() {
        Some(t!("Type your email."))
    } else if !email.contains('@') || email.contains(' ') || email.ends_with('@') {
        Some(t!("This does not look like an email address."))
    } else {
        None
    }
}

fn repos(ui: &mut egui::Ui, settings: &mut Settings, cmds: &mut Commands) {
    heading(
        ui,
        t!("Repositories"),
        t!(
            "Pick the folder where you keep your projects: Spider finds the repositories in it and lists them in the Repository Manager."
        ),
    );
    let mut remove = None;
    for (i, s) in settings.library.sources.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(icons::FOLDER);
            ui.label(s.path.display().to_string());
            if ui
                .small_button(icons::X)
                .on_hover_text(t!("Remove"))
                .clicked()
            {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        settings.library.sources.remove(i);
    }
    if ui
        .button(icons::text(icons::FOLDER_PLUS, t!("Add projects folder…")))
        .clicked()
        && let Some(dir) = rfd::FileDialog::new().pick_folder()
    {
        add_source(settings, dir);
        cmds.push(Command::Repos(crate::repos::RepoCmd::Scan));
    }
    ui.add_space(theme::SPACE_L);
    ui.label(theme::strong(t!("Or start with one repository")));
    ui.horizontal(|ui| {
        if ui
            .button(icons::text(icons::FOLDER_OPEN, t!("Open repository…")))
            .clicked()
        {
            cmds.push(Command::OpenRepoDialog);
        }
        if ui
            .button(icons::text(icons::DOWNLOAD_SIMPLE, t!("Clone repository…")))
            .clicked()
        {
            cmds.push(Command::Dialog(Dialog::Clone {
                url: String::new(),
                parent: String::new(),
                name: String::new(),
            }));
        }
    });
}

/// Adds a source folder once.
pub fn add_source(settings: &mut Settings, dir: std::path::PathBuf) {
    if !settings.library.sources.iter().any(|s| s.path == dir) {
        settings.library.sources.push(crate::repos::SourceFolder {
            path: dir,
            ..Default::default()
        });
    }
}

fn done(ui: &mut egui::Ui, w: &mut Wizard, settings: &mut Settings) {
    heading(
        ui,
        t!("Ready"),
        t!(
            "This is what is set up. Anything can be changed in Settings, and this assistant is in Help > Setup wizard…"
        ),
    );
    for s in Step::ALL {
        if matches!(s, Step::Welcome | Step::Done) {
            continue;
        }
        let ok = configured(s, w, settings);
        ui.horizontal(|ui| {
            if ok {
                ui.label(RichText::new(icons::CHECK).color(crate::util::added_color(ui)));
            } else {
                ui.weak(icons::MINUS);
            }
            ui.label(s.title());
            if !ok {
                ui.weak(t!("(skipped)"));
                if ui.small_button(t!("Set up")).clicked() {
                    w.go(settings, s.index());
                }
            }
        });
    }
    ui.add_space(theme::SPACE_L);
    ui.label(theme::strong(t!("Good to know")));
    egui::Grid::new("setup-keys")
        .num_columns(2)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            for a in [
                Action::Palette,
                Action::ToggleTerminal,
                Action::ToggleAssistant,
                Action::Settings,
            ] {
                ui.label(RichText::new(crate::keymap::text(a)).monospace());
                ui.label(a.label());
                ui.end_row();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_on_the_first_run_only() {
        let mut p = SetupPrefs::default();
        assert_eq!(on_start(&mut p, false, true), Start::Open);
        assert!(p.started && !p.done);
        // Closed with "Finish later" at step 3: opens there again.
        p.step = 3;
        assert_eq!(on_start(&mut p, true, true), Start::Open);
        assert_eq!(p.step, 3);
        p.done = true;
        assert_eq!(on_start(&mut p, true, true), Start::Nothing);
    }

    #[test]
    fn existing_settings_get_a_hint_instead() {
        let mut p = SetupPrefs::default();
        assert_eq!(on_start(&mut p, true, true), Start::Hint);
        assert!(p.done);
        assert_eq!(on_start(&mut p, true, true), Start::Nothing);
    }

    #[test]
    fn never_by_itself_in_tests_or_screenshots() {
        let mut p = SetupPrefs::default();
        assert_eq!(on_start(&mut p, false, false), Start::Nothing);
        assert_eq!(p, SetupPrefs::default());
    }

    #[test]
    fn identity_needs_a_name_and_an_email() {
        let id = |name: &str, email: &str| GlobalIdentity {
            name: name.into(),
            email: email.into(),
        };
        assert!(identity_problem(&id("", "a@b.c")).is_some());
        assert!(identity_problem(&id("Ana", "")).is_some());
        assert!(identity_problem(&id("Ana", "ana")).is_some());
        assert!(identity_problem(&id("Ana", "ana@")).is_some());
        assert!(identity_problem(&id("Ana", "ana @x.com")).is_some());
        assert!(identity_problem(&id("Ana", "ana@x.com")).is_none());
    }

    #[test]
    fn steps_round_trip_and_sources_are_added_once() {
        for (i, s) in Step::ALL.into_iter().enumerate() {
            assert_eq!(s.index(), i);
            assert_eq!(Step::at(i), s);
        }
        assert_eq!(Step::at(99), Step::Done);
        let mut settings = Settings::default();
        add_source(&mut settings, "/p".into());
        add_source(&mut settings, "/p".into());
        assert_eq!(settings.library.sources.len(), 1);
    }
}
