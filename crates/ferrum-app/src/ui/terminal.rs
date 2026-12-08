//! The built-in terminal panel under a repository tab (see `terminal` for
//! the shell and the screen).
//!
//! - `route_input`: early in the frame, while the terminal has the keyboard
//!   focus, its keys go to the shell and nothing else sees them (only the
//!   show/hide shortcut stays for the app).
//! - `show`: the panel: a header with the title and buttons, then the
//!   screen. Mouse: drag selects (Shift+drag when the program uses the
//!   mouse), double-click selects a word, the wheel scrolls back (or goes
//!   to the program), right-click opens a menu.

use eframe::egui::{
    self, Color32, CornerRadius, Event, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2,
    text::{LayoutJob, TextFormat},
};

use crate::command::{Command, Commands};
use crate::icons;
use crate::keymap::{self, Action};
use crate::settings::{Settings, ThemeChoice};
use crate::tab::RepoTab;
use crate::terminal::colors::{CellStyle, Scheme};
use crate::terminal::keys::{self, Modes, MouseEvent};
use crate::terminal::{Session, TabTerminal, TerminalCmd};

const MAC: bool = cfg!(target_os = "macos");
/// Room around the screen inside the panel.
const PAD: f32 = 4.0;

/// Selection, scrolling and mouse state of a tab's terminal.
#[derive(Debug, Default, Clone)]
pub struct ViewState {
    /// Where the drag started and where it is now: (line, column), the line
    /// counted from the top of the live screen (negative in the scrollback).
    selection: Option<((i64, u16), (i64, u16))>,
    /// Output generation the selection was made at (new output drops it).
    selection_generation: u64,
    /// Wheel movement not yet a whole line.
    scroll_rest: f32,
    /// A mouse button reported to the program as pressed.
    reported_button: Option<u8>,
    /// Character cell size, for tests.
    pub cell: Vec2,
}

/// The id that holds the keyboard focus for the terminal of `tab`.
pub fn focus_id(tab: &RepoTab) -> egui::Id {
    egui::Id::unique(("terminal-screen", tab.path()))
}

/// Whether the terminal of `tab` has the keyboard focus.
pub fn has_focus(ctx: &egui::Context, tab: &RepoTab) -> bool {
    tab.terminal.open && ctx.memory(|m| m.has_focus(focus_id(tab)))
}

