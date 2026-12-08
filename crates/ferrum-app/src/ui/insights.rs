//! The Insights view (sidebar > Insights): hotspots and churn, who knows
//! which file (bus factor), contributors over time, the team activity
//! heatmap and CODEOWNERS, with filters by period and path. Its other pages are the cleanup assistant
//! (`cleanup.rs`) and sparse checkout (`sparse.rs`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};

use eframe::egui::{self, Color32, Rect, RichText, Sense, pos2, vec2};
use ferrum_core::ai::search::{Day, Filters};
use ferrum_core::codeowners::CodeOwners;
use ferrum_core::insights::{self, Insights, TIMELINE_AUTHORS};

use crate::command::{Command, Commands};
use crate::icons;
use crate::tab::{RepoTab, View};
use crate::theme;
use crate::ui::dashboard::chip;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Insights,
    Cleanup,
    Sparse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Period {
    Month,
    Quarter,
    #[default]
    Year,
    All,
}

impl Period {
    const ALL: [Period; 4] = [Period::Month, Period::Quarter, Period::Year, Period::All];

    fn label(self) -> String {
        match self {
            Period::All => t!("All time"),
            Period::Year => t!("Last 12 months"),
            Period::Quarter => t!("Last 3 months"),
            Period::Month => t!("Last 30 days"),
        }
    }

    fn days(self) -> Option<i64> {
        match self {
            Period::All => None,
            Period::Year => Some(365),
            Period::Quarter => Some(91),
            Period::Month => Some(30),
        }
    }
}

type Loaded = Result<Insights, String>;

#[derive(Default)]
pub struct InsightsState {
    pub page: Page,
    period: Period,
    /// Path filter being typed, and the one applied.
    path: String,
    applied_path: String,
    result: Option<Loaded>,
    loading: Option<(Receiver<Loaded>, Arc<AtomicBool>)>,
    /// Period, path and HEAD of the shown result.
    loaded_for: Option<(Period, String, Option<ferrum_core::Oid>)>,
    owners: Option<Option<CodeOwners>>,
    owner_query: String,
    heat: HeatmapUi,
    pub cleanup: crate::ui::cleanup::CleanupState,
    pub sparse: crate::ui::sparse::SparseUi,
}

/// Rows shown in the team heatmap at first, and added by "Show more".
const HEAT_ROWS: usize = 10;
const HEAT_MORE: usize = 20;

/// Options of the team heatmap.
pub struct HeatmapUi {
    /// Lines changed instead of commits.
    pub lines: bool,
    /// Contributors shown.
    pub rows: usize,
}

impl Default for HeatmapUi {
    fn default() -> Self {
        Self {
            lines: false,
            rows: HEAT_ROWS,
        }
    }
}

impl InsightsState {
    #[cfg(test)]
    pub fn result(&self) -> Option<&Insights> {
        self.result.as_ref()?.as_ref().ok()
    }
}

/// Shows the view at a page (`cleanup`, `sparse`, else the insights).
pub fn open(tab: &mut RepoTab, page: &str) {
    tab.insights.page = match page {
        "cleanup" => Page::Cleanup,
        "rewrite" => {
            tab.insights.cleanup.demo_rewrite = true;
            Page::Cleanup
        }
        "sparse" => Page::Sparse,
        _ => Page::Insights,
    };
    tab.view = View::Insights;
}

fn load(tab: &mut RepoTab, ctx: &egui::Context) {
    let st = &mut tab.insights;
    if let Some((rx, _)) = &st.loading
        && let Ok(r) = rx.try_recv()
    {
        st.result = Some(r);
        st.loading = None;
    }
    let want = (st.period, st.applied_path.clone(), tab.head_oid);
    if st.loaded_for.as_ref() == Some(&want) {
        return;
    }
    // Stop a load for other options.
    if let Some((_, cancel)) = st.loading.take() {
        cancel.store(true, Ordering::Relaxed);
    }
    st.loaded_for = Some(want);
    let now = crate::util::now_secs();
    let opts = insights::Options {
        since: st.period.days().map(|d| now - d * 86_400),
        path: st.applied_path.clone(),
        now,
        ..Default::default()
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let (path, ctx, stop) = (tab.repo.path().to_path_buf(), ctx.clone(), cancel.clone());
    std::thread::spawn(move || {
        let r = insights::compute(&path, &opts, &stop).map_err(|e| e.to_string());
        if !stop.load(Ordering::Relaxed) {
            let _ = tx.send(r);
            ctx.request_repaint();
        }
    });
    st.loading = Some((rx, cancel));
    st.owners = Some(CodeOwners::load(tab.repo.path()));
}

pub fn show(ui: &mut egui::Ui, tab: &mut RepoTab, cmds: &mut Commands) {
    header(ui, tab);
    ui.add_space(theme::SPACE_M);
    match tab.insights.page {
        Page::Insights => {
            load(tab, ui.ctx());
            insights_page(ui, tab, cmds);
        }
        Page::Cleanup => crate::ui::cleanup::show(ui, tab, cmds),
        Page::Sparse => crate::ui::sparse::show(ui, tab, cmds),
    }
}

/// Title and the page switcher.
fn header(ui: &mut egui::Ui, tab: &mut RepoTab) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(icons::INSIGHTS)
                .size(20.0)
                .color(theme::accent(ui)),
        );
        ui.label(
            RichText::new(t!("Repository health"))
                .font(theme::strong_font(18.0))
                .color(ui.visuals().strong_text_color()),
        );
        ui.add_space(theme::SPACE_L);
        let st = &mut tab.insights;
        for (page, icon, label) in [
            (Page::Insights, icons::INSIGHTS, t!("Insights")),
            (Page::Cleanup, icons::CLEANUP, t!("Cleanup")),
            (Page::Sparse, icons::TREE_VIEW, t!("Sparse checkout")),
        ] {
            if chip(ui, st.page == page, &icons::text(icon, label), None).clicked() {
                st.page = page;
            }
        }
    });
}

