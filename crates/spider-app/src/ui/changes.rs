//! Local changes: file lists (flat, tree or one combined list), the diff of
//! the selected file and the commit box.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use eframe::egui;
use spider_core::diff::{partial_patch, supports_line_staging};
use spider_core::ops::PatchTarget;
use spider_core::{ChangeKind, DiffSource, FileChange};

use crate::command::{Command, Commands, Op};
use crate::commit_prefs::ListMode;
use crate::settings::Settings;
use crate::tab::RepoTab;
use crate::theme;
use crate::ui::changes_rows::{self as rows, RowLook};
use crate::ui::changes_tools::{self, Tool};
use crate::ui::commit_box;
use crate::ui::dialogs::Dialog;
use crate::ui::diff_view::{Action, DiffAction, DiffMode};
use crate::ui::file_actions::{self, DiffSide};
use crate::util::change_label;

/// What the lists remember between frames.
#[derive(Default)]
pub struct ChangesUi {
    pub filter: String,
    /// Files picked with Ctrl/Shift-click, all from one list.
    pub picked: BTreeSet<String>,
    pub picked_source: Option<DiffSource>,
    anchor: Option<String>,
    /// Row order of each list in the last frame, for Shift-click ranges.
    order_unstaged: Vec<String>,
    order_staged: Vec<String>,
    ignored: Vec<String>,
    ignored_at: Option<Instant>,
    /// An open window of the changes view (ignore pattern, templates...).
    pub tool: Option<Tool>,
    pub commit: commit_box::CommitBox,
    /// A text field had focus in the last frame (Enter there is not a toggle).
    typing: bool,
    /// Open or close every folder of the tree view this frame.
    tree_open: Option<bool>,
    /// Folded folders of the tree view: (staged list, folder path).
    folded: BTreeSet<(bool, String)>,
    /// The folder last clicked in the tree view, for Delete; it gives way
    /// as soon as another file is selected (the file selection it saw).
    folder: Option<(DiffSource, String, Option<Selected>)>,
}

/// The selected file: its list and path.
type Selected = (DiffSource, String);

/// Files dragged from one list to the other.
struct DragFiles {
    source: DiffSource,
    paths: Vec<String>,
    /// Status of the first file, for the preview.
    kind: ChangeKind,
}

pub fn show(ui: &mut egui::Ui, tab: &mut RepoTab, settings: &mut Settings, cmds: &mut Commands) {
    egui::Panel::left("changes-lists")
        .resizable(true)
        .default_size(380.0)
        .show(ui, |ui| {
            egui::Panel::bottom("commit-box")
                .show(ui, |ui| commit_box::show(ui, tab, settings, cmds));
            egui::CentralPanel::default_margins().show(ui, |ui| lists(ui, tab, settings, cmds));
        });
    egui::CentralPanel::default_margins().show(ui, |ui| diff(ui, tab, cmds));
    changes_tools::show(ui.ctx(), tab, cmds);
    keys(ui, tab, settings, cmds);
    tab.changes.ui.typing = ui.ctx().memory(|m| m.focused().is_some());
    drag_preview(ui.ctx());
    if file_actions::external_diff_pressed(ui.ctx())
        && let Some(cmd) = external_diff(tab)
    {
        cmds.push(cmd);
    }
}

/// External diff of the selected change.
fn external_diff(tab: &RepoTab) -> Option<Command> {
    let (source, path) = tab.changes.selected.as_ref()?;
    Some(external_diff_of(tab, *source, path))
}

/// External diff of a change: the index (or HEAD, when staged) against the file.
fn external_diff_of(tab: &RepoTab, source: DiffSource, path: &str) -> Command {
    let cfg = spider_core::diff::DiffConfig {
        max_untracked_bytes: None,
        ..Default::default()
    };
    let file = match tab.repo.file_diff_with(source, path, &cfg) {
        Ok(Some(f)) => f,
        Ok(None) => return Command::Error(t!("No changes to show.")),
        Err(e) => return Command::Error(e.to_string()),
    };
    let right = if source == DiffSource::Staged {
        DiffSide::Blob
    } else {
        DiffSide::WorkDir
    };
    file_actions::external_diff(&tab.repo, &file, DiffSide::Blob, right)
}

/// Enter toggles staging of the selected files; Delete unstages staged
/// files and offers to discard unstaged ones.
fn keys(ui: &egui::Ui, tab: &mut RepoTab, settings: &Settings, cmds: &mut Commands) {
    let blocked = ui
        .ctx()
        .memory(|m| m.focused().is_some() || m.top_modal_layer().is_some())
        || tab.changes.ui.typing
        || tab.changes.ui.tool.is_some()
        || tab.busy()
        // Delete in the sidebar deletes the branch under its cursor.
        || tab.pane.pane == crate::ui::focus::Pane::Sidebar;
    let pressed = |key| ui.input(|i| i.key_pressed(key) && i.modifiers.is_none());
    let (enter, delete) = (pressed(egui::Key::Enter), pressed(egui::Key::Delete));
    if blocked || !(enter || delete) {
        return;
    }
    // A folder of the tree view clicked after the file selection.
    let folder = tab
        .changes
        .ui
        .folder
        .clone()
        .filter(|(_, _, seen)| *seen == tab.changes.selected);
    let (source, paths) = match (folder, tab.changes.selected.clone()) {
        (Some((source, dir, _)), _) => (source, folder_paths(tab, source, &dir)),
        (None, Some((source, path))) => (source, targets(tab, source, &path)),
        (None, None) => return,
    };
    if paths.is_empty() {
        return;
    }
    if delete && source != DiffSource::Staged {
        if let Some(d) = discard_dialog(tab, &paths) {
            cmds.push(Command::Dialog(d));
        }
        return;
    }
    toggle(tab, settings, cmds, source, paths);
}

/// The changed files under `dir` in one list.
fn folder_paths(tab: &RepoTab, source: DiffSource, dir: &str) -> Vec<String> {
    let list = if source == DiffSource::Staged {
        &tab.status.staged
    } else {
        &tab.status.unstaged
    };
    let prefix = format!("{dir}/");
    list.iter()
        .filter(|c| c.path.starts_with(&prefix))
        .map(|c| c.path.clone())
        .collect()
}

