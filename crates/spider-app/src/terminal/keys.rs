//! What the terminal sends to the shell: keys as xterm encodes them, pasted
//! text, mouse reports, and the answers to the few queries programs make
//! about the terminal (cursor position, device attributes).

use eframe::egui::{Key, Modifiers};

/// Keyboard modes the program asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modes {
    /// DECCKM: arrows send `ESC O A` instead of `ESC [ A`.
    pub app_cursor: bool,
}

/// The xterm modifier parameter: 1 + Shift + 2·Alt + 4·Ctrl.
fn modifier_param(m: Modifiers, ctrl: bool) -> u8 {
    1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(ctrl)
}

/// The bytes for a key press, or `None` when the key types text (that
/// comes as a text event) or means nothing to a terminal.
///
/// `ctrl` is the Control key (on macOS `Modifiers::command` is Cmd, which
/// belongs to the app, so callers pass `modifiers.ctrl` there).
pub fn key_bytes(key: Key, m: Modifiers, ctrl: bool, modes: Modes) -> Option<Vec<u8>> {
    let param = modifier_param(m, ctrl);
    let plain = param == 1;
    // Cursor keys: `ESC [ A`, `ESC O A` in application mode, `ESC [ 1 ; 5 A` with modifiers.
    let cursor = |c: u8| -> Vec<u8> {
        if !plain {
            format!("\x1b[1;{param}{}", c as char).into_bytes()
        } else if modes.app_cursor {
            vec![0x1b, b'O', c]
        } else {
            vec![0x1b, b'[', c]
        }
    };
    // Editing keys: `ESC [ 3 ~`, `ESC [ 3 ; 5 ~` with modifiers.
    let tilde = |n: u8| -> Vec<u8> {
        if plain {
            format!("\x1b[{n}~").into_bytes()
        } else {
            format!("\x1b[{n};{param}~").into_bytes()
        }
    };
    // F1–F4: `ESC O P`, `ESC [ 1 ; 5 P` with modifiers.
    let ss3 = |c: u8| -> Vec<u8> {
        if plain {
            vec![0x1b, b'O', c]
        } else {
            format!("\x1b[1;{param}{}", c as char).into_bytes()
        }
    };
    let alt = |mut bytes: Vec<u8>| -> Vec<u8> {
        if m.alt {
            bytes.insert(0, 0x1b);
        }
        bytes
    };
    let out = match key {
        Key::ArrowUp => cursor(b'A'),
        Key::ArrowDown => cursor(b'B'),
        Key::ArrowRight => cursor(b'C'),
        Key::ArrowLeft => cursor(b'D'),
        Key::Home => cursor(b'H'),
        Key::End => cursor(b'F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F1 => ss3(b'P'),
        Key::F2 => ss3(b'Q'),
        Key::F3 => ss3(b'R'),
        Key::F4 => ss3(b'S'),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        Key::Enter => alt(vec![b'\r']),
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => alt(vec![b'\t']),
        Key::Escape => alt(vec![0x1b]),
        // Ctrl+Backspace deletes a word in most shells as ^H.
        Key::Backspace if ctrl => alt(vec![0x08]),
        Key::Backspace => alt(vec![0x7f]),
        Key::Space if ctrl => alt(vec![0]),
        _ if ctrl => alt(vec![control_byte(key)?]),
        _ => return None,
    };
    Some(out)
}

/// Ctrl+key as a C0 control character (Ctrl+A is 1, Ctrl+[ is ESC…).
pub fn control_byte(key: Key) -> Option<u8> {
    let name = key.name();
    if name.len() == 1 {
        let c = name.as_bytes()[0].to_ascii_uppercase();
        if c.is_ascii_uppercase() {
            return Some(c - b'A' + 1);
        }
    }
    Some(match key {
        Key::OpenBracket => 0x1b,
        Key::Backslash => 0x1c,
        Key::CloseBracket => 0x1d,
        Key::Num6 => 0x1e,
        Key::Minus | Key::Slash => 0x1f,
        Key::Num2 | Key::Backtick => 0,
        _ => return None,
    })
}

/// Text typed with Alt held is sent after ESC (the Meta convention).
pub fn text_bytes(text: &str, alt: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 1);
    if alt {
        out.push(0x1b);
    }
    out.extend_from_slice(text.as_bytes());
    out
}

/// Pasted text: line breaks become carriage returns (what Enter sends), and
/// with bracketed paste the text is wrapped in `ESC [200~ … ESC [201~` (any
/// end marker inside is removed, so a paste cannot end itself early).
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        let inner = text.replace("\x1b[201~", "");
        format!("\x1b[200~{inner}\x1b[201~").into_bytes()
    } else {
        text.into_bytes()
    }
}

/// A mouse event reported to a program that asked for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    Press(u8),
    Release(u8),
    WheelUp,
    WheelDown,
}