fn insights_page(ui: &mut egui::Ui, tab: &mut RepoTab, cmds: &mut Commands) {
    filters(ui, tab);
    ui.add_space(theme::SPACE_M);
    let mut owner_query = std::mem::take(&mut tab.insights.owner_query);
    let mut heat = std::mem::take(&mut tab.insights.heat);
    body(ui, &tab.insights, &mut owner_query, &mut heat, cmds);
    tab.insights.owner_query = owner_query;
    tab.insights.heat = heat;
}

fn body(
    ui: &mut egui::Ui,
    st: &InsightsState,
    owner_query: &mut String,
    heat: &mut HeatmapUi,
    cmds: &mut Commands,
) {
    let ins = match &st.result {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(t!("Reading the history…"));
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
            return;
        }
        Some(Ok(i)) => i,
    };
    if ins.commits == 0 {
        crate::ui::empty_state::show(
            ui,
            icons::INSIGHTS,
            &t!("No commits in this period"),
            &t!("Pick a longer period or another path."),
            |_| {},
        );
        return;
    }
    let owners = st.owners.clone().flatten();
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            // Room for the scroll bar.
            ui.set_max_width(ui.available_width() - 12.0);
            tiles(ui, ins, st.loading.is_some());
            ui.add_space(theme::SPACE_L);
            section(ui, &t!("Churn"), &t!("lines added and deleted"), |ui| {
                churn_chart(ui, ins)
            });
            ui.add_space(theme::SPACE_L);
            let wide = ui.available_width() > 900.0;
            let body = |ui: &mut egui::Ui, cmds: &mut Commands, q: &mut String, col: u8| {
                if col != 1 {
                    section(
                        ui,
                        &t!("Hotspots"),
                        &t!("changed often and recently"),
                        |ui| hotspots(ui, ins, owners.as_ref(), cmds),
                    );
                    ui.add_space(theme::SPACE_L);
                }
                if col != 0 {
                    section(
                        ui,
                        &t!("Knowledge risk"),
                        &t!("files mostly changed by one person"),
                        |ui| knowledge(ui, ins, cmds),
                    );
                    ui.add_space(theme::SPACE_L);
                    section(ui, &t!("Code owners"), "", |ui| {
                        code_owners(ui, owners.as_ref(), q)
                    });
                }
            };
            if wide {
                ui.columns(2, |cols| {
                    body(&mut cols[0], cmds, owner_query, 0);
                    body(&mut cols[1], cmds, owner_query, 1);
                });
            } else {
                body(ui, cmds, owner_query, 2);
            }
            ui.add_space(theme::SPACE_L);
            section(ui, &t!("Contributors over time"), "", |ui| {
                timeline(ui, ins);
                ui.add_space(theme::SPACE_M);
                contributors(ui, ins);
            });
            ui.add_space(theme::SPACE_L);
            section(
                ui,
                &t!("Team activity"),
                &t!("per person and week; click a cell for its commits"),
                |ui| team_heatmap(ui, ins, &st.applied_path, heat, cmds),
            );
            ui.add_space(theme::SPACE_XL);
        });
}

fn filters(ui: &mut egui::Ui, tab: &mut RepoTab) {
    let st = &mut tab.insights;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_S + 2.0;
        ui.weak(t!("Period"));
        for p in Period::ALL {
            if chip(ui, st.period == p, &p.label(), None).clicked() {
                st.period = p;
            }
        }
        ui.add_space(theme::SPACE_L);
        ui.label(RichText::new(icons::FOLDER).color(ui.visuals().weak_text_color()));
        let r = ui.add(
            egui::TextEdit::singleline(&mut st.path)
                .hint_text(t!("Path, e.g. src/"))
                .desired_width(200.0),
        );
        if r.lost_focus() || (r.changed() && st.path.trim().is_empty()) {
            st.applied_path = st.path.trim().to_owned();
        }
        if !st.applied_path.is_empty()
            && ui
                .add(icons::icon_button(icons::CLOSE).frame_when_inactive(false))
                .on_hover_text(t!("Clear"))
                .clicked()
        {
            st.path.clear();
            st.applied_path.clear();
        }
        if st.loading.is_some() {
            ui.spinner();
        }
    });
}

/// A titled card.
fn section(ui: &mut egui::Ui, title: &str, hint: &str, body: impl FnOnce(&mut egui::Ui)) {
    theme::card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(theme::strong(title).size(14.0));
            if !hint.is_empty() {
                ui.weak(hint);
            }
        });
        ui.add_space(theme::SPACE_M);
        body(ui);
    });
}