/// Sends this frame's keys to the shell while the terminal has the focus.
/// Returns whether it did (the app then skips its own shortcuts).
pub fn route_input(ctx: &egui::Context, tab: &mut RepoTab) -> bool {
    if !has_focus(ctx, tab) {
        return false;
    }
    let term = &mut tab.terminal;
    let mut out: Vec<u8> = Vec::new();
    let mut paste: Option<String> = None;
    let mut copy = false;
    let mut restart = false;
    let mut scroll: Option<i64> = None;
    let exited = term.session.as_ref().is_none_or(Session::has_exited);
    let (modes, alternate, has_selection) =
        term.session
            .as_ref()
            .map_or((Modes::default(), false, false), |s| {
                s.with_parser(|p| {
                    let sc = p.screen();
                    (
                        Modes {
                            app_cursor: sc.application_cursor(),
                        },
                        sc.alternate_screen(),
                        term.view.selection.is_some_and(|(a, b)| a != b),
                    )
                })
            });
    ctx.input_mut(|i| {
        let alt_held = i.modifiers.alt;
        let ctrl_held = if MAC {
            i.modifiers.ctrl
        } else {
            i.modifiers.command
        };
        let events = std::mem::take(&mut i.events);
        let mut kept = Vec::with_capacity(events.len());
        for e in events {
            match &e {
                Event::Key {
                    key,
                    physical_key,
                    pressed,
                    modifiers: m,
                    ..
                } => {
                    if keymap::event_is(Action::ToggleTerminal, *key, *physical_key, *m) {
                        kept.push(e);
                        continue;
                    }
                    // Cmd shortcuts stay with the app on macOS.
                    if MAC && m.mac_cmd {
                        kept.push(e);
                        continue;
                    }
                    if !*pressed {
                        continue;
                    }
                    let ctrl = if MAC { m.ctrl } else { m.ctrl || m.command };
                    if exited {
                        restart |= *key == Key::Enter;
                        continue;
                    }
                    // Ctrl+Shift+C / Ctrl+Shift+V: copy and paste.
                    if !MAC && ctrl && m.shift && *key == Key::C {
                        copy = true;
                        continue;
                    }
                    if !MAC && ctrl && m.shift && *key == Key::V {
                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        continue;
                    }
                    // Shift+PageUp/PageDown/Home/End scroll back (outside full-screen programs).
                    if m.shift && !ctrl && !alternate {
                        let page = i64::from(term.session.as_ref().map_or(20, |s| s.size().0));
                        let step = match key {
                            Key::PageUp => Some(page - 1),
                            Key::PageDown => Some(-(page - 1)),
                            Key::Home => Some(i64::MAX / 4),
                            Key::End => Some(i64::MIN / 4),
                            _ => None,
                        };
                        if let Some(step) = step {
                            scroll = Some(scroll.unwrap_or(0).saturating_add(step));
                            continue;
                        }
                    }
                    // AltGr is Ctrl+Alt on Windows: the character comes as text.
                    if cfg!(windows)
                        && m.ctrl
                        && m.alt
                        && !matches!(key_kind(*key), KeyKind::Special)
                    {
                        continue;
                    }
                    if let Some(bytes) = keys::key_bytes(*key, *m, ctrl, modes) {
                        out.extend(bytes);
                    }
                }
                Event::Text(text) => {
                    if !exited {
                        // Alt+letter sends ESC first (Option composes characters on macOS).
                        let meta = alt_held && !ctrl_held && !MAC;
                        out.extend(keys::text_bytes(text, meta));
                    }
                }
                // Ctrl+C copies a selection, else interrupts; Cmd+C copies on macOS.
                Event::Copy => {
                    if MAC || has_selection {
                        copy = true;
                    } else if !exited {
                        out.push(0x03);
                    }
                }
                Event::Cut => {
                    if !MAC && !exited {
                        out.push(0x18);
                    }
                }
                Event::Paste(text) => paste = Some(text.clone()),
                _ => kept.push(e),
            }
        }
        i.events = kept;
    });
    if copy && let Some(text) = selected_text(term) {
        ctx.copy_text(text);
        term.view.selection = None;
    }
    if restart {
        term.session = None;
        term.error = None;
    }
    if let Some(s) = &term.session {
        if let Some(lines) = scroll {
            s.with_parser(|p| {
                let now = p.screen().scrollback() as i64;
                let to = now.saturating_add(lines).max(0) as usize;
                p.screen_mut().set_scrollback(to);
            });
        }
        if !out.is_empty() || paste.is_some() {
            // Typing goes back to the live screen.
            s.with_parser(|p| p.screen_mut().set_scrollback(0));
            term.view.selection = None;
        }
        s.write(&out);
        if let Some(text) = paste {
            s.paste(&text);
        }
    }
    true
}

enum KeyKind {
    Special,
    Character,
}

/// Keys that never type a character (AltGr cannot make them text).
fn key_kind(key: Key) -> KeyKind {
    match key {
        Key::ArrowUp
        | Key::ArrowDown
        | Key::ArrowLeft
        | Key::ArrowRight
        | Key::Home
        | Key::End
        | Key::PageUp
        | Key::PageDown
        | Key::Insert
        | Key::Delete
        | Key::Backspace
        | Key::Enter
        | Key::Tab
        | Key::Escape => KeyKind::Special,
        _ => KeyKind::Character,
    }
}