/// "Discard the changes in …?" for unstaged files.
fn discard_dialog(tab: &RepoTab, paths: &[String]) -> Option<Dialog> {
    let files: Vec<FileChange> = tab
        .status
        .unstaged
        .iter()
        .filter(|c| paths.contains(&c.path))
        .cloned()
        .collect();
    let text = match files.as_slice() {
        [] => return None,
        [f] if f.kind == ChangeKind::Untracked => {
            t!("Delete the new file {}? This cannot be undone.", f.path)
        }
        [f] => t!("Discard the changes in {}? This cannot be undone.", f.path),
        many => t!(
            "Discard the changes in {} files? This cannot be undone.",
            many.len()
        ),
    };
    Some(Dialog::confirm(
        &t!("Discard changes"),
        &text,
        Op::Discard(files),
        true,
    ))
}

fn drag_preview(ctx: &egui::Context) {
    let Some(drag) = egui::DragAndDrop::payload::<DragFiles>(ctx) else {
        return;
    };
    let first = drag.paths.first().map(String::as_str).unwrap_or_default();
    let to_staged = drag.source != DiffSource::Staged;
    rows::drag_preview(ctx, first, drag.paths.len(), drag.kind, to_staged);
}

/// The files of a drag in progress from `source`.
fn dragged(ctx: &egui::Context, source: DiffSource) -> Option<std::sync::Arc<DragFiles>> {
    egui::DragAndDrop::payload::<DragFiles>(ctx).filter(|d| d.source == source)
}

// ----- Acting on files -----

/// The files a row action applies to: all picked files when the row is one
/// of them, otherwise just the row.
fn targets(tab: &RepoTab, source: DiffSource, path: &str) -> Vec<String> {
    let st = &tab.changes.ui;
    if st.picked_source == Some(source) && st.picked.len() > 1 && st.picked.contains(path) {
        st.picked.iter().cloned().collect()
    } else {
        vec![path.to_owned()]
    }
}

/// Stages files, asking first when some are big and not in Git LFS.
pub(crate) fn stage(tab: &RepoTab, settings: &Settings, cmds: &mut Commands, paths: Vec<String>) {
    let all = paths.is_empty();
    let check: Vec<String> = if all {
        tab.status.unstaged.iter().map(|f| f.path.clone()).collect()
    } else {
        paths.clone()
    };
    let op = if all { Op::StageAll } else { Op::Stage(paths) };
    let big = settings
        .commit
        .large_file_threshold()
        .map(|limit| tab.repo.large_files(&check, limit))
        .unwrap_or_default();
    if big.is_empty() {
        cmds.run(op);
        return;
    }
    let list: Vec<String> = big
        .iter()
        .map(|(p, size)| format!("{p} ({})", commit_box::format_size(*size)))
        .collect();
    cmds.push(Command::Dialog(Dialog::confirm(
        &t!("Large files"),
        &t!(
            "These files are bigger than {} MB and are not tracked by Git LFS:\n\n{}\n\nStage them anyway?",
            settings.commit.large_file_mb,
            list.join("\n")
        ),
        op,
        false,
    )));
}

fn unstage_op(tab: &RepoTab, paths: Vec<String>) -> Op {
    if tab.changes.amend {
        Op::UnstageAmend(paths)
    } else {
        Op::Unstage(paths)
    }
}

fn toggle(
    tab: &RepoTab,
    settings: &Settings,
    cmds: &mut Commands,
    source: DiffSource,
    paths: Vec<String>,
) {
    if source == DiffSource::Staged {
        cmds.run(unstage_op(tab, paths));
    } else {
        stage(tab, settings, cmds, paths);
    }
}

/// Moves files dropped on a list into it.
fn drop_files(
    tab: &RepoTab,
    settings: &Settings,
    cmds: &mut Commands,
    drag: &DragFiles,
    onto: DiffSource,
) {
    if drag.source == onto || tab.busy() {
        return;
    }
    toggle(tab, settings, cmds, drag.source, drag.paths.clone());
}

fn click(tab: &mut RepoTab, source: DiffSource, path: &str, mods: egui::Modifiers) {
    let order = if source == DiffSource::Staged {
        tab.changes.ui.order_staged.clone()
    } else {
        tab.changes.ui.order_unstaged.clone()
    };
    let st = &mut tab.changes.ui;
    if st.picked_source != Some(source) {
        st.picked.clear();
        st.picked_source = Some(source);
    }
    if mods.command {
        if !st.picked.remove(path) {
            st.picked.insert(path.to_owned());
        }
        st.anchor = Some(path.to_owned());
    } else if mods.shift
        && let Some(a) = st
            .anchor
            .as_ref()
            .and_then(|a| order.iter().position(|p| p == a))
        && let Some(b) = order.iter().position(|p| p == path)
    {
        let (from, to) = (a.min(b), a.max(b));
        st.picked = order[from..=to].iter().cloned().collect();
    } else {
        st.picked = BTreeSet::from([path.to_owned()]);
        st.anchor = Some(path.to_owned());
    }
    tab.select_change(source, path.to_owned());
}

// ----- Lists -----

fn visible<'a>(files: &'a [FileChange], filter: &str, hide_untracked: bool) -> Vec<&'a FileChange> {
    let filter = filter.trim().to_lowercase();
    files
        .iter()
        .filter(|f| !(hide_untracked && f.kind == ChangeKind::Untracked))
        .filter(|f| filter.is_empty() || f.path.to_lowercase().contains(&filter))
        .collect()
}

