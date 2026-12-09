//! The Git hooks window (Repository > Git hooks…): every hook with its
//! state, an editor with syntax colors, templates, turning hooks on and
//! off, deleting (a copy is kept), earlier versions and "Run now".

use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use eframe::egui::{self, Color32, RichText, text::LayoutJob, text::TextFormat};
use spider_core::cli::Git;
use spider_core::hooks::{self, HookInfo, HookState, Manager};

use crate::command::{Commands, Op};
use crate::icons;
use crate::tab::RepoTab;
use crate::ui::commit_box::HookLog;
use crate::ui::diff_text::{SideHighlighter, Spans, syntax_for, syntax_for_first_line};

/// Hooks shown before "Show all hooks" (the first ones of `hooks::NAMES`).
const COMMON: usize = 9;

/// "Run now": runs a hook as git would, its output going to `log`.
#[derive(Debug, Clone)]
pub enum HookOp {
    Run {
        name: String,
        args: String,
        message: String,
        log: HookLog,
    },
}

impl HookOp {
    pub fn label(&self) -> String {
        match self {
            HookOp::Run { name, .. } => t!("Run the {} hook", name),
        }
    }

    pub fn run(&self, git: &Git, progress: &dyn Fn(&str)) -> spider_core::Result<()> {
        match self {
            HookOp::Run {
                name,
                args,
                message,
                log,
            } => {
                let mut out = |l: &str| {
                    if let Ok(mut v) = log.lock() {
                        v.push(l.to_owned());
                    }
                    progress(l);
                };
                hooks::run(git, name, args, message, &mut out)
            }
        }
    }
}

#[derive(Default)]
pub struct HooksWindow {
    pub open: bool,
    dir: Option<PathBuf>,
    backups: PathBuf,
    hooks_path: Option<String>,
    managers: Vec<Manager>,
    list: Vec<HookInfo>,
    pub selected: Option<String>,
    /// The editor's text, and the text on disk.
    pub text: String,
    saved: String,
    error: Option<String>,
    note: Option<String>,
    show_all: bool,
    /// Editing hooks owned by a manager was confirmed.
    edit_managed: bool,
    confirm_delete: bool,
    args: String,
    message: String,
    log: HookLog,
    highlight: Option<(u64, bool, Vec<Spans>)>,
}

/// Opens the window for the tab's repository.
pub fn open(tab: &mut RepoTab) {
    tab.hooks.open = true;
    reload(tab);
}

fn reload(tab: &mut RepoTab) {
    let w = &mut tab.hooks;
    w.error = None;
    match hooks::dir(&tab.git) {
        Ok(d) => {
            w.list = hooks::list(&d);
            w.hooks_path = hooks::hooks_path_setting(&tab.git);
            w.managers = hooks::managers(tab.repo.path(), &d, w.hooks_path.as_deref());
            w.dir = Some(d);
        }
        Err(e) => {
            w.error = Some(e.to_string());
            w.list.clear();
            w.dir = None;
        }
    }
    w.backups = hooks::backup_dir(tab.repo.common_dir());
    if w.selected.is_none() {
        w.selected = w
            .list
            .iter()
            .find(|h| h.exists())
            .or(w.list.first())
            .map(|h| h.name.clone());
        let name = w.selected.clone();
        if let Some(n) = name {
            select(w, &n);
        }
    }
}

fn select(w: &mut HooksWindow, name: &str) {
    w.selected = Some(name.to_owned());
    w.confirm_delete = false;
    w.note = None;
    let info = w.list.iter().find(|h| h.name == name);
    w.saved = info
        .and_then(|h| h.path.as_ref())
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    w.text = w.saved.clone();
    w.args = hooks::sample_args(name).to_owned();
    if w.message.is_empty() {
        w.message = "feat: try the hook".into();
    }
    if let Ok(mut l) = w.log.lock() {
        l.clear();
    }
}

fn state_text(s: HookState) -> String {
    match s {
        HookState::Active => t!("Active"),
        HookState::NotExecutable => t!("Off (not executable)"),
        HookState::Disabled => t!("Off"),
        HookState::SampleOnly => t!("Sample only"),
        HookState::Missing => t!("Not set"),
    }
}