/// The report for `ev` at a 0-based cell, in SGR form (`ESC [ < b ; x ; y M`)
/// or the old X10 form when the program did not ask for SGR.
pub fn mouse_report(ev: MouseEvent, row: u16, col: u16, sgr: bool) -> Vec<u8> {
    let (button, release) = match ev {
        MouseEvent::Press(b) => (b, false),
        MouseEvent::Release(b) => (b, true),
        MouseEvent::WheelUp => (64, false),
        MouseEvent::WheelDown => (65, false),
    };
    let (x, y) = (col + 1, row + 1);
    if sgr {
        let end = if release { 'm' } else { 'M' };
        format!("\x1b[<{button};{x};{y}{end}").into_bytes()
    } else {
        let b = if release { 3 } else { button };
        let enc = |v: u16| (v.min(223) as u8) + 32;
        vec![0x1b, b'[', b'M', b + 32, enc(x), enc(y)]
    }
}

/// Queries a program sends to the terminal and expects an answer to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Query {
    /// `ESC [ 6 n`: where is the cursor.
    CursorPosition,
    /// `ESC [ 5 n`: are you OK.
    Status,
    /// `ESC [ c` / `ESC [ 0 c`: what are you.
    DeviceAttributes,
}

/// Finds queries in the output, also when one is split between two reads.
#[derive(Debug, Default)]
pub struct QueryScanner {
    tail: Vec<u8>,
}

const QUERIES: &[(&[u8], Query)] = &[
    (b"\x1b[6n", Query::CursorPosition),
    (b"\x1b[5n", Query::Status),
    (b"\x1b[0c", Query::DeviceAttributes),
    (b"\x1b[c", Query::DeviceAttributes),
];

impl QueryScanner {
    pub fn scan(&mut self, chunk: &[u8]) -> Vec<Query> {
        let mut data = std::mem::take(&mut self.tail);
        let carried = data.len();
        data.extend_from_slice(chunk);
        let mut found = Vec::new();
        let mut i = 0;
        while i < data.len() {
            if data[i] == 0x1b
                && let Some((pat, q)) = QUERIES.iter().find(|(p, _)| data[i..].starts_with(p))
            {
                // A query wholly inside the carried tail was reported last time.
                if i + pat.len() > carried {
                    found.push(*q);
                }
                i += pat.len();
                continue;
            }
            i += 1;
        }
        // Keep a possible start of a query for the next read.
        let keep = data.len().saturating_sub(3);
        if let Some(pos) = data[keep..].iter().rposition(|&b| b == 0x1b) {
            let start = keep + pos;
            let rest = &data[start..];
            if QUERIES
                .iter()
                .any(|(p, _)| p.starts_with(rest) && p.len() > rest.len())
            {
                self.tail = rest.to_vec();
            }
        }
        found
    }
}

