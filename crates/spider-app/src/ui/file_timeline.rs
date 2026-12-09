//! The file timeline (file history > Timeline): a slider with one tick per
//! commit of the file, oldest on the left. Dragging it shows the file as it
//! was at that commit, with the lines changed since the commit before it
//! (or that diff alone). ←/→ step one commit, Play walks to the newest.
//! The blame's commit strip is the same slider (`slider`).

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use eframe::egui::{self, Align2, Color32, FontId, Key, Rect, Sense, pos2, vec2};
use spider_core::file_timeline::{self, LineKind, Revision};
use spider_core::{FileCommit, Oid, Repo, short};

use crate::icons;
use crate::ui::blame::FileView;
use crate::util::{format_date, format_day};

const SLIDER_H: f32 = 30.0;
const ROW: f32 = 18.0;
/// Revisions kept in memory.
const CACHE: usize = 48;
/// Time per step while playing.
const PLAY_STEP: f64 = 0.8;

type Key2 = (Oid, String);
type Loaded = Arc<Result<Shown, String>>;

/// A revision ready to draw.
pub(crate) struct Shown {
    rev: Revision,
    /// Longest line in characters, for horizontal scrolling.
    longest: usize,
}

#[derive(Default)]
pub struct TimelineState {
    /// Position in the file history (0: newest).
    pub index: usize,
    /// Only the changed lines (a diff), instead of the whole file.
    pub show_diff: bool,
    /// Playing: when the last step was taken.
    playing: Option<f64>,
    cache: HashMap<Key2, Loaded>,
    order: VecDeque<Key2>,
    pending: Option<(Key2, Receiver<Result<Shown, String>>)>,
    /// The revision drawn and its index: the last one ready, so dragging
    /// faster than revisions load does not blank the view.
    shown: Option<(usize, Loaded)>,
    /// Newest commit of the history the index belongs to.
    history_of: Option<Oid>,
    /// Bring the first change into view on the next frame.
    scroll_to_change: bool,
}

impl TimelineState {
    /// Index of the revision on screen (once loaded).
    pub fn shown_index(&self) -> Option<usize> {
        self.shown.as_ref().map(|s| s.0)
    }