/// The numbers on top: commits, contributors, files, bus factor.
fn tiles(ui: &mut egui::Ui, ins: &Insights, loading: bool) {
    let n = 4.0;
    let gap = 10.0;
    let width = ((ui.available_width() - gap * (n - 1.0)) / n).max(120.0);
    let commits = if ins.truncated {
        format!("{}+", ins.commits)
    } else {
        ins.commits.to_string()
    };
    let bus_hint = t!(
        "The fewest people who together wrote most of more than half of the files. 1 means one person leaving would leave much of the code without anyone who knows it."
    );
    let list = [
        (icons::GIT_COMMIT, commits, t!("Commits"), String::new()),
        (
            icons::USERS_THREE,
            ins.contributors.len().to_string(),
            t!("Contributors"),
            String::new(),
        ),
        (
            icons::FILE,
            ins.files.len().to_string(),
            t!("Files changed"),
            String::new(),
        ),
        (
            icons::WARNING,
            ins.bus_factor.to_string(),
            t!("Bus factor"),
            bus_hint,
        ),
    ];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (i, (icon, value, label, hint)) in list.into_iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(width, 64.0), Sense::hover());
            let v = ui.visuals();
            let p = ui.painter();
            p.rect(
                rect,
                theme::RADIUS_LARGE,
                v.faint_bg_color,
                v.widgets.noninteractive.bg_stroke,
                egui::StrokeKind::Inside,
            );
            let risky = i == 3 && ins.bus_factor <= 1;
            let color = if risky {
                v.warn_fg_color
            } else {
                v.weak_text_color()
            };
            p.text(
                rect.left_top() + vec2(14.0, 18.0),
                egui::Align2::LEFT_CENTER,
                icons::text(icon, &label),
                egui::FontId::proportional(12.0),
                color,
            );
            p.text(
                rect.left_top() + vec2(14.0, 42.0),
                egui::Align2::LEFT_CENTER,
                &value,
                theme::strong_font(20.0),
                if risky {
                    v.warn_fg_color
                } else {
                    v.strong_text_color()
                },
            );
            if loading {
                p.text(
                    rect.right_top() + vec2(-14.0, 18.0),
                    egui::Align2::RIGHT_CENTER,
                    icons::ARROWS_CLOCKWISE,
                    egui::FontId::proportional(12.0),
                    v.weak_text_color(),
                );
            }
            if !hint.is_empty() {
                resp.on_hover_text(hint);
            }
        }
    });
    if ins.truncated {
        ui.weak(t!(
            "Only the newest {} commits were read; choose a shorter period for the rest.",
            ins.commits
        ));
    }
}

fn day(secs: i64) -> String {
    crate::util::format_day(secs, ferrum_core::local_offset_minutes())
}

/// Added lines up, deleted lines down, one bar pair per bucket.
fn churn_chart(ui: &mut egui::Ui, ins: &Insights) {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 120.0), Sense::hover());
    let painter = ui.painter_at(rect.expand(1.0));
    let (add_c, del_c) = (crate::util::added_color(ui), crate::util::removed_color(ui));
    let faint = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let n = ins.buckets.len().max(1);
    let max_add = ins
        .buckets
        .iter()
        .map(|b| b.added)
        .max()
        .unwrap_or(0)
        .max(1) as f32;
    let max_del = ins
        .buckets
        .iter()
        .map(|b| b.deleted)
        .max()
        .unwrap_or(0)
        .max(1) as f32;
    // The axis sits where both halves get room in proportion to their peaks.
    let mid = rect.top() + rect.height() * (max_add / (max_add + max_del)).clamp(0.3, 0.7);
    painter.hline(rect.x_range(), mid, (1.0, faint));
    let step = rect.width() / n as f32;
    let gap = (step * 0.25).clamp(1.0, 4.0);
    let hovered = resp
        .hover_pos()
        .map(|p| (((p.x - rect.left()) / step) as usize).min(n - 1));
    let up = mid - rect.top() - 2.0;
    let down = rect.bottom() - mid - 2.0;
    let bw = (step - gap).min(MAX_BAR);
    for (i, b) in ins.buckets.iter().enumerate() {
        let x0 = rect.left() + i as f32 * step + (step - gap - bw) / 2.0;
        let hot = hovered == Some(i);
        let alpha = if hot || hovered.is_none() { 1.0 } else { 0.55 };
        if b.added > 0 {
            let h = (b.added as f32 / max_add * up).max(2.0);
            let r = Rect::from_min_max(pos2(x0, mid - h - 1.0), pos2(x0 + bw, mid - 1.0));
            painter.rect_filled(
                r,
                egui::CornerRadius {
                    nw: 2,
                    ne: 2,
                    ..Default::default()
                },
                add_c.gamma_multiply(alpha),
            );
        }
        if b.deleted > 0 {
            let h = (b.deleted as f32 / max_del * down).max(2.0);
            let r = Rect::from_min_max(pos2(x0, mid + 1.0), pos2(x0 + bw, mid + h + 1.0));
            painter.rect_filled(
                r,
                egui::CornerRadius {
                    sw: 2,
                    se: 2,
                    ..Default::default()
                },
                del_c.gamma_multiply(alpha),
            );
        }
    }
    if let Some(i) = hovered
        && let Some(b) = ins.buckets.get(i)
    {
        resp.on_hover_ui(|ui| {
            ui.label(theme::strong(day(b.start)));
            ui.label(t!("{} commits", b.commits));
            ui.colored_label(add_c, format!("+{}", b.added));
            ui.colored_label(del_c, format!("−{}", b.deleted));
        });
    }
    axis_dates(ui, ins);
    ui.horizontal(|ui| {
        legend(ui, add_c, &t!("Added"));
        legend(ui, del_c, &t!("Deleted"));
        let total_add: u64 = ins.buckets.iter().map(|b| b.added).sum();
        let total_del: u64 = ins.buckets.iter().map(|b| b.deleted).sum();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let per = match ins.bucket_days {
                1 => t!("one bar per day"),
                7 => t!("one bar per week"),
                30 => t!("one bar per month"),
                n => t!("one bar per {} days", n),
            };
            ui.weak(format!(
                "{} · {per}",
                t!("+{} −{} lines", total_add, total_del)
            ));
        });
    });
}