fn lists(ui: &mut egui::Ui, tab: &mut RepoTab, settings: &mut Settings, cmds: &mut Commands) {
    let busy = tab.busy();
    if !tab.status.conflicted.is_empty() {
        ui.horizontal(|ui| {
            ui.colored_label(
                ui.visuals().error_fg_color,
                t!("⚠ Conflicts ({})", tab.status.conflicted.len()),
            );
        });
        for f in &tab.status.conflicted {
            let job = change_label(ui, ChangeKind::Conflicted, &f.path, None);
            if ui
                .add(egui::Button::selectable(false, job).truncate())
                .on_hover_text(t!("Open the conflict resolver"))
                .clicked()
            {
                cmds.push(Command::ResolveConflict(f.path.clone()));
            }
        }
        ui.separator();
    }

    toolbar(ui, tab, settings);
    let prefs = &settings.commit;
    let unstaged_all = tab.status.unstaged.clone();
    let staged_all = tab.status.staged.clone();
    let unstaged = visible(&unstaged_all, &tab.changes.ui.filter, prefs.hide_untracked);
    let staged = visible(&staged_all, &tab.changes.ui.filter, false);
    let mode = prefs.list_mode;
    refresh_ignored(tab, settings);

    if mode == ListMode::Combined {
        combined(ui, tab, settings, cmds, &unstaged, &staged);
        return;
    }

    // The room is shared by the number of rows, but each list keeps at
    // least a few rows; a folded staged list gives all of its room.
    let room = (ui.available_height() - 72.0).max(0.0);
    let half = if settings.commit.staged_collapsed {
        (room + 30.0).max(80.0)
    } else {
        // The smaller list is shown whole when it fits in half the room.
        let tree = mode == ListMode::Tree;
        let row = theme::row_height() + 1.0;
        let need_u = shown_rows(&unstaged, tree) as f32 * row + 6.0;
        let need_s = shown_rows(&staged, tree) as f32 * row + 6.0;
        let half = if need_u + need_s <= room || need_u <= room / 2.0 {
            need_u
        } else if need_s <= room / 2.0 {
            room - need_s
        } else {
            room / 2.0
        };
        // Neither list is ever squeezed out: each keeps a row or two.
        let min = (row * 2.0).min(room / 2.0);
        half.clamp(min, (room - min).max(min))
    };
    let can_unstaged = !busy && !tab.status.unstaged.is_empty();
    let mut folded = settings.commit.unstaged_collapsed;
    rows::fold_header(
        ui,
        &t!("Unstaged"),
        tab.status.unstaged.len(),
        &mut folded,
        |ui| {
            if rows::tool_button(ui, can_unstaged, crate::icons::TRASH, &t!("Discard all…"))
                .clicked()
            {
                cmds.push(Command::Dialog(Dialog::confirm(
                &t!("Discard all changes"),
                &t!("Throw away all unstaged changes, including new files? This cannot be undone."),
                Op::Discard(tab.status.unstaged.clone()),
                true,
            )));
            }
            // Leaves room for the absorb and split buttons on its left.
            let stage_all =
                rows::icon_text_button(ui, crate::icons::ARROW_DOWN, &t!("Stage all"), 72.0);
            let resp = ui
                .add_enabled(can_unstaged, stage_all)
                .on_hover_text(t!("Stage all"));
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, can_unstaged, t!("Stage all"))
            });
            if resp.clicked() {
                stage(tab, settings, cmds, Vec::new());
            }
            let can_absorb = !busy && !tab.status.is_empty() && tab.head.is_some();
            let label = t!("Absorb into commits…");
            if rows::tool_button(ui, can_absorb, crate::icons::ARROWS_IN_SIMPLE, &label).clicked() {
                cmds.push(Command::Dialog(crate::ui::absorb::open(tab)));
            }
            let label = t!(
                "Split into commits… ({})",
                crate::ui::ai_common::menu_hint(ui.ctx())
            );
            if rows::tool_button(ui, can_absorb, crate::icons::AI, &label).clicked() {
                cmds.push(Command::Ai(crate::ai::AiCmd::Split));
            }
        },
    );
    settings.commit.unstaged_collapsed = folded;
    if !folded {
        unstaged_list(ui, tab, settings, cmds, &unstaged, half);
    }

    ui.add_space(theme::SPACE_S);
    staged_section(ui, tab, settings, cmds, &staged);
    tab.changes.ui.tree_open = None;
}

/// Rows a list takes: its files, plus its folders in the tree view (at
/// least one, for the empty-list note).
fn shown_rows(files: &[&FileChange], tree: bool) -> usize {
    let mut n = files.len().max(1);
    if tree {
        let dirs: BTreeSet<&str> = files
            .iter()
            .filter_map(|f| f.path.rsplit_once('/').map(|(d, _)| d))
            .collect();
        n += dirs.len();
    }
    n
}

fn unstaged_list(
    ui: &mut egui::Ui,
    tab: &mut RepoTab,
    settings: &mut Settings,
    cmds: &mut Commands,
    unstaged: &[&FileChange],
    half: f32,
) {
    let mut order = Vec::new();
    let top = ui.cursor().top();
    let out = egui::ScrollArea::vertical()
        .id_salt("unstaged")
        .max_height(half)
        // Low windows: the staged list keeps its share.
        .min_scrolled_height(half.min(64.0))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            file_list(
                ui,
                tab,
                settings,
                cmds,
                unstaged,
                DiffSource::Unstaged,
                &mut order,
            );
            if unstaged.is_empty() {
                ui.weak(t!("No unstaged changes."));
            }
            ignored_section(ui, tab, settings, cmds);
        });
    tab.changes.ui.order_unstaged = order;
    drop_zone(
        ui,
        tab,
        settings,
        cmds,
        shown(ui, top, out.inner_rect),
        DiffSource::Unstaged,
    );
}

