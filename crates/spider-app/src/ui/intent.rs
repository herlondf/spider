//! Branch intent: a Markdown plan per branch kept in git notes (see
//! `spider_core::intent`). The card above the history shows the current
//! branch's plan with its checklist; the editor writes it; the sidebar marks
//! branches that have one; pushing and fetching share them.

use eframe::egui::{self, RichText};
use spider_core::cli::Git;
use spider_core::intent;
use spider_core::sync::FetchOptions;

use crate::command::{Command, Commands, Op};
use crate::icons;
use crate::tab::RepoTab;
use crate::ui::history_options::cmd;

/// Sharing intents with a remote.
#[derive(Debug, Clone)]
pub enum IntentOp {
    Fetch(String),
    Push(String),
    /// The automatic fetch, followed by fetching the intents of the same remotes.
    AutoFetch(FetchOptions),
}

impl IntentOp {
    pub fn label(&self) -> String {
        match self {
            IntentOp::Fetch(r) => t!("Fetch branch intents from {}", r),
            IntentOp::Push(r) => t!("Push branch intents to {}", r),
            IntentOp::AutoFetch(o) => Op::FetchWith(o.clone()).label(),
        }
    }

    pub fn run(&self, git: &Git, progress: &dyn Fn(&str)) -> spider_core::Result<()> {
        let mut p = |l: &str| progress(l);
        match self {
            IntentOp::Fetch(r) => intent::fetch(git, r, &mut p).map(drop),
            IntentOp::Push(r) => intent::push(git, r, &mut p),
            IntentOp::AutoFetch(o) => {
                spider_core::sync::fetch(git, o, |l| progress(l))?;
                for r in &o.remotes {
                    // A remote without intents, or offline: the fetch itself worked.
                    let _ = intent::fetch(git, r, &mut p);
                }
                Ok(())
            }
        }
    }
}

struct Editor {
    branch: String,
    text: String,
    before: String,
    error: Option<String>,
    preview: egui_commonmark::CommonMarkCache,
}

#[derive(Default)]
pub struct IntentState {
    editor: Option<Editor>,
    /// The card above the history is folded.
    pub folded: bool,
    error: Option<String>,
    markdown: egui_commonmark::CommonMarkCache,
}

/// Opens the editor for a branch.
pub fn edit(tab: &mut RepoTab, branch: &str) {
    let before = tab.intents.get(branch).cloned().unwrap_or_default();
    tab.intent.editor = Some(Editor {
        branch: branch.to_owned(),
        text: if before.is_empty() {
            intent::template(&t!("Goal"), &t!("Plan"), &t!("Out of scope"))
        } else {
            before.clone()
        },
        before,
        error: None,
        preview: Default::default(),
    });
}

/// Saves (or, with empty text, removes) a branch's intent right away.
fn save(tab: &mut RepoTab, branch: &str, text: &str) -> Result<(), String> {
    intent::write(&tab.git, branch, text).map_err(|e| e.to_string())?;
    if text.trim().is_empty() {
        tab.intents.remove(branch);
    } else {
        let mut t = text.trim_end().to_owned();
        t.push('\n');
        tab.intents.insert(branch.to_owned(), t);
    }
    Ok(())
}

/// One line for tooltips: title and checklist progress.
pub fn summary(text: &str) -> String {
    let title = intent::title(text);
    match intent::checklist(text) {
        (_, 0) => title,
        (done, total) => t!("{} ({} of {} done)", title, done, total),
    }
}

/// Text to start a pull request description with.
pub fn pull_request_body(tab: &RepoTab, branch: &str) -> Option<String> {
    tab.intents.get(branch).map(|t| t.trim().to_owned())
}