fn state_icon(s: HookState) -> &'static str {
    match s {
        HookState::Active => icons::CHECK_CIRCLE,
        HookState::NotExecutable | HookState::Disabled => icons::PROHIBIT,
        HookState::SampleOnly => icons::FILE_DASHED,
        HookState::Missing => icons::CIRCLE_DASHED,
    }
}

fn state_color(ui: &egui::Ui, s: HookState) -> Color32 {
    match s {
        HookState::Active => crate::util::added_color(ui),
        HookState::NotExecutable | HookState::Disabled => ui.visuals().warn_fg_color,
        _ => ui.visuals().weak_text_color(),
    }
}

/// When git runs a hook, in a few words.
fn describe(name: &str) -> String {
    match name {
        "pre-commit" => t!("Before a commit is made; failing stops the commit."),
        "prepare-commit-msg" => t!("Fills in the commit message before it is edited."),
        "commit-msg" => t!("Checks the commit message; failing stops the commit."),
        "post-commit" => t!("After a commit, to notify or clean up."),
        "pre-push" => t!("Before a push; failing stops the push."),
        "pre-rebase" => t!("Before a rebase; failing stops it."),
        "post-checkout" => t!("After a checkout or switch."),
        "post-merge" => t!("After a merge or pull."),
        "post-rewrite" => t!("After an amend or a rebase rewrote commits."),
        "pre-merge-commit" => t!("Before a merge commit is made."),
        "pre-auto-gc" => t!("Before git gc --auto runs."),
        "reference-transaction" => t!("Whenever references are updated."),
        n if hooks::server_side(n) => {
            t!("Runs on the server side, in repositories that are pushed to.")
        }
        _ => t!("See githooks(5) for when git runs it."),
    }
}

/// Draws the window, when open.
pub fn window(ctx: &egui::Context, tab: &mut RepoTab, cmds: &mut Commands) {
    if !tab.hooks.open {
        return;
    }
    let mut open = true;
    let mut reload_now = false;
    let busy = tab.busy();
    let title = t!("Git hooks of {}", tab.name);
    egui::Window::new(title)
        .id(egui::Id::unique("hooks-window"))
        .open(&mut open)
        .default_size([900.0, 620.0])
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            reload_now = body(ui, &mut tab.hooks, busy, cmds);
        });
    if reload_now {
        reload(tab);
    }
    if !open {
        tab.hooks.open = false;
    }
}