fn staged_section(
    ui: &mut egui::Ui,
    tab: &mut RepoTab,
    settings: &mut Settings,
    cmds: &mut Commands,
    staged: &[&FileChange],
) {
    let busy = tab.busy();
    let title = if tab.changes.amend {
        t!("Staged + last commit")
    } else {
        t!("Staged")
    };
    let can_staged = !busy && !tab.status.staged.is_empty();
    let mut folded = settings.commit.staged_collapsed;
    rows::fold_header(ui, &title, tab.status.staged.len(), &mut folded, |ui| {
        let unstage_all =
            rows::icon_text_button(ui, crate::icons::ARROW_UP, &t!("Unstage all"), 8.0);
        let resp = ui
            .add_enabled(can_staged, unstage_all)
            .on_hover_text(t!("Unstage all"));
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, can_staged, t!("Unstage all"))
        });
        if resp.clicked() {
            if tab.changes.amend {
                let all = tab.status.staged.iter().map(|f| f.path.clone()).collect();
                cmds.run(Op::UnstageAmend(all));
            } else {
                cmds.run(Op::UnstageAll);
            }
        }
    });
    settings.commit.staged_collapsed = folded;
    if folded {
        tab.changes.ui.order_staged.clear();
        return;
    }
    let mut order = Vec::new();
    let top = ui.cursor().top();
    let out = egui::ScrollArea::vertical()
        .id_salt("staged")
        .auto_shrink([false, false])
        .min_scrolled_height(theme::row_height())
        .show(ui, |ui| {
            file_list(
                ui,
                tab,
                settings,
                cmds,
                staged,
                DiffSource::Staged,
                &mut order,
            );
            if staged.is_empty() {
                ui.weak(t!("Nothing staged yet."));
            }
        });
    tab.changes.ui.order_staged = order;
    drop_zone(
        ui,
        tab,
        settings,
        cmds,
        shown(ui, top, out.inner_rect),
        DiffSource::Staged,
    );
}

/// Filter field and the options menu.
fn toolbar(ui: &mut egui::Ui, tab: &mut RepoTab, settings: &mut Settings) {
    ui.horizontal(|ui| {
        let prefs = &mut settings.commit;
        // A frameless icon like its neighbours.
        let gear = egui::Button::new(egui::RichText::new(crate::icons::SETTINGS).size(14.0))
            .frame_when_inactive(false);
        egui::containers::menu::MenuButton::from_button(gear)
            .ui(ui, |ui| {
                ui.label(t!("Show files as"));
                for (mode, label) in [
                    (ListMode::Flat, t!("Flat list")),
                    (ListMode::Tree, t!("Tree")),
                    (ListMode::Combined, t!("Single list")),
                ] {
                    if ui.radio(prefs.list_mode == mode, label).clicked() {
                        prefs.list_mode = mode;
                    }
                }
                ui.separator();
                ui.checkbox(&mut prefs.hide_untracked, t!("Hide untracked files"));
                if ui
                    .checkbox(&mut prefs.show_ignored, t!("Show ignored files"))
                    .changed()
                {
                    tab.changes.ui.ignored_at = None;
                }
                ui.separator();
                if ui.button(t!("Add .gitignore template…")).clicked() {
                    tab.changes.ui.tool = Some(Tool::templates());
                    ui.close();
                }
            })
            .0
            .on_hover_text(t!("List options"));
        let is_tree = prefs.list_mode == ListMode::Tree;
        let (icon, hint) = if is_tree {
            (crate::icons::LIST, t!("Show as a list"))
        } else {
            (crate::icons::TREE_STRUCTURE, t!("Show as a folder tree"))
        };
        if rows::tool_button(ui, true, icon, &hint).clicked() {
            prefs.list_mode = if is_tree {
                ListMode::Flat
            } else {
                ListMode::Tree
            };
        }
        if is_tree {
            // Folder icons (the arrows are the absorb button's), set apart
            // from the view toggle.
            ui.separator();
            if rows::tool_button(
                ui,
                true,
                crate::icons::FOLDER_OPEN,
                &t!("Expand all folders"),
            )
            .clicked()
            {
                tab.changes.ui.tree_open = Some(true);
            }
            if rows::tool_button(ui, true, crate::icons::FOLDER, &t!("Collapse all folders"))
                .clicked()
            {
                tab.changes.ui.tree_open = Some(false);
            }
        }
        ui.add_space(theme::SPACE_XS);
        ui.add(
            egui::TextEdit::singleline(&mut tab.changes.ui.filter)
                .hint_text(t!("Filter files"))
                .desired_width(f32::INFINITY),
        );
    });
    ui.add_space(2.0);
}

fn refresh_ignored(tab: &mut RepoTab, settings: &Settings) {
    let st = &mut tab.changes.ui;
    if !settings.commit.show_ignored {
        st.ignored.clear();
        st.ignored_at = None;
        return;
    }
    if st
        .ignored_at
        .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
    {
        return;
    }
    st.ignored = tab.repo.ignored_files().unwrap_or_default();
    st.ignored_at = Some(Instant::now());
}

fn ignored_section(ui: &mut egui::Ui, tab: &RepoTab, settings: &Settings, cmds: &mut Commands) {
    if !settings.commit.show_ignored {
        return;
    }
    let filter = tab.changes.ui.filter.trim().to_lowercase();
    let list: Vec<&String> = tab
        .changes
        .ui
        .ignored
        .iter()
        .filter(|p| filter.is_empty() || p.to_lowercase().contains(&filter))
        .collect();
    ui.add_space(4.0);
    egui::CollapsingHeader::new(t!("Ignored ({})", list.len()))
        .id_salt("ignored-files")
        .default_open(false)
        .show(ui, |ui| {
            for p in list {
                ui.weak(p).context_menu(|ui| {
                    if ui.button(t!("Copy relative path")).clicked() {
                        cmds.push(Command::Copy(p.clone()));
                        ui.close();
                    }
                    if ui.button(t!("Copy full path")).clicked() {
                        cmds.push(Command::Copy(full_path(tab, p)));
                        ui.close();
                    }
                });
            }
        });
}

fn full_path(tab: &RepoTab, path: &str) -> String {
    tab.path().join(path).display().to_string()
}

/// The part of the panel a list takes: from `top` down to where drawing
/// stopped (a scroll area's `inner_rect` can reach further).
fn shown(ui: &egui::Ui, top: f32, inner: egui::Rect) -> egui::Rect {
    egui::Rect::from_x_y_ranges(inner.x_range(), top..=ui.cursor().top())
}