fn axis_dates(ui: &mut egui::Ui, ins: &Insights) {
    let (Some(first), Some(_)) = (ins.buckets.first(), ins.buckets.last()) else {
        return;
    };
    ui.horizontal(|ui| {
        let small = |s: String| RichText::new(s).small().weak();
        ui.label(small(day(first.start)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(small(day(crate::util::now_secs())));
        });
    });
}

fn legend(ui: &mut egui::Ui, color: Color32, label: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter().rect_filled(r, 2.0, color);
    ui.weak(label);
    ui.add_space(theme::SPACE_S);
}

/// A thin horizontal meter.
fn meter(ui: &mut egui::Ui, frac: f32, color: Color32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 3.0, ui.visuals().widgets.inactive.weak_bg_fill);
    let mut fill = rect;
    fill.set_width((rect.width() * frac.clamp(0.0, 1.0)).max(3.0));
    p.rect_filled(fill, 3.0, color);
}

/// A file path that opens its history.
fn file_link(ui: &mut egui::Ui, path: &str, width: f32, cmds: &mut Commands) {
    let (dir, name) = match path.rsplit_once('/') {
        Some((d, n)) => (format!("{d}/"), n),
        None => (String::new(), path),
    };
    let mut job = egui::text::LayoutJob::default();
    let v = ui.visuals();
    job.append(
        &dir,
        0.0,
        egui::TextFormat::simple(egui::FontId::proportional(12.5), v.weak_text_color()),
    );
    job.append(
        name,
        0.0,
        egui::TextFormat::simple(egui::FontId::proportional(12.5), v.text_color()),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let r = ui
        .add(egui::Label::new(job).sense(Sense::click()).truncate())
        .on_hover_text(t!("{}\nClick for the file history", path));
    if r.clicked() {
        cmds.push(Command::FileHistory(path.to_owned()));
    }
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

const ROWS: usize = 12;
/// Widest bar of the charts.
const MAX_BAR: f32 = 28.0;

fn hotspots(ui: &mut egui::Ui, ins: &Insights, owners: Option<&CodeOwners>, cmds: &mut Commands) {
    let max = ins.files.first().map_or(1.0, |f| f.score.max(0.001)) as f32;
    let accent = theme::accent(ui);
    let path_w = (ui.available_width() - 250.0).max(120.0);
    egui::Grid::new("hotspots")
        .num_columns(4)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            for h in [t!("File"), t!("Heat"), t!("Commits"), t!("Lines")] {
                ui.label(RichText::new(h).small().weak());
            }
            ui.end_row();
            for f in ins.files.iter().take(ROWS) {
                ui.horizontal(|ui| {
                    ui.set_width(path_w);
                    file_link(ui, &f.path, path_w - 8.0, cmds);
                });
                ui.vertical(|ui| {
                    ui.add_space(5.0);
                    meter(ui, f.score as f32 / max, accent, 70.0);
                });
                ui.label(f.commits.to_string());
                let lines = ui.label(RichText::new(format!("+{} −{}", f.added, f.deleted)).weak());
                let mut tip = t!("Last changed {}", day(f.last_change));
                if let Some(co) = owners {
                    let o = co.owners(&f.path);
                    if !o.is_empty() {
                        tip.push('\n');
                        tip.push_str(&t!("Owners: {}", o.join(", ")));
                    }
                }
                lines.on_hover_text(tip);
                ui.end_row();
            }
        });
}

fn knowledge(ui: &mut egui::Ui, ins: &Insights, cmds: &mut Commands) {
    let islands = ins.knowledge_islands(0.8, 3);
    if islands.is_empty() {
        ui.weak(t!(
            "No file with 3 or more commits was mostly changed by one person."
        ));
        return;
    }
    let warn = ui.visuals().warn_fg_color;
    let path_w = (ui.available_width() - 290.0).max(120.0);
    egui::Grid::new("knowledge")
        .num_columns(3)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            for h in [t!("File"), t!("Main author"), t!("Share")] {
                ui.label(RichText::new(h).small().weak());
            }
            ui.end_row();
            for f in islands.iter().take(ROWS) {
                let Some((who, share)) = f.main_author() else {
                    continue;
                };
                ui.horizontal(|ui| {
                    ui.set_width(path_w);
                    file_link(ui, &f.path, path_w - 8.0, cmds);
                });
                let name = ins
                    .contributors
                    .get(who)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.set_width(130.0);
                    ui.add(egui::Label::new(icons::text(icons::USER, name)).truncate());
                });
                ui.horizontal(|ui| {
                    meter(ui, share, warn, 50.0);
                    ui.weak(format!("{:.0}%", share * 100.0));
                });
                ui.end_row();
            }
        });
    if islands.len() > ROWS {
        ui.weak(t!("{} more files", islands.len() - ROWS));
    }
}