/// Returns true when the list should be read again.
fn body(ui: &mut egui::Ui, w: &mut HooksWindow, busy: bool, cmds: &mut Commands) -> bool {
    let mut reload = false;
    ui.horizontal(|ui| {
        if let Some(d) = &w.dir {
            ui.weak(t!("Folder: {}", d.display()));
            if ui
                .small_button(icons::FILE_MANAGER)
                .on_hover_text(t!("Show in file manager"))
                .clicked()
            {
                cmds.push(crate::command::Command::External(
                    crate::external::Launch::Reveal { path: d.clone() },
                ));
            }
        }
        if let Some(p) = &w.hooks_path {
            ui.weak(format!("(core.hooksPath = {p})"));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button(icons::REFRESH)
                .on_hover_text(t!("Refresh"))
                .clicked()
            {
                reload = true;
            }
        });
    });
    if !w.managers.is_empty() {
        let names: Vec<String> = w.managers.iter().map(Manager::name).collect();
        crate::theme::card(ui).show(ui, |ui| {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                icons::text(
                    icons::WARNING,
                    t!("These hooks are managed by {}.", names.join(", ")),
                ),
            );
            ui.label(t!(
                "Change them in its configuration: it may overwrite edits made here."
            ));
            if !w.edit_managed && ui.button(t!("Edit anyway")).clicked() {
                w.edit_managed = true;
            }
        });
    }
    if let Some(e) = &w.error {
        ui.colored_label(ui.visuals().error_fg_color, e);
    }
    ui.separator();
    let mut pick = None;
    egui::Panel::left("hooks-list")
        .resizable(true)
        .default_size(230.0)
        .show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (i, h) in w.list.iter().enumerate() {
                    let common = i < COMMON || !h.known || h.exists();
                    if !common && !w.show_all {
                        continue;
                    }
                    let on = w.selected.as_deref() == Some(h.name.as_str());
                    let dot = RichText::new(state_icon(h.state)).color(state_color(ui, h.state));
                    let resp = ui
                        .horizontal(|ui| {
                            ui.label(dot).on_hover_text(state_text(h.state));
                            ui.selectable_label(on, &h.name)
                        })
                        .inner
                        .on_hover_text(format!("{}\n{}", state_text(h.state), describe(&h.name)));
                    if resp.clicked() {
                        pick = Some(h.name.clone());
                    }
                }
                ui.add_space(6.0);
                ui.checkbox(&mut w.show_all, t!("Show all hooks"));
                ui.add_space(6.0);
                // What the icons mean.
                for s in [
                    HookState::Active,
                    HookState::Disabled,
                    HookState::SampleOnly,
                    HookState::Missing,
                ] {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(state_icon(s))
                                .color(state_color(ui, s))
                                .small(),
                        );
                        ui.label(RichText::new(state_text(s)).small().weak());
                    });
                }
            });
        });
    if let Some(n) = pick {
        select(w, &n);
    }
    egui::CentralPanel::default_margins().show(ui, |ui| {
        if editor(ui, w, busy, cmds) {
            reload = true;
        }
    });
    reload
}