/// The selected text, if any.
fn selected_text(term: &TabTerminal) -> Option<String> {
    let s = term.session.as_ref()?;
    let ((r1, c1), (r2, c2)) = ordered(term.view.selection?);
    if (r1, c1) == (r2, c2) {
        return None;
    }
    let text = s.with_parser(|p| {
        let back = p.screen().scrollback() as i64;
        let rows = i64::from(p.screen().size().0.get());
        // Rows on screen now: line + scrollback.
        let to_row = |l: i64| (l + back).clamp(0, rows - 1) as u16;
        p.screen().contents_between(to_row(r1), c1, to_row(r2), c2)
    });
    Some(text)
}

fn ordered(sel: ((i64, u16), (i64, u16))) -> ((i64, u16), (i64, u16)) {
    let (a, b) = sel;
    if a <= b { (a, b) } else { (b, a) }
}

/// The colors for the current theme.
pub fn scheme(ui: &egui::Ui, settings: &Settings) -> Scheme {
    let v = ui.visuals();
    let accent = crate::theme::accent(ui);
    let bg = v.extreme_bg_color;
    let fg = v.text_color();
    if !v.dark_mode {
        Scheme::light(bg, fg, accent)
    } else if settings.theme == ThemeChoice::HighContrast {
        Scheme::high_contrast(bg, fg, accent)
    } else {
        Scheme::dark(bg, fg, accent)
    }
}

/// The panel: header and screen.
pub fn show(ui: &mut egui::Ui, tab: &mut RepoTab, settings: &Settings, cmds: &mut Commands) {
    header(ui, tab, cmds);
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    screen(ui, rect, tab, settings, cmds);
}

fn header(ui: &mut egui::Ui, tab: &mut RepoTab, cmds: &mut Commands) {
    let dir = tab.path().to_path_buf();
    ui.horizontal(|ui| {
        ui.label(icons::text(icons::TERMINAL, t!("Terminal")));
        let title = tab.terminal.session.as_ref().and_then(Session::title);
        let shown = title.unwrap_or_else(|| dir.display().to_string());
        ui.add(egui::Label::new(egui::RichText::new(shown).weak()).truncate());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let close = ui
                .add(icons::icon_button(icons::X))
                .on_hover_text(hide_tip());
            if close.clicked() {
                cmds.push(Command::Terminal(TerminalCmd::Hide));
            }
            let ext = ui
                .add(icons::icon_button(icons::ARROW_SQUARE_OUT))
                .on_hover_text(t!("Open in external terminal"));
            if ext.clicked() {
                cmds.push(Command::External(crate::external::Launch::Terminal {
                    dir: dir.clone(),
                }));
            }
            let restart = ui
                .add(icons::icon_button(icons::ARROW_CLOCKWISE))
                .on_hover_text(t!("Restart the shell"));
            if restart.clicked() {
                cmds.push(Command::Terminal(TerminalCmd::Restart));
            }
            let clear = ui
                .add(icons::icon_button(icons::BROOM))
                .on_hover_text(t!("Clear"));
            if clear.clicked() {
                cmds.push(Command::Terminal(TerminalCmd::Clear));
            }
        });
    });
}

fn hide_tip() -> String {
    let key = keymap::text(Action::ToggleTerminal);
    if key.is_empty() {
        t!("Hide the terminal")
    } else {
        format!("{} ({key})", t!("Hide the terminal"))
    }
}

/// Cell width and line height for the font.
fn metrics(ctx: &egui::Context, font: &FontId) -> Vec2 {
    // Measured on laid-out text: layout rounds advances to pixels, so a
    // single glyph's width would drift from where runs of text end up.
    const N: usize = 64;
    let w = ctx.fonts_mut(|f| {
        f.layout_no_wrap("M".repeat(N), font.clone(), Color32::WHITE)
            .size()
            .x
    }) / N as f32;
    Vec2::new(w.max(1.0), (font.size * 1.3).round().max(1.0))
}

/// Screen size that fits in `rect`: (rows, columns).
pub fn grid_size(rect: Rect, cell: Vec2) -> (u16, u16) {
    let cols = ((rect.width() - 2.0 * PAD) / cell.x).floor().max(10.0);
    let rows = ((rect.height() - 2.0 * PAD) / cell.y).floor().max(2.0);
    (rows.min(500.0) as u16, cols.min(1000.0) as u16)
}