/// Accepts files dragged from the other list.
fn drop_zone(
    ui: &mut egui::Ui,
    tab: &RepoTab,
    settings: &Settings,
    cmds: &mut Commands,
    rect: egui::Rect,
    onto: DiffSource,
) {
    let id = ui.scope_id().with(("drop", onto == DiffSource::Staged));
    let resp = ui.interact(rect, id, egui::Sense::hover());
    // While files of the other list are dragged, this list shows it takes them.
    if let Some(drag) = egui::DragAndDrop::payload::<DragFiles>(ui.ctx())
        && drag.source != onto
    {
        let hint = match (onto == DiffSource::Staged, drag.paths.len()) {
            (true, 1) => t!("Drop to stage"),
            (true, n) => t!("Drop to stage {} files", n),
            (false, 1) => t!("Drop to unstage"),
            (false, n) => t!("Drop to unstage {} files", n),
        };
        rows::drop_highlight(ui, rect, &hint, resp.contains_pointer());
    }
    // Only take the payload when it comes from the other list.
    let from_other = resp
        .dnd_hover_payload::<DragFiles>()
        .is_some_and(|d| d.source != onto);
    if from_other && let Some(drag) = resp.dnd_release_payload::<DragFiles>() {
        drop_files(tab, settings, cmds, &drag, onto);
    }
}

fn file_list(
    ui: &mut egui::Ui,
    tab: &mut RepoTab,
    settings: &Settings,
    cmds: &mut Commands,
    files: &[&FileChange],
    source: DiffSource,
    order: &mut Vec<String>,
) {
    ui.spacing_mut().item_spacing.y = 1.0;
    if settings.commit.list_mode == ListMode::Tree {
        let root = Node::build(files);
        tree(ui, tab, settings, cmds, &root, "", 0, source, order);
    } else {
        for f in files {
            order.push(f.path.clone());
            file_row(ui, tab, settings, cmds, f, source, None, None);
        }
    }
}

/// Folders of the tree view.
#[derive(Default)]
struct Node<'a> {
    dirs: BTreeMap<&'a str, Node<'a>>,
    files: Vec<&'a FileChange>,
}

impl<'a> Node<'a> {
    fn build(files: &[&'a FileChange]) -> Self {
        let mut root = Node::default();
        for f in files {
            let mut node = &mut root;
            let mut parts: Vec<&str> = f.path.split('/').collect();
            parts.pop();
            for p in parts {
                node = node.dirs.entry(p).or_default();
            }
            node.files.push(f);
        }
        root
    }

    fn all_paths(&self, out: &mut Vec<String>) {
        for d in self.dirs.values() {
            d.all_paths(out);
        }
        out.extend(self.files.iter().map(|f| f.path.clone()));
    }
}

/// Indent of each folder level in the tree view.
const TREE_INDENT: f32 = 16.0;

#[allow(clippy::too_many_arguments)]
fn tree(
    ui: &mut egui::Ui,
    tab: &mut RepoTab,
    settings: &Settings,
    cmds: &mut Commands,
    node: &Node,
    prefix: &str,
    depth: usize,
    source: DiffSource,
    order: &mut Vec<String>,
) {
    for (name, child) in &node.dirs {
        // Folders with a single subfolder and no files are shown as one row.
        let mut label = (*name).to_owned();
        let mut child = child;
        while child.files.is_empty() && child.dirs.len() == 1 {
            let (n, c) = child.dirs.iter().next().expect("one folder");
            label = format!("{label}/{n}");
            child = c;
        }
        let dir = format!("{prefix}{label}");
        let key = (source == DiffSource::Staged, dir.clone());
        let folded = &mut tab.changes.ui.folded;
        match tab.changes.ui.tree_open {
            Some(true) => {
                folded.remove(&key);
            }
            Some(false) => {
                folded.insert(key.clone());
            }
            None => {}
        }
        let open = !folded.contains(&key);
        let picked =
            tab.changes.ui.folder.as_ref().is_some_and(|(s, d, seen)| {
                *s == source && *d == dir && *seen == tab.changes.selected
            });
        let resp = folder_row(ui, &label, depth, open, picked);
        if resp.clicked() || resp.secondary_clicked() {
            tab.changes.ui.folder = Some((source, dir.clone(), tab.changes.selected.clone()));
        }
        if resp.clicked() {
            let folded = &mut tab.changes.ui.folded;
            if open {
                folded.insert(key);
            } else {
                folded.remove(&key);
            }
        }
        let mut paths = Vec::new();
        child.all_paths(&mut paths);
        resp.context_menu(|ui| {
            folder_menu(ui, tab, settings, cmds, source, &dir, paths);
        });
        if open {
            tree(
                ui,
                tab,
                settings,
                cmds,
                child,
                &format!("{dir}/"),
                depth + 1,
                source,
                order,
            );
        }
    }
    for f in &node.files {
        order.push(f.path.clone());
        file_row(ui, tab, settings, cmds, f, source, Some(depth), None);
    }
}

/// A folder of the tree view: caret, folder icon and name, lined up with
/// the file rows.
fn folder_row(
    ui: &mut egui::Ui,
    label: &str,
    depth: usize,
    open: bool,
    picked: bool,
) -> egui::Response {
    let height = theme::row_height();
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        if picked {
            ui.painter()
                .rect_filled(rect, theme::RADIUS, v.selection.bg_fill);
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(rect, theme::RADIUS, v.widgets.hovered.weak_bg_fill);
        }
        let painter = ui.painter_at(rect);
        let y = rect.center().y;
        let x = rect.left() + theme::SPACE_S + depth as f32 * TREE_INDENT;
        let weak = v.weak_text_color();
        let (caret, folder) = if open {
            (crate::icons::EXPANDED, crate::icons::FOLDER_OPEN)
        } else {
            (crate::icons::COLLAPSED, crate::icons::FOLDER)
        };
        let left = egui::Align2::LEFT_CENTER;
        painter.text(
            egui::pos2(x, y),
            left,
            caret,
            egui::FontId::proportional(11.0),
            weak,
        );
        painter.text(
            egui::pos2(x + 14.0, y),
            left,
            folder,
            egui::FontId::proportional(14.0),
            weak,
        );
        painter.text(
            egui::pos2(x + 34.0, y),
            left,
            label,
            egui::FontId::proportional(13.0),
            v.text_color(),
        );
    }
    resp
}