/// The selected hook. Returns true after a change on disk.
fn editor(ui: &mut egui::Ui, w: &mut HooksWindow, busy: bool, cmds: &mut Commands) -> bool {
    let Some(name) = w.selected.clone() else {
        ui.weak(t!("Pick a hook on the left."));
        return false;
    };
    let Some(dir) = w.dir.clone() else {
        return false;
    };
    let Some(info) = w.list.iter().find(|h| h.name == name).cloned() else {
        return false;
    };
    let mut changed_disk = false;
    let mut result =
        |w: &mut HooksWindow, r: spider_core::Result<Option<PathBuf>>, ok: String| match r {
            Ok(saved) => {
                w.error = None;
                w.note = Some(match saved {
                    Some(p) => t!("{} A copy of the old version: {}", ok, p.display()),
                    None => ok,
                });
                changed_disk = true;
            }
            Err(e) => w.error = Some(e.to_string()),
        };

    ui.horizontal(|ui| {
        ui.heading(&name);
        ui.label(RichText::new(state_text(info.state)).color(state_color(ui, info.state)));
    });
    ui.weak(describe(&name));
    ui.add_space(4.0);

    if !info.exists() {
        ui.horizontal_wrapped(|ui| {
            ui.label(t!("Start from:"));
            let mut templates: Vec<&hooks::Template> = hooks::TEMPLATES
                .iter()
                .filter(|t| t.hook == name || t.hook.is_empty())
                .collect();
            templates.sort_by_key(|t| t.hook.is_empty());
            for tpl in templates {
                if ui.button(template_title(tpl.title)).clicked() {
                    w.text = tpl.text.to_owned();
                }
            }
            if let Some(sample) = &info.sample
                && ui
                    .button(t!("git's sample"))
                    .on_hover_text(sample.display().to_string())
                    .clicked()
            {
                w.text = std::fs::read_to_string(sample).unwrap_or_default();
            }
        });
        ui.add_space(4.0);
    }

    let editable = w.managers.is_empty() || w.edit_managed;
    let dirty = w.text != w.saved;
    ui.horizontal(|ui| {
        let save = ui.add_enabled(
            editable && dirty && !w.text.trim().is_empty(),
            crate::theme::primary(t!("Save")),
        );
        if save.clicked() {
            let r = hooks::write(&dir, &name, &w.text, &w.backups);
            result(w, r, t!("Saved."));
            if w.error.is_none() {
                w.saved = w.text.clone();
            }
        }
        if ui
            .add_enabled(dirty, egui::Button::new(t!("Revert")))
            .clicked()
        {
            w.text = w.saved.clone();
        }
        let on = info.state == HookState::Active;
        if info.exists() {
            let label = if on { t!("Turn off") } else { t!("Turn on") };
            let tip = if on {
                t!("Keeps the file; git skips the hook")
            } else {
                t!("git runs the hook again")
            };
            if ui
                .add_enabled(editable, egui::Button::new(label))
                .on_hover_text(tip)
                .clicked()
            {
                let r = hooks::set_enabled(&dir, &name, !on).map(|()| None);
                let done = if on {
                    t!("The hook is off.")
                } else {
                    t!("The hook is on.")
                };
                result(w, r, done);
            }
            if ui
                .add_enabled(editable, egui::Button::new(t!("Delete…")))
                .clicked()
            {
                w.confirm_delete = true;
            }
        }
        let backups = hooks::backups(&w.backups, &name);
        ui.add_enabled_ui(!backups.is_empty(), |ui| {
            ui.menu_button(t!("Earlier versions ({})", backups.len()), |ui| {
                for b in backups.iter().take(20) {
                    let when = crate::util::long_date(
                        b.time as i64,
                        spider_core::local_offset_minutes(),
                        true,
                    );
                    if ui
                        .button(when)
                        .on_hover_text(t!(
                            "Restore this version (the current one is kept as a copy)"
                        ))
                        .clicked()
                    {
                        let r = hooks::restore(&dir, &name, &b.path, &w.backups).map(|()| None);
                        result(w, r, t!("Restored."));
                        ui.close();
                    }
                }
            });
        });
    });
    if w.confirm_delete {
        crate::theme::card(ui).show(ui, |ui| {
            ui.label(t!(
                "Delete the {} hook? A copy is kept and can be restored from Earlier versions.",
                name
            ));
            ui.horizontal(|ui| {
                if ui.add(crate::theme::danger(t!("Delete"))).clicked() {
                    let r = hooks::delete(&dir, &name, &w.backups);
                    result(w, r, t!("Deleted."));
                    w.confirm_delete = false;
                }
                if ui.add(crate::theme::secondary(t!("Cancel"))).clicked() {
                    w.confirm_delete = false;
                }
            });
        });
    }
    if let Some(n) = &w.note {
        ui.weak(n);
    }
    if let Some(e) = &w.error {
        ui.colored_label(ui.visuals().error_fg_color, e);
    }
    ui.add_space(4.0);

    // The editor, with the output of "Run now" below it.
    let output_h = 150.0;
    let avail = (ui.available_height() - output_h - 70.0).max(160.0);
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let dark = ui.visuals().dark_mode;
    let text_color = ui.visuals().text_color();
    let cache = &mut w.highlight;
    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
        let job = highlight(buf.as_str(), &font, dark, text_color, cache);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    egui::ScrollArea::vertical()
        .id_salt("hook-text")
        .max_height(avail)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut w.text)
                    .id(egui::Id::unique(("hook-editor", &name)))
                    .code_editor()
                    .interactive(editable)
                    .desired_rows(18)
                    .desired_width(f32::INFINITY)
                    .layouter(&mut layouter),
            );
        });

    ui.separator();
    ui.horizontal(|ui| {
        let can_run = info.state == HookState::Active && !busy && !dirty;
        let run = ui
            .add_enabled(
                can_run,
                egui::Button::new(icons::text(icons::PLAY, t!("Run now"))),
            )
            .on_hover_text(t!(
                "Runs the hook as git would (git hook run), in the repository folder"
            ))
            .on_disabled_hover_text(if dirty {
                t!("Save the hook first")
            } else {
                t!("Only an active hook runs")
            });
        ui.label(t!("Arguments"));
        ui.add(egui::TextEdit::singleline(&mut w.args).desired_width(180.0))
            .on_hover_text(t!("{message file} becomes a file holding the test message"));
        if w.args.contains("{message file}") {
            ui.label(t!("Message"));
            ui.add(egui::TextEdit::singleline(&mut w.message).desired_width(200.0));
        }
        if run.clicked() {
            if let Ok(mut l) = w.log.lock() {
                l.clear();
            }
            cmds.run(Op::Hook(HookOp::Run {
                name: name.clone(),
                args: w.args.clone(),
                message: w.message.clone(),
                log: w.log.clone(),
            }));
        }
    });
    let lines = w.log.lock().map(|l| l.clone()).unwrap_or_default();
    egui::ScrollArea::vertical()
        .id_salt("hook-output")
        .max_height(output_h)
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if lines.is_empty() {
                ui.weak(t!("The output of Run now shows here."));
            }
            for l in &lines {
                ui.label(RichText::new(l).monospace());
            }
        });
    changed_disk
}