fn screen(
    ui: &mut egui::Ui,
    rect: Rect,
    tab: &mut RepoTab,
    settings: &Settings,
    cmds: &mut Commands,
) {
    let ctx = ui.ctx().clone();
    let id = focus_id(tab);
    let opts = &settings.terminal;
    let font = crate::util::code_font(opts.font_size.clamp(8.0, 32.0));
    let cell = metrics(&ctx, &font);
    let size = grid_size(rect, cell);
    let colors = scheme(ui, settings);
    let dir = tab.path().to_path_buf();
    let term = &mut tab.terminal;
    term.view.cell = cell;

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, colors.background);

    if term.session.is_none() && term.error.is_none() {
        match Session::spawn(&opts.shell, &dir, size, opts.scrollback, &ctx) {
            Ok(s) => term.session = Some(s),
            Err(e) => term.error = Some(e),
        }
    }
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    if std::mem::take(&mut term.focus_next) || resp.clicked() || resp.drag_started() {
        resp.request_focus();
    }
    let focused = resp.has_focus();
    if focused {
        // Tab, arrows and Escape belong to the shell, not to focus moves.
        ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
    }
    if let Some(err) = term.error.clone() {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(12.0)));
        child.colored_label(
            child.visuals().error_fg_color,
            t!("The shell could not start: {}", err),
        );
        if child.button(t!("Try again")).clicked() {
            term.error = None;
        }
        return;
    }
    let Some(session) = term.session.as_mut() else {
        return;
    };
    session.resize(size.0, size.1);
    let origin = rect.min + Vec2::splat(PAD);
    let gen_now = session.generation();
    if term.view.selection.is_some() && term.view.selection_generation != gen_now {
        term.view.selection = None;
    }

    mouse(ui, &resp, origin, cell, term, gen_now);
    resp.context_menu(|ui| context_menu(ui, dir.clone(), term, cmds));

    let Some(session) = term.session.as_ref() else {
        return;
    };
    let selection = term.view.selection.map(ordered);
    let exited = session.has_exited();
    session.with_parser(|p| {
        let sc = p.screen();
        let back = sc.scrollback() as i64;
        let (rows, cols) = (sc.size().0.get(), sc.size().1.get());
        for row in 0..rows {
            let y = origin.y + f32::from(row) * cell.y;
            let line = i64::from(row) - back;
            paint_row(&painter, sc, row, cols, origin.x, y, cell, &font, &colors);
            if let Some(((l1, c1), (l2, c2))) = selection
                && line >= l1
                && line <= l2
            {
                let from = if line == l1 { c1 } else { 0 };
                let to = if line == l2 { c2 } else { cols };
                if to > from {
                    let r = Rect::from_min_size(
                        Pos2::new(origin.x + f32::from(from) * cell.x, y),
                        Vec2::new(f32::from(to - from) * cell.x, cell.y),
                    );
                    painter.rect_filled(r, CornerRadius::ZERO, colors.selection);
                }
            }
        }
        if back == 0 && !sc.hide_cursor() && !exited {
            paint_cursor(&painter, sc, origin, cell, &font, &colors, focused);
        }
        if back > 0 {
            let text = t!("↑ {} lines — Shift+End to return", back);
            let pos = Pos2::new(rect.right() - PAD - 4.0, rect.top() + PAD);
            let g = painter.layout_no_wrap(text, FontId::proportional(11.0), colors.foreground);
            let r = Rect::from_min_size(
                Pos2::new(pos.x - g.size().x - 6.0, pos.y),
                g.size() + Vec2::new(6.0, 2.0),
            );
            painter.rect_filled(r, CornerRadius::same(3), colors.ansi[0]);
            painter.galley(r.min + Vec2::new(3.0, 1.0), g, colors.foreground);
        }
    });
    if exited {
        let text = t!("Process exited — press Enter to restart");
        let g = painter.layout_no_wrap(text, FontId::proportional(12.0), colors.background);
        let r = Rect::from_center_size(
            Pos2::new(rect.center().x, rect.bottom() - 18.0),
            g.size() + Vec2::new(16.0, 6.0),
        );
        painter.rect_filled(r, CornerRadius::same(4), colors.foreground);
        painter.galley(r.min + Vec2::new(8.0, 3.0), g, colors.background);
        if resp.clicked() {
            term.session = None;
        }
    }
    if focused {
        painter.rect_stroke(
            rect.shrink(0.5),
            CornerRadius::ZERO,
            Stroke::new(1.0, colors.cursor.gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
    }
}

/// Paints one screen row: backgrounds, then text in runs of one style.
#[allow(clippy::too_many_arguments)]
fn paint_row(
    painter: &egui::Painter,
    sc: &vt100::Screen,
    row: u16,
    cols: u16,
    left: f32,
    y: f32,
    cell: Vec2,
    font: &FontId,
    colors: &Scheme,
) {
    let x_of = |c: u16| left + f32::from(c) * cell.x;
    // Runs of plain ASCII text with the same style.
    let mut run = String::new();
    let mut run_start = 0u16;
    let mut run_style: Option<(Color32, bool, bool)> = None;
    let flush = |run: &mut String, start: u16, style: Option<(Color32, bool, bool)>| {
        if run.trim_end().is_empty() {
            run.clear();
            return;
        }
        let Some((fg, italic, underline)) = style else {
            return;
        };
        let mut job = LayoutJob::default();
        job.append(
            run,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: fg,
                italics: italic,
                underline: if underline {
                    Stroke::new(1.0, fg)
                } else {
                    Stroke::NONE
                },
                ..Default::default()
            },
        );
        let g = painter.layout_job(job);
        let dy = (cell.y - g.size().y) / 2.0;
        painter.galley(Pos2::new(x_of(start), y + dy), g, fg);
        run.clear();
    };
    let mut col = 0u16;
    while col < cols {
        let Some(c) = sc.cell(row, col) else {
            break;
        };
        if c.is_wide_continuation() {
            col += 1;
            continue;
        }
        let style = CellStyle::of(c);
        let (fg, bg) = colors.cell_colors(&style);
        let width = if c.is_wide() { 2 } else { 1 };
        if let Some(bg) = bg {
            let r = Rect::from_min_size(
                Pos2::new(x_of(col), y),
                Vec2::new(cell.x * f32::from(width), cell.y),
            );
            painter.rect_filled(r.expand2(Vec2::new(0.5, 0.0)), CornerRadius::ZERO, bg);
        }
        let text = c.contents();
        let key = (fg, style.italic, style.underline);
        let ascii = text.len() == 1 && text.is_ascii() || text.is_empty();
        if ascii && width == 1 {
            if run_style != Some(key) {
                flush(&mut run, run_start, run_style);
                run_start = col;
                run_style = Some(key);
            }
            run.push_str(if text.is_empty() { " " } else { text });
        } else {
            // Other characters alone, centered in their cells, so a
            // fallback font with other widths cannot shift the line.
            flush(&mut run, run_start, run_style);
            run_style = None;
            let g = painter.layout_no_wrap(text.to_owned(), font.clone(), fg);
            let w = cell.x * f32::from(width);
            let dx = (w - g.size().x) / 2.0;
            let dy = (cell.y - g.size().y) / 2.0;
            painter.galley(Pos2::new(x_of(col) + dx, y + dy), g, fg);
            if style.underline {
                let uy = y + cell.y - 2.0;
                painter.hline(x_of(col)..=x_of(col) + w, uy, Stroke::new(1.0, fg));
            }
        }
        col += width;
    }
    flush(&mut run, run_start, run_style);
}