    /// Whether the revision on screen is loaded and text: (added, removed).
    #[cfg(test)]
    pub fn shown_counts(&self) -> Option<(usize, usize)> {
        match self.shown.as_ref()?.1.as_ref() {
            Ok(Shown {
                rev: Revision::Text { added, removed, .. },
                ..
            }) => Some((*added, *removed)),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    fn step(&mut self, entries: usize, older: bool) {
        if older {
            self.index = (self.index + 1).min(entries.saturating_sub(1));
        } else {
            self.index = self.index.saturating_sub(1);
        }
    }

    /// Starts loading what the slider points at, keeps the cache and picks
    /// the revision to draw.
    fn update(&mut self, ctx: &egui::Context, repo: &Repo, entries: &[FileCommit]) {
        let newest = entries.first().map(|e| e.commit.id);
        if self.history_of != newest {
            // A new history (reload, other branch): start at the newest.
            self.history_of = newest;
            self.index = 0;
            self.shown = None;
            self.playing = None;
        }
        self.index = self.index.min(entries.len().saturating_sub(1));
        if let Some((key, rx)) = &self.pending {
            match rx.try_recv() {
                Ok(r) => {
                    let key = key.clone();
                    self.pending = None;
                    self.remember(key, Arc::new(r));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    let key = key.clone();
                    self.pending = None;
                    self.remember(key, Arc::new(Err(t!("Loading stopped unexpectedly."))));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(30))
                }
            }
        }
        let Some(entry) = entries.get(self.index) else {
            self.shown = None;
            return;
        };
        let want = (entry.commit.id, entry.path.clone());
        if let Some(r) = self.cache.get(&want) {
            if self.shown.as_ref().map(|s| s.0) != Some(self.index) {
                self.scroll_to_change = true;
            }
            self.shown = Some((self.index, r.clone()));
            return;
        }
        // One load at a time: while one runs, the slider may move on; the
        // newest position is loaded next.
        if self.pending.is_none() {
            let pair: Vec<FileCommit> = entries[self.index..].iter().take(2).cloned().collect();
            let path = repo.path().to_path_buf();
            let (tx, rx) = mpsc::channel();
            let repaint = ctx.clone();
            std::thread::spawn(move || {
                let r = Repo::open(&path)
                    .and_then(|repo| file_timeline::revision(&repo, &pair, 0))
                    .map(|rev| Shown {
                        longest: longest(&rev),
                        rev,
                    })
                    .map_err(|e| e.to_string());
                let _ = tx.send(r);
                repaint.request_repaint();
            });
            self.pending = Some((want, rx));
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    fn remember(&mut self, key: Key2, value: Loaded) {
        if self.cache.insert(key.clone(), value).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > CACHE {
            if let Some(old) = self.order.pop_front() {
                self.cache.remove(&old);
            }
        }
    }
}

fn longest(rev: &Revision) -> usize {
    match rev {
        Revision::Text { lines, .. } => lines
            .iter()
            .map(|l| l.text.chars().count())
            .max()
            .unwrap_or(0),
        _ => 0,
    }
}

// ----- The slider -----

/// What the pointer did on the slider.
#[derive(Default)]
pub(crate) struct SliderOut {
    /// Index being dragged to.
    pub dragging: Option<usize>,
    /// Index clicked, or where a drag ended.
    pub picked: Option<usize>,
}

/// One tick per entry (newest first in `entries`, drawn oldest on the
/// left), the handle at `current`. `marked` ticks are drawn stronger (the
/// blame's commits). `hint` is shown in the tooltip.
pub(crate) fn slider(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    entries: &[FileCommit],
    current: Option<usize>,
    marked: &dyn Fn(usize) -> bool,
    hint: &str,
) -> SliderOut {
    let mut out = SliderOut::default();
    let n = entries.len();
    if n == 0 {
        return out;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), SLIDER_H), Sense::hover());
    let label_w = 76.0;
    let line = Rect::from_x_y_ranges(
        rect.left() + label_w..=rect.right() - label_w,
        rect.y_range(),
    );
    let resp = ui.interact(
        line.expand2(vec2(8.0, 0.0)),
        egui::Id::unique(("file-slider", id)),
        Sense::click_and_drag(),
    );
    let v = ui.visuals().clone();
    let painter = ui.painter_at(rect);
    let y = rect.center().y;
    // k: position from the oldest.
    let x_of = |k: usize| {
        if n <= 1 {
            line.center().x
        } else {
            line.left() + line.width() * k as f32 / (n - 1) as f32
        }
    };
    let nearest = |x: f32| {
        if n <= 1 {
            return 0;
        }
        let k = ((x - line.left()) / line.width() * (n - 1) as f32).round();
        n - 1 - k.clamp(0.0, (n - 1) as f32) as usize
    };
    let weak = v.weak_text_color();
    let oldest = &entries[n - 1].commit;
    let newest = &entries[0].commit;
    painter.text(
        pos2(rect.left() + 2.0, y),
        Align2::LEFT_CENTER,
        format_day(oldest.time, oldest.offset_minutes),
        FontId::proportional(11.0),
        weak,
    );
    painter.text(
        pos2(rect.right() - 2.0, y),
        Align2::RIGHT_CENTER,
        format_day(newest.time, newest.offset_minutes),
        FontId::proportional(11.0),
        weak,
    );
    let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
    if resp.dragged()
        && let Some(p) = pointer
    {
        out.dragging = Some(nearest(p.x));
    }
    if (resp.clicked() || resp.drag_stopped())
        && let Some(p) = pointer
    {
        out.picked = Some(nearest(p.x));
    }
    // Anywhere on the track names the nearest commit (thinned-out ticks
    // included), so every tick can be told apart.
    let hovered = resp.hover_pos().map(|p| nearest(p.x));
    let handle = out.dragging.or(current);
    let accent = crate::theme::accent(ui);
    // The track, filled up to the handle.
    let track = v.widgets.noninteractive.bg_stroke.color;
    painter.line_segment([pos2(line.left(), y), pos2(line.right(), y)], (2.0, track));
    if let Some(h) = handle {
        painter.line_segment(
            [pos2(line.left(), y), pos2(x_of(n - 1 - h), y)],
            (2.0, accent.gamma_multiply(0.6)),
        );
    }
    // Ticks: thinned out when they would touch.
    let every = ((n as f32 * 3.0 / line.width().max(1.0)).ceil() as usize).max(1);
    for (i, _) in entries.iter().enumerate() {
        let k = n - 1 - i;
        let strong = marked(i);
        if !k.is_multiple_of(every) && !strong && Some(i) != hovered {
            continue;
        }
        let x = x_of(k);
        let (h, color) = if strong {
            (6.0, v.hyperlink_color)
        } else {
            (4.0, weak)
        };
        let h = if hovered == Some(i) { h + 3.0 } else { h };
        painter.line_segment([pos2(x, y - h), pos2(x, y + h)], (1.5, color));
    }
    if let Some(h) = handle {
        let c = pos2(x_of(n - 1 - h), y);
        painter.circle_filled(c, 7.0, accent);
        painter.circle_stroke(c, 7.0, (2.0, v.panel_fill));
    }
    let dragged = resp.dragged();
    let resp = resp.on_hover_cursor(if dragged {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::PointingHand
    });
    match hovered {
        Some(i) => {
            let c = &entries[i].commit;
            resp.on_hover_ui_at_pointer(|ui| {
                ui.strong(&c.summary);
                ui.weak(format!(
                    "{} · {} · {}",
                    c.short_id(),
                    c.author,
                    format_date(c.time, c.offset_minutes)
                ));
                if !hint.is_empty() {
                    ui.weak(hint);
                }
            });
        }
        None => {
            resp.on_hover_text(hint);
        }
    }
    out
}

// ----- The view -----

/// Something the view asked for.
pub(crate) enum Act {
    /// Select the commit in the file history.
    InHistory(Oid),
}

pub(crate) fn show(ui: &mut egui::Ui, repo: &Repo, view: &mut FileView) -> Option<Act> {
    let ctx = ui.ctx().clone();
    let entries = view.history.ok().map_or(&[][..], Vec::as_slice);
    if entries.is_empty() {
        ui.weak(t!("No commits changed this file."));
        return None;
    }
    let n = entries.len();
    let st = &mut view.timeline;
    let area = ui.available_rect_before_wrap();

    // ←/→ over the view (when no text field has the keys).
    let keys = ui.rect_contains_pointer(area) && ctx.memory(|m| m.focused().is_none());
    if keys {
        let (left, right) = ctx.input(|i| {
            let plain = i.modifiers.is_none();
            (
                plain && i.key_pressed(Key::ArrowLeft),
                plain && i.key_pressed(Key::ArrowRight),
            )
        });
        if left {
            st.step(n, true);
            st.playing = None;
        }
        if right {
            st.step(n, false);
            st.playing = None;
        }
    }

    // Playing: one step newer once the current revision is on screen.
    if let Some(last) = st.playing {
        let now = ctx.input(|i| i.time);
        if st.index == 0 && st.shown_index() == Some(0) {
            st.playing = None;
        } else if st.shown_index() == Some(st.index) && now - last >= PLAY_STEP {
            st.index = st.index.saturating_sub(1);
            st.playing = Some(now);
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    st.update(&ctx, repo, entries);

    let mut act = None;
    ui.horizontal(|ui| {
        let play = if st.playing.is_some() {
            icons::text(icons::PAUSE, t!("Pause"))
        } else {
            icons::text(icons::PLAY, t!("Play"))
        };
        if ui
            .button(play)
            .on_hover_text(t!("Step through the commits up to the newest"))
            .clicked()
        {
            if st.playing.is_some() {
                st.playing = None;
            } else {
                if st.index == 0 {
                    st.index = n - 1;
                }
                st.playing = Some(ctx.input(|i| i.time));
            }
        }
        if ui
            .add_enabled(st.index + 1 < n, icons::icon_button(icons::CARET_LEFT))
            .on_hover_text(t!("Older commit (←)"))
            .clicked()
        {
            st.step(n, true);
            st.playing = None;
        }
        if ui
            .add_enabled(st.index > 0, icons::icon_button(icons::CARET_RIGHT))
            .on_hover_text(t!("Newer commit (→)"))
            .clicked()
        {
            st.step(n, false);
            st.playing = None;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for (diff, label) in [(true, t!("Changes")), (false, t!("Whole file"))] {
                if ui
                    .add(egui::Button::selectable(st.show_diff == diff, label))
                    .clicked()
                {
                    st.show_diff = diff;
                    st.scroll_to_change = true;
                }
            }
            let out = slider(
                ui,
                view.id,
                entries,
                Some(st.index),
                &|_| false,
                &t!("Drag to see the file at each commit"),
            );
            if let Some(i) = out.dragging.or(out.picked)
                && i != st.index
            {
                st.index = i;
                st.playing = None;
            }
        });
    });

    // The commit at the handle.
    let e = &entries[st.index];
    let c = &e.commit;
    ui.horizontal(|ui| {
        ui.weak(t!("{} of {}", n - st.index, n));
        let link = ui
            .add(
                egui::Label::new(
                    egui::RichText::new(format!("{} {}", short(c.id), c.summary))
                        .color(ui.visuals().hyperlink_color),
                )
                .sense(Sense::click())
                .truncate(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(t!("Show this commit in the file history"));
        if link.clicked() {
            act = Some(Act::InHistory(c.id));
        }
        ui.weak(format!(
            "{} · {}",
            c.author,
            format_date(c.time, c.offset_minutes)
        ));
        if let Some(old) = &e.old_path {
            ui.weak(t!("(renamed from {})", old));
        }
        if let Some((_, r)) = &st.shown
            && let Ok(Shown {
                rev: Revision::Text { added, removed, .. },
                ..
            }) = r.as_ref()
        {
            ui.colored_label(crate::util::added_color(ui), format!("+{added}"));
            ui.colored_label(crate::util::removed_color(ui), format!("−{removed}"));
        }
        if st.pending.is_some() && st.shown_index() != Some(st.index) {
            ui.spinner();
        }
    });
    ui.separator();

    let Some((_, loaded)) = st.shown.clone() else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak(t!("Loading…"));
        });
        return act;
    };
    let shown = match loaded.as_ref() {
        Ok(s) => s,
        Err(e) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
            return act;
        }
    };
    let lines = match &shown.rev {
        Revision::Text { lines, .. } => lines,
        Revision::Missing => {
            ui.weak(t!("The file is not in this commit."));
            return act;
        }
        Revision::Binary => {
            ui.weak(t!("Binary file: no lines to show."));
            return act;
        }
        Revision::TooLarge(size) => {
            ui.weak(t!("The file is too large to show ({} KB).", size / 1024));
            return act;
        }
    };
    let scroll = std::mem::take(&mut st.scroll_to_change);
    code(ui, view.id, lines, shown.longest, st.show_diff, scroll);
    act
}