fn folder_menu(
    ui: &mut egui::Ui,
    tab: &RepoTab,
    settings: &Settings,
    cmds: &mut Commands,
    source: DiffSource,
    dir: &str,
    paths: Vec<String>,
) {
    ui.add_enabled_ui(!tab.busy(), |ui| {
        let label = if source == DiffSource::Staged {
            t!("Unstage folder")
        } else {
            t!("Stage folder")
        };
        let key = if source == DiffSource::Staged {
            "Enter / Del"
        } else {
            "Enter"
        };
        if ui
            .add(egui::Button::new(label).shortcut_text(key))
            .clicked()
        {
            toggle(tab, settings, cmds, source, paths.clone());
            ui.close();
        }
        if source == DiffSource::Unstaged
            && ui
                .add(egui::Button::new(t!("Discard folder changes…")).shortcut_text("Del"))
                .clicked()
        {
            if let Some(d) = discard_dialog(tab, &paths) {
                cmds.push(Command::Dialog(d));
            }
            ui.close();
        }
        if ui.button(t!("Ignore folder")).clicked() {
            changes_tools::ignore(tab, cmds, &format!("/{dir}/"), vec![dir.to_owned()]);
            ui.close();
        }
    });
    ui.separator();
    if ui.button(t!("Copy relative path")).clicked() {
        cmds.push(Command::Copy(dir.to_owned()));
        ui.close();
    }
    if ui.button(t!("Copy full path")).clicked() {
        cmds.push(Command::Copy(full_path(tab, dir)));
        ui.close();
    }
}

/// One list with a checkbox per file: checked when fully staged.
fn combined(
    ui: &mut egui::Ui,
    tab: &mut RepoTab,
    settings: &mut Settings,
    cmds: &mut Commands,
    unstaged: &[&FileChange],
    staged: &[&FileChange],
) {
    let busy = tab.busy();
    let mut rows: BTreeMap<&str, (Option<&FileChange>, Option<&FileChange>)> = BTreeMap::new();
    for f in unstaged {
        rows.entry(f.path.as_str()).or_default().0 = Some(f);
    }
    for f in staged {
        rows.entry(f.path.as_str()).or_default().1 = Some(f);
    }
    rows::header(ui, &t!("Changes"), rows.len(), |ui| {
        ui.add_enabled_ui(!busy, |ui| {
            let icon = |i: &str, t: String| egui::Button::new(crate::icons::text(i, t)).small();
            if !tab.status.staged.is_empty()
                && ui
                    .add(icon(crate::icons::ARROW_UP, t!("Unstage all")))
                    .clicked()
            {
                let all = tab.status.staged.iter().map(|f| f.path.clone()).collect();
                cmds.run(unstage_op(tab, all));
            }
            if !tab.status.unstaged.is_empty()
                && ui
                    .add(icon(crate::icons::ARROW_DOWN, t!("Stage all")))
                    .clicked()
            {
                stage(tab, settings, cmds, Vec::new());
            }
        });
    });
    let mut order = Vec::new();
    egui::ScrollArea::vertical()
        .id_salt("combined")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (unstaged, staged) in rows.values() {
                let (f, source) = match (unstaged, staged) {
                    (Some(u), _) => (*u, DiffSource::Unstaged),
                    (None, Some(s)) => (*s, DiffSource::Staged),
                    (None, None) => continue,
                };
                order.push(f.path.clone());
                let state = match (unstaged.is_some(), staged.is_some()) {
                    (false, true) => Some(true),
                    (true, true) => None,
                    _ => Some(false),
                };
                file_row(ui, tab, settings, cmds, f, source, None, Some(state));
            }
            if rows.is_empty() {
                ui.weak(t!("No local changes."));
            }
            ignored_section(ui, tab, settings, cmds);
        });
    // Picks in the combined list all count as unstaged rows.
    tab.changes.ui.order_unstaged = order.clone();
    tab.changes.ui.order_staged = order;
}

/// A file row. `check` adds the stage checkbox of the combined list:
/// `Some(staged)`, or `None` when the file is partly staged.
#[allow(clippy::too_many_arguments)]
fn file_row(
    ui: &mut egui::Ui,
    tab: &mut RepoTab,
    settings: &Settings,
    cmds: &mut Commands,
    f: &FileChange,
    source: DiffSource,
    // Some(level) in the tree view: only the name, indented.
    tree_depth: Option<usize>,
    check: Option<Option<bool>>,
) {
    let name_only = tree_depth.is_some();
    let busy = tab.busy();
    let selected = tab
        .changes
        .selected
        .as_ref()
        .is_some_and(|(s, p)| p == &f.path && (*s == source || check.is_some()))
        || (tab.changes.ui.picked_source == Some(source)
            && tab.changes.ui.picked.len() > 1
            && tab.changes.ui.picked.contains(&f.path));
    // Rows of a drag in progress are drawn faded.
    let dimmed = dragged(ui.ctx(), source).is_some_and(|d| d.paths.contains(&f.path));
    let lead = if check.is_some() { 22.0 } else { 0.0 }
        + tree_depth.map_or(0.0, |d| d as f32 * TREE_INDENT + 14.0);
    let look = RowLook {
        kind: f.kind,
        path: &f.path,
        old_path: f.old_path.as_deref(),
        name_only,
        selected,
        dimmed,
        lead,
    };
    let resp = rows::row(ui, &look);
    if let Some(state) = check {
        let mut on = state.unwrap_or(false);
        let r = egui::Rect::from_center_size(
            egui::pos2(resp.rect.left() + 12.0, resp.rect.center().y),
            egui::vec2(18.0, 18.0),
        );
        let boxed = ui.put(
            r,
            egui::Checkbox::without_text(&mut on).indeterminate(state.is_none()),
        );
        if boxed.clicked() && !busy {
            if state == Some(true) {
                cmds.run(unstage_op(tab, vec![f.path.clone()]));
            } else {
                stage(tab, settings, cmds, vec![f.path.clone()]);
            }
        }
    }
    if check.is_none() && resp.drag_started() {
        let paths = targets(tab, source, &f.path);
        resp.dnd_set_drag_payload(DragFiles {
            source,
            paths,
            kind: f.kind,
        });
    }
    if resp.clicked() {
        let mods = ui.input(|i| i.modifiers);
        click(tab, source, &f.path, mods);
    }
    if resp.double_clicked() && !busy {
        if check == Some(Some(true)) || (check.is_none() && source == DiffSource::Staged) {
            cmds.run(unstage_op(tab, vec![f.path.clone()]));
        } else {
            stage(tab, settings, cmds, vec![f.path.clone()]);
        }
    }
    let what = rows::kind_name(f.kind);
    let hover = if check.is_some() {
        t!(
            "{}\nClick the box or press Enter to stage or unstage",
            f.path
        )
    } else if source == DiffSource::Staged {
        t!(
            "{}\nDouble-click, press Enter or drag up to unstage",
            f.path
        )
    } else {
        t!(
            "{}\nDouble-click, press Enter or drag down to stage",
            f.path
        )
    };
    resp.on_hover_text(format!("{what}: {hover}"))
        .context_menu(|ui| file_menu(ui, tab, settings, cmds, f, source));
}