fn code_owners(ui: &mut egui::Ui, owners: Option<&CodeOwners>, query: &mut String) {
    let Some(co) = owners else {
        ui.weak(t!(
            "No CODEOWNERS file. Add one to .github/, docs/ or the root to name who reviews which paths."
        ));
        return;
    };
    ui.horizontal(|ui| {
        ui.label(icons::text(icons::FILE_TEXT, &co.file));
        ui.weak(t!("{} rules", co.rules.len()));
    });
    ui.add(
        egui::TextEdit::singleline(query)
            .hint_text(t!("Who owns a path? e.g. src/main.rs"))
            .desired_width(f32::INFINITY),
    );
    let q = query.trim();
    if q.is_empty() {
        return;
    }
    match co.rule_for(q) {
        Some(r) if !r.owners.is_empty() => {
            ui.horizontal_wrapped(|ui| {
                for o in &r.owners {
                    crate::ui::branch_dnd::pill(ui, icons::USER, o, true);
                }
            });
            ui.weak(t!("Line {}: {}", r.line, r.pattern));
        }
        Some(r) => {
            ui.weak(t!("No owners (line {}: {}).", r.line, r.pattern));
        }
        None => {
            ui.weak(t!("No rule matches this path."));
        }
    }
}

fn author_color(i: usize, ui: &egui::Ui) -> Color32 {
    if i >= TIMELINE_AUTHORS {
        ui.visuals().weak_text_color().gamma_multiply(0.6)
    } else {
        crate::ui::history::lane_color(i)
    }
}

/// Commits per bucket, stacked by contributor (the top ones, then others).
fn timeline(ui: &mut egui::Ui, ins: &Insights) {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 110.0), Sense::hover());
    let painter = ui.painter_at(rect.expand(1.0));
    let faint = ui.visuals().widgets.noninteractive.bg_stroke.color;
    painter.hline(rect.x_range(), rect.bottom(), (1.0, faint));
    let n = ins.buckets.len().max(1);
    let max = ins
        .buckets
        .iter()
        .map(|b| b.commits)
        .max()
        .unwrap_or(0)
        .max(1) as f32;
    let step = rect.width() / n as f32;
    let gap = (step * 0.25).clamp(1.0, 4.0);
    let hovered = resp
        .hover_pos()
        .map(|p| (((p.x - rect.left()) / step) as usize).min(n - 1));
    let surface = ui.visuals().panel_fill;
    let bw = (step - gap).min(MAX_BAR);
    for (i, b) in ins.buckets.iter().enumerate() {
        let x0 = rect.left() + i as f32 * step + (step - gap - bw) / 2.0;
        let mut y = rect.bottom();
        let alpha = if hovered.is_none() || hovered == Some(i) {
            1.0
        } else {
            0.55
        };
        for (who, &c) in b.by_author.iter().enumerate() {
            if c == 0 {
                continue;
            }
            let h = c as f32 / max * (rect.height() - 4.0);
            let r = Rect::from_min_max(pos2(x0, y - h), pos2(x0 + bw, y));
            painter.rect_filled(r, 1.0, author_color(who, ui).gamma_multiply(alpha));
            // A thin gap between stacked parts.
            painter.hline(r.x_range(), r.top(), (1.0, surface));
            y -= h;
        }
    }
    if let Some(i) = hovered
        && let Some(b) = ins.buckets.get(i)
    {
        resp.on_hover_ui(|ui| {
            ui.label(theme::strong(day(b.start)));
            ui.label(t!("{} commits", b.commits));
            for (who, &c) in b.by_author.iter().enumerate() {
                if c == 0 {
                    continue;
                }
                let name = if who >= TIMELINE_AUTHORS {
                    t!("Others")
                } else {
                    ins.contributors[who].name.clone()
                };
                ui.horizontal(|ui| {
                    legend(ui, author_color(who, ui), &format!("{name}: {c}"));
                });
            }
        });
    }
    axis_dates(ui, ins);
    ui.horizontal_wrapped(|ui| {
        for (i, c) in ins.contributors.iter().take(TIMELINE_AUTHORS).enumerate() {
            legend(ui, author_color(i, ui), &c.name);
        }
        if ins.contributors.len() > TIMELINE_AUTHORS {
            legend(ui, author_color(TIMELINE_AUTHORS, ui), &t!("Others"));
        }
    });
}

fn contributors(ui: &mut egui::Ui, ins: &Insights) {
    let max = ins.contributors.first().map_or(1, |c| c.commits.max(1)) as f32;
    let accent = theme::accent(ui);
    egui::Grid::new("contributors")
        .num_columns(5)
        .spacing([16.0, 6.0])
        .striped(false)
        .show(ui, |ui| {
            for h in [
                t!("Contributor"),
                t!("Commits"),
                t!("Lines"),
                t!("Main author of"),
                t!("Active"),
            ] {
                ui.label(RichText::new(h).small().weak());
            }
            ui.end_row();
            for (i, c) in ins.contributors.iter().take(15).enumerate() {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter()
                        .circle_filled(r.center(), 4.0, author_color(i, ui));
                    ui.label(&c.name).on_hover_text(&c.email);
                });
                ui.horizontal(|ui| {
                    meter(ui, c.commits as f32 / max, accent, 60.0);
                    ui.label(c.commits.to_string());
                });
                ui.weak(format!("+{} −{}", c.added, c.deleted));
                ui.label(t!("{} files", c.owned_files));
                ui.weak(format!("{} – {}", day(c.first), day(c.last)));
                ui.end_row();
            }
        });
    if ins.contributors.len() > 15 {
        ui.weak(t!("and {} more", ins.contributors.len() - 15));
    }
}