fn paint_cursor(
    painter: &egui::Painter,
    sc: &vt100::Screen,
    origin: Pos2,
    cell: Vec2,
    font: &FontId,
    colors: &Scheme,
    focused: bool,
) {
    let (row, col) = sc.cursor_position();
    let min = origin + Vec2::new(f32::from(col) * cell.x, f32::from(row) * cell.y);
    let c = sc.cell(row, col);
    let width = if c.is_some_and(vt100::Cell::is_wide) {
        2.0
    } else {
        1.0
    };
    let r = Rect::from_min_size(min, Vec2::new(cell.x * width, cell.y));
    use vt100::CursorStyle as S;
    match sc.cursor_style() {
        S::BlinkUnderline | S::SteadyUnderline => {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(r.left(), r.bottom() - 2.0), r.max),
                CornerRadius::ZERO,
                colors.cursor,
            );
        }
        S::BlinkVerticalBar | S::SteadyVerticalBar => {
            painter.rect_filled(
                Rect::from_min_max(r.min, Pos2::new(r.left() + 2.0, r.bottom())),
                CornerRadius::ZERO,
                colors.cursor,
            );
        }
        _ if focused => {
            painter.rect_filled(r, CornerRadius::ZERO, colors.cursor);
            if let Some(text) = c
                .map(vt100::Cell::contents)
                .filter(|t| !t.trim().is_empty())
            {
                let g = painter.layout_no_wrap(text.to_owned(), font.clone(), colors.background);
                let dx = (r.width() - g.size().x) / 2.0;
                let dy = (cell.y - g.size().y) / 2.0;
                painter.galley(r.min + Vec2::new(dx, dy), g, colors.background);
            }
        }
        _ => {
            painter.rect_stroke(
                r.shrink(0.5),
                CornerRadius::ZERO,
                Stroke::new(1.0, colors.cursor),
                egui::StrokeKind::Inside,
            );
        }
    }
}