fn file_menu(
    ui: &mut egui::Ui,
    tab: &mut RepoTab,
    settings: &Settings,
    cmds: &mut Commands,
    f: &FileChange,
    source: DiffSource,
) {
    let paths = targets(tab, source, &f.path);
    let many = paths.len() > 1;
    let files: Vec<FileChange> = if many {
        let list = if source == DiffSource::Staged {
            &tab.status.staged
        } else {
            &tab.status.unstaged
        };
        list.iter()
            .filter(|c| paths.contains(&c.path))
            .cloned()
            .collect()
    } else {
        vec![f.clone()]
    };
    let tracked: Vec<String> = files
        .iter()
        .filter(|c| c.kind != ChangeKind::Untracked)
        .map(|c| c.path.clone())
        .collect();
    if many {
        ui.weak(t!("{} files selected", paths.len()));
    } else if crate::ui::ai_common::menu_item(ui, &t!("Explain this diff")) {
        cmds.push(Command::Ai(crate::ai::AiCmd::Explain(
            crate::ai::Subject::Diff(spider_core::ai::prompts::DiffOf::Local {
                path: f.path.clone(),
                staged: source == DiffSource::Staged,
            }),
        )));
    }
    ui.add_enabled_ui(!tab.busy(), |ui| {
        let label = if source == DiffSource::Staged {
            t!("Unstage")
        } else {
            t!("Stage")
        };
        let key = if source == DiffSource::Staged {
            "Enter / Del"
        } else {
            "Enter"
        };
        if ui
            .add(egui::Button::new(label).shortcut_text(key))
            .clicked()
        {
            toggle(tab, settings, cmds, source, paths.clone());
            ui.close();
        }
        if source == DiffSource::Unstaged
            && ui
                .add(egui::Button::new(t!("Discard changes…")).shortcut_text("Del"))
                .clicked()
        {
            if let Some(d) = discard_dialog(tab, &paths) {
                cmds.push(Command::Dialog(d));
            }
            ui.close();
        }
        if !many
            && f.kind != ChangeKind::Untracked
            && f.kind != ChangeKind::Added
            && ui.button(t!("Reset to revision…")).clicked()
        {
            tab.changes.ui.tool = Some(Tool::reset_to(&f.path));
            ui.close();
        }
        ignore_menu(ui, tab, cmds, &files, &tracked);
    });
    crate::ui::lfs::file_menu(ui, tab, cmds, &tracked);
    crate::ui::custom_commands::files_menu(ui, tab.path(), &paths, None, cmds);
    ui.separator();
    if ui.button(t!("Copy relative path")).clicked() {
        cmds.push(Command::Copy(paths.join("\n")));
        ui.close();
    }
    if ui.button(t!("Copy full path")).clicked() {
        let full: Vec<String> = paths.iter().map(|p| full_path(tab, p)).collect();
        cmds.push(Command::Copy(full.join("\n")));
        ui.close();
    }
    let patch_source = if source == DiffSource::Staged {
        DiffSource::Staged
    } else {
        DiffSource::Unstaged
    };
    if !many {
        ui.separator();
        file_actions::workdir_menu(ui, tab.path(), &f.path, cmds);
        let button = egui::Button::new(t!("External diff"))
            .shortcut_text(crate::keymap::text(crate::keymap::Action::ExternalDiff));
        if ui.add(button).clicked() {
            cmds.push(external_diff_of(tab, source, &f.path));
            ui.close();
        }
        ui.separator();
    }
    if ui.button(t!("Copy as patch")).clicked() {
        changes_tools::copy_patch(tab, cmds, patch_source, &paths);
        ui.close();
    }
    if ui.button(t!("Save as patch…")).clicked() {
        changes_tools::save_patch(tab, cmds, patch_source, &paths);
        ui.close();
    }
    if !many && f.kind != ChangeKind::Untracked && f.kind != ChangeKind::Added {
        ui.separator();
        if ui.button(t!("File history")).clicked() {
            cmds.push(Command::FileHistory(f.path.clone()));
            ui.close();
        }
        if ui.button("Blame").clicked() {
            cmds.push(Command::Blame(f.path.clone()));
            ui.close();
        }
        if ui.button(t!("File timeline")).clicked() {
            cmds.push(Command::FileTimeline(f.path.clone()));
            ui.close();
        }
    }
}