/// Rows of the view: indexes into `lines`; a whole-file row also says
/// whether lines were removed just above it.
fn rows(lines: &[file_timeline::Line], diff: bool) -> Vec<(usize, bool)> {
    let mut out = Vec::with_capacity(lines.len());
    let mut removed_above = false;
    for (i, l) in lines.iter().enumerate() {
        if diff {
            out.push((i, false));
            continue;
        }
        if l.kind == LineKind::Removed {
            removed_above = true;
            continue;
        }
        out.push((i, removed_above));
        removed_above = false;
    }
    if !diff && removed_above {
        // Lines removed at the end: marked under the last row.
        if let Some(last) = out.last_mut() {
            last.1 = true;
        }
    }
    out
}

fn code(
    ui: &mut egui::Ui,
    id: u64,
    lines: &[file_timeline::Line],
    longest: usize,
    diff: bool,
    scroll_to_change: bool,
) {
    let rows = rows(lines, diff);
    if rows.is_empty() {
        ui.weak(t!("The file is empty."));
        return;
    }
    let font = crate::util::code_font(12.0);
    let row_h = crate::util::code_row_height(ROW);
    let char_w = ui.fonts_mut(|f| f.glyph_width(&font, 'm'));
    let num_font = FontId::monospace(11.0);
    let num_w = 46.0;
    let numbers = if diff { 2.0 } else { 1.0 };
    let gutter = num_w * numbers + 18.0;
    let content_w = gutter + longest as f32 * char_w + 16.0;
    let v = ui.visuals().clone();
    let dark = v.dark_mode;
    let rgba = Color32::from_rgba_unmultiplied;
    let add_bg = rgba(0x2e, 0xa0, 0x43, if dark { 40 } else { 45 });
    let del_bg = rgba(0xf8, 0x51, 0x49, 40);
    let add_fg = crate::util::added_color(ui);
    let del_fg = crate::util::removed_color(ui);
    let weak = v.weak_text_color();

    ui.spacing_mut().item_spacing.y = 0.0;
    let mut area = egui::ScrollArea::both()
        .id_salt(("file-timeline-rows", id, diff))
        .auto_shrink(false);
    if scroll_to_change {
        let first = rows
            .iter()
            .position(|&(i, removed)| removed || lines[i].kind != LineKind::Same);
        if let Some(r) = first {
            area = area.vertical_scroll_offset(r.saturating_sub(3) as f32 * row_h);
        }
    }
    area.show_rows(ui, row_h, rows.len(), |ui, range| {
        let width = ui.available_width().max(content_w);
        for r in range {
            let (i, removed_above) = rows[r];
            let l = &lines[i];
            let (rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
            let p = ui.painter();
            let (bg, marker, color) = match l.kind {
                LineKind::Added => (Some(add_bg), "+", add_fg),
                LineKind::Removed => (Some(del_bg), "−", del_fg),
                LineKind::Same => (None, " ", weak),
            };
            if let Some(bg) = bg {
                p.rect_filled(rect, 0.0, bg);
            }
            if removed_above {
                // Where lines were removed: a red mark at the top edge.
                let y = if r + 1 == rows.len() && i + 1 < lines.len() {
                    rect.bottom()
                } else {
                    rect.top()
                };
                p.line_segment(
                    [pos2(rect.left(), y), pos2(rect.left() + gutter, y)],
                    (2.0, del_fg),
                );
            }
            let y = rect.center().y;
            let mut x = rect.left() + num_w - 6.0;
            let nums: Vec<Option<u32>> = if diff {
                vec![l.old_no, l.new_no]
            } else {
                vec![l.new_no]
            };
            for no in nums {
                if let Some(no) = no {
                    p.text(
                        pos2(x, y),
                        Align2::RIGHT_CENTER,
                        no.to_string(),
                        num_font.clone(),
                        weak,
                    );
                }
                x += num_w;
            }
            let x = rect.left() + num_w * numbers + 2.0;
            p.text(pos2(x, y), Align2::LEFT_CENTER, marker, font.clone(), color);
            p.text(
                pos2(rect.left() + gutter, y),
                Align2::LEFT_CENTER,
                crate::util::expand_tabs(&l.text),
                font.clone(),
                v.text_color(),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use spider_core::file_timeline::compare;

    fn texts(lines: &[file_timeline::Line], diff: bool) -> Vec<(String, bool)> {
        rows(lines, diff)
            .into_iter()
            .map(|(i, r)| (lines[i].text.clone(), r))
            .collect()
    }

    #[test]
    fn whole_file_rows_hide_removed_lines_and_mark_where() {
        let Revision::Text { lines, .. } = compare("a\nb\nc\nd\n", "a\nc\nX\n") else {
            unreachable!()
        };
        let s = |t: &str, r: bool| (t.to_owned(), r);
        assert_eq!(
            texts(&lines, false),
            [s("a", false), s("c", true), s("X", true)]
        );
        assert_eq!(texts(&lines, true).len(), lines.len());
    }

    #[test]
    fn stepping_stays_in_range() {
        let mut st = TimelineState::default();
        st.step(3, true);
        st.step(3, true);
        st.step(3, true);
        assert_eq!(st.index, 2);
        st.step(3, false);
        assert_eq!(st.index, 1);
        st.index = 0;
        st.step(3, false);
        assert_eq!(st.index, 0);
    }
}