/// Cell under `pos`: (row, column), clamped to the screen. With `round`,
/// the column is the nearest boundary (for selections).
fn cell_at(pos: Pos2, origin: Pos2, cell: Vec2, size: (u16, u16), round: bool) -> (u16, u16) {
    let x = (pos.x - origin.x) / cell.x;
    let col = if round { x.round() } else { x.floor() };
    let row = ((pos.y - origin.y) / cell.y).floor();
    (
        row.clamp(0.0, f32::from(size.0 - 1)) as u16,
        col.clamp(0.0, f32::from(size.1)) as u16,
    )
}

fn mouse(
    ui: &egui::Ui,
    resp: &egui::Response,
    origin: Pos2,
    cell: Vec2,
    term: &mut TabTerminal,
    generation: u64,
) {
    let Some(session) = term.session.as_ref() else {
        return;
    };
    let (mode, sgr, alternate, back, size) = session.with_parser(|p| {
        let sc = p.screen();
        (
            sc.mouse_protocol_mode(),
            sc.mouse_protocol_encoding() == vt100::MouseProtocolEncoding::Sgr,
            sc.alternate_screen(),
            sc.scrollback() as i64,
            sc.size(),
        )
    });
    let size = (size.0.get(), size.1.get());
    let (shift, pointer, wheel, pressed, released) = ui.input(|i| {
        (
            i.modifiers.shift,
            i.pointer.interact_pos(),
            i.smooth_scroll_delta().y,
            [
                egui::PointerButton::Primary,
                egui::PointerButton::Middle,
                egui::PointerButton::Secondary,
            ]
            .map(|b| i.pointer.button_pressed(b)),
            [
                egui::PointerButton::Primary,
                egui::PointerButton::Middle,
                egui::PointerButton::Secondary,
            ]
            .map(|b| i.pointer.button_released(b)),
        )
    });
    let reporting = mode != vt100::MouseProtocolMode::None && !shift;
    let exited = session.has_exited();

    // The wheel: scroll back, or tell the program.
    if resp.hovered() && wheel != 0.0 {
        term.view.scroll_rest += wheel / cell.y;
        let lines = term.view.scroll_rest.trunc() as i64;
        term.view.scroll_rest -= lines as f32;
        if lines != 0 {
            let pos = pointer.map(|p| cell_at(p, origin, cell, size, false));
            let (row, col) = pos.unwrap_or((0, 0));
            if reporting && !exited {
                let ev = if lines > 0 {
                    MouseEvent::WheelUp
                } else {
                    MouseEvent::WheelDown
                };
                for _ in 0..lines.unsigned_abs().min(10) {
                    session.write(&keys::mouse_report(ev, row, col, sgr));
                }
            } else if alternate && !exited {
                // Programs on the alternate screen (less, man) scroll with arrows.
                let key = if lines > 0 {
                    Key::ArrowUp
                } else {
                    Key::ArrowDown
                };
                let app = session.with_parser(|p| p.screen().application_cursor());
                let modes = Modes { app_cursor: app };
                if let Some(bytes) = keys::key_bytes(key, egui::Modifiers::NONE, false, modes) {
                    for _ in 0..lines.unsigned_abs().min(10) {
                        session.write(&bytes);
                    }
                }
            } else {
                session.with_parser(|p| {
                    let to = (p.screen().scrollback() as i64 + lines).max(0) as usize;
                    p.screen_mut().set_scrollback(to);
                });
            }
        }
    }

    // Clicks for programs that read the mouse (Shift+drag still selects).
    if reporting && !exited {
        if let Some(p) = pointer.filter(|_| resp.hovered() || term.view.reported_button.is_some()) {
            let (row, col) = cell_at(p, origin, cell, size, false);
            for (n, &down) in pressed.iter().enumerate() {
                if down && resp.hovered() {
                    term.view.reported_button = Some(n as u8);
                    session.write(&keys::mouse_report(
                        MouseEvent::Press(n as u8),
                        row,
                        col,
                        sgr,
                    ));
                }
            }
            for (n, &up) in released.iter().enumerate() {
                if up && term.view.reported_button == Some(n as u8) {
                    term.view.reported_button = None;
                    session.write(&keys::mouse_report(
                        MouseEvent::Release(n as u8),
                        row,
                        col,
                        sgr,
                    ));
                }
            }
        }
        return;
    }

    // Selection.
    let to_line = |row: u16| i64::from(row) - back;
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(p) = resp.interact_pointer_pos()
    {
        let (row, col) = cell_at(p, origin, cell, size, true);
        term.view.selection = Some(((to_line(row), col), (to_line(row), col)));
        term.view.selection_generation = generation;
    } else if resp.dragged_by(egui::PointerButton::Primary)
        && let (Some(p), Some((anchor, _))) = (pointer, term.view.selection)
    {
        let (row, col) = cell_at(p, origin, cell, size, true);
        term.view.selection = Some((anchor, (to_line(row), col)));
    } else if resp.double_clicked()
        && let Some(p) = resp.interact_pointer_pos()
    {
        let (row, col) = cell_at(p, origin, cell, size, false);
        let line: Vec<String> = session.with_parser(|p| {
            (0..size.1)
                .map(|c| {
                    p.screen()
                        .cell(row, c)
                        .map(|x| x.contents().to_owned())
                        .unwrap_or_default()
                })
                .collect()
        });
        let (a, b) = word_bounds(&line, col as usize);
        term.view.selection = Some(((to_line(row), a as u16), (to_line(row), b as u16)));
        term.view.selection_generation = generation;
    } else if resp.clicked_by(egui::PointerButton::Primary) {
        term.view.selection = None;
    }
}