fn ignore_menu(
    ui: &mut egui::Ui,
    tab: &mut RepoTab,
    cmds: &mut Commands,
    files: &[FileChange],
    tracked: &[String],
) {
    let title = if tracked.is_empty() {
        t!("Ignore")
    } else {
        t!("Ignore and stop tracking")
    };
    ui.menu_button(title, |ui| {
        let paths: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
        let label = if paths.len() == 1 {
            t!("This file")
        } else {
            t!("These {} files", paths.len())
        };
        if ui.button(label).clicked() {
            let patterns: Vec<String> = paths
                .iter()
                .map(|p| spider_core::gitignore::file_pattern(p))
                .collect();
            changes_tools::ignore(tab, cmds, &patterns.join("\n"), tracked.to_vec());
            ui.close();
        }
        if let [one] = paths.as_slice() {
            if let Some(dir) = spider_core::gitignore::folder_pattern(one)
                && ui.button(t!("Folder {}", dir)).clicked()
            {
                let folder = dir.trim_matches('/').to_owned();
                changes_tools::ignore(tab, cmds, &dir, vec![folder]);
                ui.close();
            }
            if let Some(ext) = spider_core::gitignore::extension_pattern(one)
                && ui.button(t!("All {} files", ext)).clicked()
            {
                changes_tools::ignore(tab, cmds, &ext, tracked.to_vec());
                ui.close();
            }
        }
        if ui.button(t!("Custom pattern…")).clicked() {
            let first = paths.first().cloned().unwrap_or_default();
            tab.changes.ui.tool = Some(Tool::pattern(&first, tracked.to_vec()));
            ui.close();
        }
    });
}

// ----- Diff -----

fn diff(ui: &mut egui::Ui, tab: &mut RepoTab, cmds: &mut Commands) {
    let Some((source, path)) = tab.changes.selected.clone() else {
        crate::ui::details::no_changes(ui, tab.status.is_empty());
        return;
    };
    let Some(file) = tab.changes.diff.clone() else {
        ui.weak(t!("No changes to show."));
        return;
    };
    ui.horizontal(|ui| {
        ui.strong(&path);
        ui.weak(if source == DiffSource::Staged {
            t!("staged")
        } else {
            t!("unstaged")
        });
    });
    let mode = if source == DiffSource::Staged {
        DiffMode::Staged
    } else {
        DiffMode::Unstaged
    };
    // Lines of the last commit cannot be unstaged one by one while amending.
    let line_staging =
        supports_line_staging(&file) && !(tab.changes.amend && source == DiffSource::Staged);
    crate::ui::diff_view::offer_reveal(ui.ctx(), "changes-diff");
    let action = crate::ui::diff_extra::show_file(
        ui,
        "changes-diff",
        &tab.repo,
        source,
        &file,
        mode,
        line_staging,
        Some(&mut tab.changes.selection),
    );
    let Some(action) = action else { return };
    if let DiffAction::Reveal(line) = action {
        cmds.push(file_actions::reveal_line(tab.path(), &file, line));
        return;
    }
    if action == DiffAction::LoadFull {
        crate::ui::diff_prefs::load_large(tab, &file.path);
        return;
    }
    if tab.busy() {
        tab.error(t!("Wait for the current operation to finish."));
        return;
    }

    let change = FileChange {
        path: file.path.clone(),
        old_path: file.old_path.clone(),
        kind: file.kind,
    };
    let selection = tab.changes.selection.lines.clone();
    let (act, patch) = match action {
        DiffAction::Hunk(a, h) => (
            a,
            line_staging
                .then(|| partial_patch(&file, |hh, _| hh == h, a != Action::Stage))
                .flatten(),
        ),
        DiffAction::LoadFull | DiffAction::Reveal(_) | DiffAction::Comment { .. } => return,
        DiffAction::Lines(a) => (
            a,
            partial_patch(
                &file,
                |h, l| selection.contains(&(h, l)),
                a != Action::Stage,
            ),
        ),
    };
    let whole_file = !line_staging;
    let op = match (act, patch) {
        (Action::Stage, Some(patch)) => Op::ApplyPatch {
            patch,
            target: PatchTarget::Index,
            reverse: false,
            label: "Stage selection",
        },
        (Action::Unstage, Some(patch)) => Op::ApplyPatch {
            patch,
            target: PatchTarget::Index,
            reverse: true,
            label: "Unstage selection",
        },
        (Action::Discard, Some(patch)) => {
            let op = Op::ApplyPatch {
                patch,
                target: PatchTarget::WorkingCopy,
                reverse: true,
                label: "Discard selection",
            };
            cmds.push(Command::Dialog(Dialog::confirm(
                &t!("Discard changes"),
                &t!("Discard the selected changes? This cannot be undone."),
                op,
                true,
            )));
            return;
        }
        (Action::Stage, None) if whole_file => Op::Stage(vec![change.path]),
        (Action::Unstage, None) if whole_file => unstage_op(tab, vec![change.path]),
        (Action::Discard, None) if whole_file => {
            cmds.push(Command::Dialog(Dialog::confirm(
                &t!("Discard changes"),
                &t!(
                    "Discard the changes in {}? This cannot be undone.",
                    change.path
                ),
                Op::Discard(vec![change]),
                true,
            )));
            return;
        }
        _ => return,
    };
    tab.changes.selection.clear();
    cmds.run(op);
}

/// Handles a `local:` step of `SPIDER_START`.
pub fn dev_step(tab: &mut RepoTab, settings: &mut Settings, arg: &str) {
    tab.view = crate::tab::View::Changes;
    match arg {
        "tree" => settings.commit.list_mode = ListMode::Tree,
        "flat" => settings.commit.list_mode = ListMode::Flat,
        "combined" => settings.commit.list_mode = ListMode::Combined,
        "amend" => {
            tab.changes.amend = true;
            tab.refresh_status();
        }
        "templates" => tab.changes.ui.tool = Some(Tool::templates()),
        _ => {
            if let Some(msg) = arg.strip_prefix("msg=") {
                tab.changes.message = msg.replace("\\n", "\n");
            } else {
                eprintln!("SPIDER_START: unknown local step {arg}");
            }
        }
    }
}