// ----- Team activity heatmap -----

const HEAT_ROW_H: f32 = 22.0;
const HEAT_HEADER_H: f32 = 18.0;
const HEAT_NAME_W: f32 = 170.0;
const HEAT_TOTAL_W: f32 = 84.0;
/// Steps of the sequential scale, from the faintest to the accent.
const HEAT_LEVELS: [f32; 4] = [0.3, 0.52, 0.76, 1.0];

/// `a` mixed into `b` by `t` (0: `a`, 1: `b`).
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Level (1..=4, 0 for nothing) of a value: square root, so a few busy
/// weeks do not wash out the rest.
fn heat_level(value: u64, max: u64) -> usize {
    if value == 0 {
        return 0;
    }
    let t = (value as f32 / max.max(1) as f32).sqrt();
    ((t * HEAT_LEVELS.len() as f32).ceil() as usize).clamp(1, HEAT_LEVELS.len())
}

/// The color of a level: from the card background towards the accent, so
/// it follows the theme (dark, light, high contrast) and its accent.
fn heat_color(ui: &egui::Ui, level: usize) -> Color32 {
    let v = ui.visuals();
    if level == 0 {
        return v.widgets.inactive.weak_bg_fill;
    }
    mix(v.faint_bg_color, theme::accent(ui), HEAT_LEVELS[level - 1])
}

/// The value of a cell as text: "3 commits" or "+10 −2".
fn cell_text(c: &insights::Cell, lines: bool) -> String {
    if lines {
        format!("+{} −{}", c.added, c.deleted)
    } else {
        t!("{} commits", c.commits)
    }
}

/// History filters for a person's commits between two days (since
/// 1970-01-01), with the text shown in the search field.
pub(crate) fn person_filters(
    c: &insights::Contributor,
    span: (i64, i64),
    path: &str,
) -> (Filters, String) {
    let (since, until) = (Day::from_days(span.0), Day::from_days(span.1));
    let filters = Filters {
        // git log applies the .mailmap to --author, like Insights.
        author: if c.email.is_empty() {
            c.name.clone()
        } else {
            c.email.clone()
        },
        since: since.format(),
        until: until.format(),
        path: path.to_owned(),
        ..Default::default()
    };
    let label = format!("{} · {} – {}", c.name, since.format(), until.format());
    (filters, label)
}

/// Shows a person's commits in the History view, as Ask filters.
fn filter_history(
    ctx: &egui::Context,
    cmds: &mut Commands,
    c: &insights::Contributor,
    span: (i64, i64),
    path: &str,
) {
    let (filters, label) = person_filters(c, span, path);
    let ctx = ctx.clone();
    cmds.push(crate::ui::history_options::cmd(move |t, _| {
        crate::ui::ai_search::search_with(t, filters, label, &ctx)
    }));
}

/// A single-line text truncated to `width`.
fn truncated(
    ui: &egui::Ui,
    text: &str,
    size: f32,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        egui::FontId::proportional(size),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.fonts_mut(|f| f.layout_job(job))
}