/// The answers to `queries`, from the screen after the output was processed.
pub fn replies(queries: &[Query], screen: &vt100::Screen) -> Vec<u8> {
    let mut out = Vec::new();
    for q in queries {
        match q {
            Query::CursorPosition => {
                let (row, col) = screen.cursor_position();
                out.extend(format!("\x1b[{};{}R", row + 1, col + 1).bytes());
            }
            Query::Status => out.extend(b"\x1b[0n"),
            // A VT220 with ANSI colors, like most emulators answer.
            Query::DeviceAttributes => out.extend(b"\x1b[?62;22c"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::NONE;

    fn key(k: Key, m: Modifiers, ctrl: bool) -> Option<String> {
        key_bytes(k, m, ctrl, Modes::default()).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn control_letters_and_symbols() {
        assert_eq!(key(Key::C, Modifiers::CTRL, true).as_deref(), Some("\x03"));
        assert_eq!(key(Key::A, Modifiers::CTRL, true).as_deref(), Some("\x01"));
        assert_eq!(key(Key::Z, Modifiers::CTRL, true).as_deref(), Some("\x1a"));
        assert_eq!(key(Key::D, Modifiers::CTRL, true).as_deref(), Some("\x04"));
        assert_eq!(control_byte(Key::OpenBracket), Some(0x1b));
        assert_eq!(control_byte(Key::Backslash), Some(0x1c));
        assert_eq!(
            key(Key::Space, Modifiers::CTRL, true).as_deref(),
            Some("\0")
        );
        // Alt+Ctrl+A is ESC ^A.
        let m = Modifiers::CTRL | Modifiers::ALT;
        assert_eq!(key(Key::A, m, true).as_deref(), Some("\x1b\x01"));
        // A letter without Ctrl is text, not a key.
        assert_eq!(key(Key::A, NONE, false), None);
        assert_eq!(key(Key::A, Modifiers::SHIFT, false), None);
    }

    #[test]
    fn cursor_keys_follow_the_mode_and_modifiers() {
        assert_eq!(key(Key::ArrowUp, NONE, false).as_deref(), Some("\x1b[A"));
        assert_eq!(key(Key::ArrowLeft, NONE, false).as_deref(), Some("\x1b[D"));
        let app = Modes { app_cursor: true };
        let up = key_bytes(Key::ArrowUp, NONE, false, app).unwrap();
        assert_eq!(up, b"\x1bOA");
        // Ctrl+Right jumps a word: ESC [ 1 ; 5 C.
        let ctrl_right = key(Key::ArrowRight, Modifiers::CTRL, true);
        assert_eq!(ctrl_right.as_deref(), Some("\x1b[1;5C"));
        let shift_up = key(Key::ArrowUp, Modifiers::SHIFT, false);
        assert_eq!(shift_up.as_deref(), Some("\x1b[1;2A"));
        assert_eq!(key(Key::Home, NONE, false).as_deref(), Some("\x1b[H"));
        assert_eq!(key(Key::End, NONE, false).as_deref(), Some("\x1b[F"));
    }

    #[test]
    fn editing_and_function_keys() {
        assert_eq!(key(Key::Delete, NONE, false).as_deref(), Some("\x1b[3~"));
        assert_eq!(key(Key::PageUp, NONE, false).as_deref(), Some("\x1b[5~"));
        assert_eq!(key(Key::PageDown, NONE, false).as_deref(), Some("\x1b[6~"));
        assert_eq!(
            key(Key::Delete, Modifiers::CTRL, true).as_deref(),
            Some("\x1b[3;5~")
        );
        assert_eq!(key(Key::F1, NONE, false).as_deref(), Some("\x1bOP"));
        assert_eq!(key(Key::F5, NONE, false).as_deref(), Some("\x1b[15~"));
        assert_eq!(key(Key::F12, NONE, false).as_deref(), Some("\x1b[24~"));
        assert_eq!(key(Key::Enter, NONE, false).as_deref(), Some("\r"));
        assert_eq!(key(Key::Tab, NONE, false).as_deref(), Some("\t"));
        assert_eq!(
            key(Key::Tab, Modifiers::SHIFT, false).as_deref(),
            Some("\x1b[Z")
        );
        assert_eq!(key(Key::Escape, NONE, false).as_deref(), Some("\x1b"));
        assert_eq!(key(Key::Backspace, NONE, false).as_deref(), Some("\x7f"));
        assert_eq!(
            key(Key::Backspace, Modifiers::ALT, false).as_deref(),
            Some("\x1b\x7f")
        );
    }

    #[test]
    fn text_and_paste() {
        assert_eq!(text_bytes("é", false), "é".as_bytes());
        assert_eq!(text_bytes("b", true), b"\x1bb");
        assert_eq!(paste_bytes("a\nb\r\nc", false), b"a\rb\rc");
        assert_eq!(paste_bytes("ls\n", true), b"\x1b[200~ls\r\x1b[201~");
        // An end marker inside the paste cannot close it early.
        assert_eq!(
            paste_bytes("x\x1b[201~rm -rf", true),
            b"\x1b[200~xrm -rf\x1b[201~"
        );
    }

    #[test]
    fn mouse_reports() {
        assert_eq!(
            mouse_report(MouseEvent::Press(0), 0, 4, true),
            b"\x1b[<0;5;1M"
        );
        assert_eq!(
            mouse_report(MouseEvent::Release(0), 2, 0, true),
            b"\x1b[<0;1;3m"
        );
        assert_eq!(
            mouse_report(MouseEvent::WheelUp, 0, 0, true),
            b"\x1b[<64;1;1M"
        );
        assert_eq!(
            mouse_report(MouseEvent::Press(0), 0, 0, false),
            vec![0x1b, b'[', b'M', 32, 33, 33]
        );
    }

    #[test]
    fn finds_queries_even_when_split() {
        let mut s = QueryScanner::default();
        assert_eq!(s.scan(b"hello\x1b[6nworld"), [Query::CursorPosition]);
        assert_eq!(s.scan(b"abc\x1b["), []);
        assert_eq!(s.scan(b"6n"), [Query::CursorPosition]);
        assert_eq!(
            s.scan(b"\x1b[c\x1b[5n"),
            [Query::DeviceAttributes, Query::Status]
        );
        // Colors are not queries.
        assert_eq!(s.scan(b"\x1b[31mred\x1b[0m"), []);
        assert_eq!(s.scan(b"\x1b"), []);
        assert_eq!(s.scan(b"[0c"), [Query::DeviceAttributes]);
    }

    #[test]
    fn answers_the_cursor_position() {
        let mut p = vt100::Parser::new(
            std::num::NonZeroU16::new(5).unwrap(),
            std::num::NonZeroU16::new(20).unwrap(),
            0,
        );
        p.process(b"ab\r\ncd");
        let out = replies(&[Query::CursorPosition, Query::Status], p.screen());
        assert_eq!(out, b"\x1b[2;3R\x1b[0n");
    }
}