/// The card above the history when the current branch has an intent.
pub fn card(ui: &mut egui::Ui, tab: &mut RepoTab) {
    let Some(branch) = tab.head.clone() else {
        return;
    };
    let Some(text) = tab.intents.get(&branch).cloned() else {
        return;
    };
    let (done, total) = intent::checklist(&text);
    let mut toggle = None;
    let mut edit_now = false;
    let st = &mut tab.intent;
    crate::theme::card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let caret = if st.folded {
                icons::COLLAPSED
            } else {
                icons::EXPANDED
            };
            if ui
                .small_button(caret)
                .on_hover_text(t!("Show or hide the plan"))
                .clicked()
            {
                st.folded = !st.folded;
            }
            ui.label(RichText::new(icons::INTENT).color(crate::theme::accent(ui)));
            ui.strong(intent::title(&text));
            ui.weak(t!("plan of {}", branch));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(icons::PENCIL_SIMPLE)
                    .on_hover_text(t!("Edit the intent"))
                    .clicked()
                {
                    edit_now = true;
                }
                if total > 0 {
                    ui.weak(t!("{} of {} done", done, total));
                    ui.add(
                        egui::ProgressBar::new(done as f32 / total as f32)
                            .desired_width(90.0)
                            .desired_height(6.0),
                    );
                }
            });
        });
        if st.folded {
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("intent-card")
            .max_height(180.0)
            .show(ui, |ui| {
                let mut n = 0;
                for line in text.lines() {
                    if intent::checklist(line).1 != 1 {
                        continue;
                    }
                    let mut on = intent::checklist(line).0 == 1;
                    let label = line
                        .split_once(']')
                        .map_or(line, |(_, rest)| rest)
                        .trim()
                        .to_owned();
                    if ui.checkbox(&mut on, label).changed() {
                        toggle = Some(n);
                    }
                    n += 1;
                }
                let rest: String = text
                    .lines()
                    .filter(|l| intent::checklist(l).1 == 0 && !l.trim_start().starts_with('#'))
                    .collect::<Vec<_>>()
                    .join("\n");
                if !rest.trim().is_empty() {
                    egui::CollapsingHeader::new(t!("Details"))
                        .id_salt("intent-details")
                        .default_open(total == 0)
                        .show(ui, |ui| {
                            egui_commonmark::CommonMarkViewer::new().show(
                                ui,
                                &mut st.markdown,
                                &intent::without_empty_items(&text),
                            );
                        });
                }
            });
        if let Some(e) = &st.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
    });
    if let Some(n) = toggle {
        let new = intent::toggle(&text, n);
        tab.intent.error = save(tab, &branch, &new).err();
    }
    if edit_now {
        edit(tab, &branch);
    }
}

/// The editor window, when open.
pub fn window(ctx: &egui::Context, tab: &mut RepoTab) {
    let Some(ed) = &mut tab.intent.editor else {
        return;
    };
    let mut open = true;
    let mut action: Option<bool> = None; // Some(true) = save, Some(false) = cancel
    let mut remove = false;
    egui::Window::new(t!("Intent of {}", ed.branch))
        .id(egui::Id::unique("intent-editor"))
        .open(&mut open)
        .default_size([820.0, 520.0])
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            ui.weak(t!(
                "What this branch is for, with a checklist. Kept in git notes ({}), it follows the branch through new commits and rebases.",
                intent::NOTES_REF
            ));
            ui.add_space(4.0);
            let h = (ui.available_height() - 50.0).max(200.0);
            ui.columns(2, |cols| {
                cols[0].strong(t!("Markdown"));
                egui::ScrollArea::vertical()
                    .id_salt("intent-text")
                    .max_height(h)
                    .show(&mut cols[0], |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut ed.text)
                                .id(egui::Id::unique("intent-text-edit"))
                                .code_editor()
                                .desired_rows(20)
                                .desired_width(f32::INFINITY),
                        );
                    });
                cols[1].strong(t!("Preview"));
                egui::ScrollArea::vertical()
                    .id_salt("intent-preview")
                    .max_height(h)
                    .show(&mut cols[1], |ui| {
                        egui_commonmark::CommonMarkViewer::new().show(
                            ui,
                            &mut ed.preview,
                            &intent::without_empty_items(&ed.text),
                        );
                    });
            });
            if let Some(e) = &ed.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.horizontal(|ui| {
                let (done, total) = intent::checklist(&ed.text);
                if total > 0 {
                    ui.weak(t!("{} of {} done", done, total));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(crate::theme::primary(t!("Save"))).clicked() {
                        action = Some(true);
                    }
                    if ui.add(crate::theme::secondary(t!("Cancel"))).clicked() {
                        action = Some(false);
                    }
                    if !ed.before.is_empty()
                        && ui
                            .add(crate::theme::secondary(t!("Remove")))
                            .on_hover_text(t!("Deletes the intent of this branch"))
                            .clicked()
                    {
                        remove = true;
                    }
                });
            });
        });
    let ed = tab.intent.editor.as_ref().expect("checked above");
    let (branch, text) = (ed.branch.clone(), ed.text.clone());
    let result = if remove {
        Some(save(tab, &branch, ""))
    } else if action == Some(true) {
        Some(save(tab, &branch, &text))
    } else {
        None
    };
    match result {
        Some(Err(e)) => {
            if let Some(ed) = &mut tab.intent.editor {
                ed.error = Some(e);
            }
        }
        Some(Ok(())) => tab.intent.editor = None,
        None if !open || action == Some(false) => tab.intent.editor = None,
        None => {}
    }
}