/// Commits (or lines) per contributor and week: names on the left, one
/// column per week (scrolling when there are many), totals on the right
/// and per week in the last row.
fn team_heatmap(
    ui: &mut egui::Ui,
    ins: &Insights,
    path: &str,
    heat: &mut HeatmapUi,
    cmds: &mut Commands,
) {
    let hm = &ins.heatmap;
    if hm.weeks.is_empty() || hm.rows.is_empty() {
        ui.weak(t!("No activity in this period."));
        return;
    }
    ui.horizontal(|ui| {
        if chip(ui, !heat.lines, &t!("Commits"), None).clicked() {
            heat.lines = false;
        }
        if chip(ui, heat.lines, &t!("Lines changed"), None).clicked() {
            heat.lines = true;
        }
    });
    ui.add_space(theme::SPACE_S);
    let lines = heat.lines;
    let max = hm.max(lines);
    let shown = heat.rows.clamp(1, hm.rows.len());
    let weeks = hm.weeks.len();
    let room = (ui.available_width() - HEAT_NAME_W - HEAT_TOTAL_W - 12.0).max(120.0);
    let step = (room / weeks as f32).clamp(9.0, 20.0);
    let gap = if step >= 12.0 { 2.0 } else { 1.0 };
    let height = HEAT_HEADER_H + HEAT_ROW_H * (shown + 1) as f32;
    let week_totals = hm.week_totals();
    let max_week = week_totals
        .iter()
        .map(|c| c.value(lines))
        .max()
        .unwrap_or(0)
        .max(1);
    let v = ui.visuals().clone();
    let weak = v.weak_text_color();
    let small = egui::FontId::proportional(11.0);
    let mut clicked: Option<(usize, (i64, i64))> = None;
    let whole = (hm.weeks[0], hm.weeks[weeks - 1] + 6);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // Names.
        let (rect, resp) = ui.allocate_exact_size(vec2(HEAT_NAME_W, height), Sense::click());
        let p = ui.painter_at(rect);
        for (i, c) in ins.contributors.iter().take(shown).enumerate() {
            let y = rect.top() + HEAT_HEADER_H + HEAT_ROW_H * (i as f32 + 0.5);
            crate::ui::preferences::paint_avatar(
                &p,
                pos2(rect.left() + 9.0, y),
                16.0,
                &c.name,
                &c.email,
            );
            let g = truncated(ui, &c.name, 12.5, v.text_color(), HEAT_NAME_W - 26.0);
            p.galley(
                pos2(rect.left() + 22.0, y - g.size().y / 2.0),
                g,
                v.text_color(),
            );
        }
        p.text(
            pos2(rect.left() + 22.0, rect.bottom() - HEAT_ROW_H / 2.0),
            egui::Align2::LEFT_CENTER,
            t!("Everyone"),
            small.clone(),
            weak,
        );
        let row = resp.hover_pos().and_then(|pt| {
            let r = ((pt.y - rect.top() - HEAT_HEADER_H) / HEAT_ROW_H).floor();
            (r >= 0.0 && (r as usize) < shown).then_some(r as usize)
        });
        if let Some(i) = row {
            let c = &ins.contributors[i];
            let resp = resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!(
                    "{}\n{}\n{}",
                    c.name,
                    c.email,
                    t!("Click for their commits in this period")
                ));
            if resp.clicked() {
                clicked = Some((i, whole));
            }
        }

        // Cells, scrolling sideways when the weeks do not fit (newest in view).
        egui::ScrollArea::horizontal()
            .id_salt("team-heatmap")
            .max_width(room)
            .stick_to_right(true)
            .show(ui, |ui| {
                let (rect, resp) =
                    ui.allocate_exact_size(vec2(step * weeks as f32, height), Sense::click());
                let p = ui.painter_at(rect.expand(2.0));
                // Month names where a month starts, when there is room.
                let mut free_x = f32::NEG_INFINITY;
                let mut prev = None;
                for (k, &w) in hm.weeks.iter().enumerate() {
                    let day = Day::from_days(w + 6);
                    if prev == Some(day.month) {
                        continue;
                    }
                    prev = Some(day.month);
                    let x = rect.left() + k as f32 * step;
                    if x < free_x {
                        continue;
                    }
                    let mut label = month_name(day.month);
                    if day.month == 1 || k == 0 {
                        label = format!("{label} {}", day.year);
                    }
                    let r = p.text(
                        pos2(x, rect.top() + HEAT_HEADER_H / 2.0),
                        egui::Align2::LEFT_CENTER,
                        label,
                        small.clone(),
                        weak,
                    );
                    free_x = r.right() + 6.0;
                }
                let cell = |row: usize, k: usize| {
                    Rect::from_min_size(
                        pos2(
                            rect.left() + k as f32 * step,
                            rect.top() + HEAT_HEADER_H + row as f32 * HEAT_ROW_H + 2.0,
                        ),
                        vec2(step - gap, HEAT_ROW_H - 4.0),
                    )
                };
                for (i, row) in hm.rows.iter().take(shown).enumerate() {
                    for (k, c) in row.iter().enumerate() {
                        let level = heat_level(c.value(lines), max);
                        p.rect_filled(cell(i, k), 2.0, heat_color(ui, level));
                    }
                }
                // Week totals: bars in the last row.
                let base = rect.bottom() - 2.0;
                for (k, c) in week_totals.iter().enumerate() {
                    let val = c.value(lines);
                    if val == 0 {
                        continue;
                    }
                    let h = (val as f32 / max_week as f32 * (HEAT_ROW_H - 6.0)).max(2.0);
                    let r = Rect::from_min_max(
                        pos2(rect.left() + k as f32 * step, base - h),
                        pos2(rect.left() + (k + 1) as f32 * step - gap, base),
                    );
                    p.rect_filled(r, 1.0, weak.gamma_multiply(0.7));
                }
                let hovered = resp.hover_pos().and_then(|pt| {
                    let k = ((pt.x - rect.left()) / step).floor();
                    let r = ((pt.y - rect.top() - HEAT_HEADER_H) / HEAT_ROW_H).floor();
                    (k >= 0.0 && (k as usize) < weeks && r >= 0.0 && (r as usize) <= shown)
                        .then_some((r as usize, k as usize))
                });
                let Some((r, k)) = hovered else {
                    return;
                };
                let total = r == shown;
                let first = Day::from_days(hm.weeks[k]);
                let last = Day::from_days(hm.weeks[k] + 6);
                let range = format!("{} – {}", first.format(), last.format());
                if !total {
                    p.rect_stroke(
                        cell(r, k).expand(1.0),
                        2.0,
                        (1.5, v.strong_text_color()),
                        egui::StrokeKind::Outside,
                    );
                }
                let c = if total { week_totals[k] } else { hm.rows[r][k] };
                let who = if total {
                    t!("Everyone")
                } else {
                    ins.contributors[r].name.clone()
                };
                let can_click = !total && c.commits > 0;
                let resp = resp.on_hover_ui_at_pointer(|ui| {
                    ui.label(theme::strong(&who));
                    ui.weak(&range);
                    ui.label(t!("{} commits", c.commits));
                    ui.horizontal(|ui| {
                        ui.colored_label(crate::util::added_color(ui), format!("+{}", c.added));
                        ui.colored_label(crate::util::removed_color(ui), format!("−{}", c.deleted));
                    });
                    if can_click {
                        ui.weak(t!("Click to show these commits in the history"));
                    }
                });
                if can_click {
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        clicked = Some((r, (hm.weeks[k], hm.weeks[k] + 6)));
                    }
                }
            });

        // Row totals.
        let (rect, _) = ui.allocate_exact_size(vec2(HEAT_TOTAL_W, height), Sense::hover());
        let p = ui.painter_at(rect);
        p.text(
            pos2(rect.right(), rect.top() + HEAT_HEADER_H / 2.0),
            egui::Align2::RIGHT_CENTER,
            t!("Total"),
            small.clone(),
            weak,
        );
        for i in 0..shown {
            let y = rect.top() + HEAT_HEADER_H + HEAT_ROW_H * (i as f32 + 0.5);
            p.text(
                pos2(rect.right(), y),
                egui::Align2::RIGHT_CENTER,
                cell_text(&hm.row_total(i), lines),
                egui::FontId::proportional(12.0),
                v.text_color(),
            );
        }
        let all = week_totals
            .iter()
            .fold(insights::Cell::default(), |a, c| insights::Cell {
                commits: a.commits + c.commits,
                added: a.added + c.added,
                deleted: a.deleted + c.deleted,
            });
        p.text(
            pos2(rect.right(), rect.bottom() - HEAT_ROW_H / 2.0),
            egui::Align2::RIGHT_CENTER,
            cell_text(&all, lines),
            small.clone(),
            weak,
        );
    });

    if let Some((i, span)) = clicked
        && let Some(c) = ins.contributors.get(i)
    {
        filter_history(ui.ctx(), cmds, c, span, path);
    }

    // Legend of the scale, and more rows.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.weak(t!("Less"));
        for level in 0..=HEAT_LEVELS.len() {
            let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
            ui.painter().rect_filled(r, 2.0, heat_color(ui, level));
        }
        ui.weak(t!("More"));
        ui.add_space(theme::SPACE_S);
        ui.weak(if lines {
            t!("most in a week: {} lines", max)
        } else {
            t!("most in a week: {} commits", max)
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let left = hm.rows.len() - shown;
            if left > 0
                && ui
                    .small_button(t!("Show {} more", left.min(HEAT_MORE)))
                    .clicked()
            {
                heat.rows = shown + left.min(HEAT_MORE);
            }
            if shown > HEAT_ROWS && ui.small_button(t!("Show fewer")).clicked() {
                heat.rows = HEAT_ROWS;
            }
            if ins.contributors.len() > hm.rows.len() {
                ui.weak(t!(
                    "{} people with fewer commits are left out",
                    ins.contributors.len() - hm.rows.len()
                ));
            }
        });
    });
}