/// Syntax colors for the editor (cached while the text does not change).
fn highlight(
    text: &str,
    font: &egui::FontId,
    dark: bool,
    color: Color32,
    cache: &mut Option<(u64, bool, Vec<Spans>)>,
) -> LayoutJob {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    let key = h.finish();
    let lines: Vec<&str> = text.split('\n').collect();
    if cache.as_ref().is_none_or(|c| c.0 != key || c.1 != dark) {
        let first = lines.first().copied().unwrap_or_default();
        let syntax = syntax_for_first_line(first).or_else(|| syntax_for("hook.sh"));
        let spans = match syntax {
            Some(s) => {
                let mut hl = SideHighlighter::new(s, dark);
                while !hl.advance(|i| lines[i], lines.len()) {}
                hl.done
            }
            None => Vec::new(),
        };
        *cache = Some((key, dark, spans));
    }
    let spans = cache.as_ref().map(|c| &c.2);
    let fmt = |c: Color32| TextFormat::simple(font.clone(), c);
    let mut job = LayoutJob::default();
    for (i, line) in lines.iter().enumerate() {
        let mut pos = 0;
        if let Some(s) = spans.and_then(|s| s.get(i)) {
            for (r, c) in s {
                if r.start > pos && r.start <= line.len() {
                    job.append(&line[pos..r.start], 0.0, fmt(color));
                }
                let end = r.end.min(line.len());
                if r.start >= pos && end > r.start {
                    job.append(&line[r.start..end], 0.0, fmt(*c));
                    pos = end;
                }
            }
        }
        if pos < line.len() {
            job.append(&line[pos..], 0.0, fmt(color));
        }
        if i + 1 < lines.len() {
            job.append("\n", 0.0, fmt(color));
        }
    }
    job
}

/// The title of a template in the current language.
fn template_title(title: &str) -> String {
    match title {
        "Block commits on main and master" => t!("Block commits on main and master"),
        "Conventional commit message" => t!("Conventional commit message"),
        "Rust: cargo fmt --check" => t!("Rust: cargo fmt --check"),
        "Node: npm test before pushing" => t!("Node: npm test before pushing"),
        "Reject conflict markers" => t!("Reject conflict markers"),
        "Add the issue number from the branch name" => {
            t!("Add the issue number from the branch name")
        }
        "Empty shell script" => t!("Empty shell script"),
        other => other.to_owned(),
    }
}

/// The command that opens the window.
pub fn open_command() -> crate::command::Command {
    crate::ui::history_options::cmd(|t, _| open(t))
}

/// Palette entry.
pub fn palette_entries(
    _: &crate::settings::Settings,
    tab: Option<&RepoTab>,
    list: &mut Vec<crate::ui::palette::Entry>,
) {
    use crate::ui::palette::{Entry, Group};
    if tab.is_none() {
        return;
    }
    let mut e = Entry::new(Group::Commands, t!("Git hooks…"), "", open_command);
    e.icon = icons::HOOKS;
    e.keywords = "pre-commit commit-msg pre-push husky lefthook".into();
    list.push(e);
}

/// `hooks` dev step: opens the window (and selects `NAME` with `hooks:NAME`).
pub fn dev_step(tab: &mut RepoTab, arg: &str) {
    open(tab);
    if !arg.is_empty() {
        reload(tab);
        select(&mut tab.hooks, arg);
    }
}