/// Items for a local branch's context menu.
pub fn branch_menu(ui: &mut egui::Ui, tab: &RepoTab, branch: &str, cmds: &mut Commands) {
    let has = tab.intents.contains_key(branch);
    let label = if has {
        t!("Edit intent…")
    } else {
        t!("Write intent…")
    };
    ui.menu_button(icons::text(icons::INTENT, t!("Intent")), |ui| {
        let b = branch.to_owned();
        if ui.button(label).clicked() {
            cmds.push(cmd(move |t, _| edit(t, &b)));
            ui.close();
        }
        if has && ui.button(t!("Remove intent")).clicked() {
            let b = branch.to_owned();
            cmds.push(cmd(move |t, _| {
                if let Err(e) = save(t, &b, "") {
                    t.error(e);
                }
            }));
            ui.close();
        }
        share_items(ui, tab, cmds);
    });
}

/// Push / fetch items, one per remote.
fn share_items(ui: &mut egui::Ui, tab: &RepoTab, cmds: &mut Commands) {
    if tab.remotes.is_empty() {
        return;
    }
    ui.separator();
    ui.add_enabled_ui(!tab.busy(), |ui| {
        for r in &tab.remotes {
            if ui.button(t!("Push intents to {}", r.name)).clicked() {
                cmds.run(Op::Intent(IntentOp::Push(r.name.clone())));
                ui.close();
            }
        }
        for r in &tab.remotes {
            if ui.button(t!("Fetch intents from {}", r.name)).clicked() {
                cmds.run(Op::Intent(IntentOp::Fetch(r.name.clone())));
                ui.close();
            }
        }
    });
}

/// "Branch intents" in the Repository menu.
pub fn repository_menu(ui: &mut egui::Ui, tab: &RepoTab, cmds: &mut Commands) {
    ui.menu_button(t!("Branch intents"), |ui| {
        if let Some(head) = tab.head.clone() {
            let label = if tab.intents.contains_key(&head) {
                t!("Edit intent of {}…", head)
            } else {
                t!("Write intent of {}…", head)
            };
            if ui.button(label).clicked() {
                cmds.push(cmd(move |t, _| edit(t, &head)));
                ui.close();
            }
        }
        share_items(ui, tab, cmds);
    });
}

/// Palette entries.
pub fn palette_entries(
    _: &crate::settings::Settings,
    tab: Option<&RepoTab>,
    list: &mut Vec<crate::ui::palette::Entry>,
) {
    use crate::ui::palette::{Entry, Group};
    let Some(tab) = tab else { return };
    if let Some(head) = tab.head.clone() {
        let mut e = Entry::new(
            Group::Commands,
            t!("Edit intent of {}…", head),
            "",
            move || {
                let h = head.clone();
                cmd(move |t, _| edit(t, &h))
            },
        );
        e.icon = icons::INTENT;
        e.keywords = "plan notes branch intent checklist".into();
        list.push(e);
    }
    for r in &tab.remotes {
        let name = r.name.clone();
        let mut e = Entry::new(
            Group::Commands,
            t!("Push intents to {}", r.name),
            "",
            move || Command::Run(Op::Intent(IntentOp::Push(name.clone()))),
        );
        e.icon = icons::INTENT;
        list.push(e);
        let name = r.name.clone();
        let mut e = Entry::new(
            Group::Commands,
            t!("Fetch intents from {}", r.name),
            "",
            move || Command::Run(Op::Intent(IntentOp::Fetch(name.clone()))),
        );
        e.icon = icons::INTENT;
        list.push(e);
    }
}

/// `intent[:BRANCH]` dev step: opens the editor for a branch (default: HEAD).
pub fn dev_step(tab: &mut RepoTab, arg: &str) {
    let branch = if arg.is_empty() {
        tab.head.clone().unwrap_or_default()
    } else {
        arg.to_owned()
    };
    edit(tab, &branch);
}