/// Short month name ("Jan"), translated.
fn month_name(m: u32) -> String {
    let full = match m {
        1 => t!("January"),
        2 => t!("February"),
        3 => t!("March"),
        4 => t!("April"),
        5 => t!("May"),
        6 => t!("June"),
        7 => t!("July"),
        8 => t!("August"),
        9 => t!("September"),
        10 => t!("October"),
        11 => t!("November"),
        _ => t!("December"),
    };
    full.chars().take(3).collect()
}

/// Command palette entries for the view.
pub fn palette_entries(
    _: &crate::settings::Settings,
    tab: Option<&RepoTab>,
    list: &mut Vec<crate::ui::palette::Entry>,
) {
    use crate::ui::palette::{Entry, Group};
    if tab.is_none() {
        return;
    }
    let go =
        |page: &'static str| move || crate::ui::history_options::cmd(move |t, _| open(t, page));
    for (label, page) in [
        (t!("Show repository insights"), ""),
        (t!("Clean up the repository…"), "cleanup"),
        (t!("Sparse checkout…"), "sparse"),
    ] {
        list.push(Entry::new(Group::Commands, label, "", go(page)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heat_levels_use_the_whole_scale() {
        assert_eq!(heat_level(0, 10), 0);
        assert_eq!(heat_level(1, 100), 1);
        assert_eq!(heat_level(10, 10), 4);
        assert_eq!(heat_level(50, 10), 4);
        assert!(heat_level(3, 10) < heat_level(7, 10));
        assert_eq!(month_name(2).chars().count(), 3);
    }

    #[test]
    fn person_filters_cover_the_week() {
        let c = insights::Contributor {
            name: "Ana".into(),
            email: "ana@example.com".into(),
            ..Default::default()
        };
        let (f, label) = person_filters(&c, (19_723, 19_729), "src");
        assert_eq!(f.author, "ana@example.com");
        assert_eq!(
            (f.since.as_str(), f.until.as_str()),
            ("2024-01-01", "2024-01-07")
        );
        assert_eq!(f.path, "src");
        assert_eq!(label, "Ana · 2024-01-01 – 2024-01-07");
        let nameless = insights::Contributor {
            name: "Bob".into(),
            ..Default::default()
        };
        assert_eq!(person_filters(&nameless, (0, 6), "").0.author, "Bob");
    }

    #[test]
    fn periods_have_days() {
        assert_eq!(Period::All.days(), None);
        assert_eq!(Period::Month.days(), Some(30));
        assert_eq!(Period::default(), Period::Year);
    }
}