/// The word around column `col`: [start, end) of the cells that are not
/// spaces or separators.
pub fn word_bounds(cells: &[String], col: usize) -> (usize, usize) {
    let is_word = |s: &str| {
        let c = s.chars().next().unwrap_or(' ');
        !c.is_whitespace() && !"\"'`()[]{}<>|;,".contains(c)
    };
    if col >= cells.len() || !is_word(&cells[col]) {
        return (col, (col + 1).min(cells.len()));
    }
    let mut a = col;
    while a > 0 && is_word(&cells[a - 1]) {
        a -= 1;
    }
    let mut b = col + 1;
    while b < cells.len() && is_word(&cells[b]) {
        b += 1;
    }
    (a, b)
}

fn context_menu(
    ui: &mut egui::Ui,
    dir: std::path::PathBuf,
    term: &mut TabTerminal,
    cmds: &mut Commands,
) {
    let copy_key = if MAC { "Cmd+C" } else { "Ctrl+Shift+C" };
    let paste_key = if MAC { "Cmd+V" } else { "Ctrl+Shift+V" };
    let text = selected_text(term);
    let copy = egui::Button::new(icons::text(icons::COPY, t!("Copy"))).shortcut_text(copy_key);
    if ui.add_enabled(text.is_some(), copy).clicked() {
        if let Some(t) = text {
            ui.ctx().copy_text(t);
        }
        term.view.selection = None;
        ui.close();
    }
    let paste =
        egui::Button::new(icons::text(icons::CLIPBOARD_TEXT, t!("Paste"))).shortcut_text(paste_key);
    if ui.add(paste).clicked() {
        term.focus_next = true;
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        ui.close();
    }
    ui.separator();
    if ui.button(icons::text(icons::BROOM, t!("Clear"))).clicked() {
        cmds.push(Command::Terminal(TerminalCmd::Clear));
        ui.close();
    }
    if ui
        .button(icons::text(icons::ARROW_CLOCKWISE, t!("Restart the shell")))
        .clicked()
    {
        cmds.push(Command::Terminal(TerminalCmd::Restart));
        ui.close();
    }
    if ui
        .button(icons::text(
            icons::ARROW_SQUARE_OUT,
            t!("Open in external terminal"),
        ))
        .clicked()
    {
        cmds.push(Command::External(crate::external::Launch::Terminal { dir }));
        ui.close();
    }
    ui.separator();
    if ui
        .button(icons::text(icons::X, t!("Hide the terminal")))
        .clicked()
    {
        cmds.push(Command::Terminal(TerminalCmd::Hide));
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_fits_the_rect() {
        let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(808.0, 208.0));
        assert_eq!(grid_size(r, Vec2::new(8.0, 20.0)), (10, 100));
        // Never smaller than 2 × 10.
        let tiny = Rect::from_min_size(Pos2::ZERO, Vec2::new(5.0, 5.0));
        assert_eq!(grid_size(tiny, Vec2::new(8.0, 20.0)), (2, 10));
    }

    #[test]
    fn cells_under_the_pointer() {
        let o = Pos2::new(10.0, 10.0);
        let cell = Vec2::new(8.0, 20.0);
        assert_eq!(
            cell_at(Pos2::new(10.0, 10.0), o, cell, (5, 40), false),
            (0, 0)
        );
        assert_eq!(
            cell_at(Pos2::new(29.0, 55.0), o, cell, (5, 40), false),
            (2, 2)
        );
        // Selections snap to the nearest boundary.
        assert_eq!(
            cell_at(Pos2::new(23.0, 10.0), o, cell, (5, 40), true),
            (0, 2)
        );
        // Clamped to the screen.
        assert_eq!(
            cell_at(Pos2::new(-50.0, 999.0), o, cell, (5, 40), false),
            (4, 0)
        );
    }

    #[test]
    fn double_click_selects_a_word() {
        let cells: Vec<String> = "git log --oneline".chars().map(String::from).collect();
        assert_eq!(word_bounds(&cells, 5), (4, 7));
        assert_eq!(word_bounds(&cells, 0), (0, 3));
        assert_eq!(word_bounds(&cells, 10), (8, 17));
        // On a space: just that cell.
        assert_eq!(word_bounds(&cells, 3), (3, 4));
    }

    #[test]
    fn selections_are_ordered() {
        assert_eq!(ordered(((3, 1), (1, 5))), ((1, 5), (3, 1)));
        assert_eq!(ordered(((0, 9), (0, 2))), ((0, 2), (0, 9)));
    }
}
