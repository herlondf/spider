//! The built-in terminal: a shell in a pseudo-terminal per repository tab,
//! shown in a panel under the tab (see `ui::terminal`).
//!
//! - `portable-pty` opens the pseudo-terminal: a Unix PTY, or ConPTY on
//!   Windows. It is the PTY layer of WezTerm, so resizing and ConPTY quirks
//!   are handled.
//! - `vt100` keeps the screen: it parses the shell's output (colors, cursor
//!   moves, the alternate screen of vim and less, scrollback) into a grid of
//!   cells that the panel paints.
//!
//! A thread per session reads the PTY into the parser and asks egui for a
//! repaint, so the UI never waits for the shell. Dropping the session kills
//! the shell (closing the tab or the app).

pub mod colors;
pub mod keys;

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};

/// Lines kept above the screen.
pub const DEFAULT_SCROLLBACK: usize = 5000;

/// Settings > Tools > Built-in terminal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalSettings {
    /// A plain click on the toolbar's Terminal button opens the external
    /// terminal (as before the built-in one existed) instead of the panel.
    pub button_opens_external: bool,
    /// Program to run; empty for the user's shell ($SHELL, or PowerShell on
    /// Windows). Words are split like a shell would.
    pub shell: String,
    /// Font size of the panel.
    pub font_size: f32,
    /// Lines kept above the screen.
    pub scrollback: usize,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            button_opens_external: false,
            shell: String::new(),
            font_size: 12.5,
            scrollback: DEFAULT_SCROLLBACK,
        }
    }
}

/// What menus, buttons and shortcuts ask of the active tab's terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalCmd {
    /// Show it (with the focus) or hide it.
    Toggle,
    /// The shortcut: show and focus; when shown, focus; when focused, hide.
    ToggleFocus,
    Show,
    Hide,
    /// End the shell and start a new one.
    Restart,
    /// Clear the screen (the shell redraws its prompt) and the scrollback.
    Clear,
}

/// The terminal of one repository tab.
#[derive(Default)]
pub struct TabTerminal {
    /// The panel is shown.
    pub open: bool,
    /// Move the keyboard focus to the terminal next frame.
    pub focus_next: bool,
    pub session: Option<Session>,
    /// Why the shell could not start.
    pub error: Option<String>,
    /// Selection, scroll position and other view state.
    pub view: crate::ui::terminal::ViewState,
}

impl TabTerminal {
    /// Shows the panel and gives it the focus.
    pub fn show(&mut self) {
        self.open = true;
        self.focus_next = true;
    }

    /// Runs `cmd`; `focused` tells whether the terminal has the keyboard focus.
    pub fn apply(&mut self, cmd: TerminalCmd, focused: bool) {
        match cmd {
            TerminalCmd::Toggle if self.open => self.open = false,
            TerminalCmd::ToggleFocus if self.open && focused => self.open = false,
            TerminalCmd::Toggle | TerminalCmd::ToggleFocus | TerminalCmd::Show => self.show(),
            TerminalCmd::Hide => self.open = false,
            TerminalCmd::Restart => {
                self.session = None;
                self.error = None;
                self.show();
            }
            TerminalCmd::Clear => {
                if let Some(s) = &self.session {
                    s.with_parser(|p| p.screen_mut().clear_scrollback());
                    // Ctrl+L: the shell clears the screen and redraws its prompt.
                    s.write(b"\x0c");
                }
                self.view = Default::default();
                self.focus_next = self.open;
            }
        }
    }
}

/// What vt100 reports besides the screen: the window title.
#[derive(Default)]
pub struct Events {
    pub title: Option<String>,
}

impl vt100::Callbacks for Events {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.title = Some(String::from_utf8_lossy(title).into_owned());
    }
}

pub type Parser = vt100::Parser<Events>;

/// A running shell.
pub struct Session {
    parser: Arc<Mutex<Parser>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    exited: Arc<AtomicBool>,
    /// Bumped on every chunk of output (the view drops its selection).
    generation: Arc<AtomicU64>,
    size: (u16, u16),
}

/// The program started for `shell` (see `TerminalSettings::shell`).
pub fn command(shell: &str, dir: &Path) -> CommandBuilder {
    let words = split_words(shell);
    let mut cmd = match words.split_first() {
        Some((program, args)) => {
            let mut c = CommandBuilder::new(program);
            c.args(args);
            c
        }
        None if cfg!(windows) => CommandBuilder::new("powershell.exe"),
        None => CommandBuilder::new_default_prog(),
    };
    cmd.cwd(dir);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    cmd.env("TERM_PROGRAM", "spider");
    cmd
}

/// Splits a command line into words: spaces separate, quotes group.
pub fn split_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut has_word = false;
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                has_word = true;
            }
            (None, c) if c.is_whitespace() => {
                if has_word || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                has_word = false;
            }
            (None, c) => word.push(c),
        }
    }
    if has_word || !word.is_empty() {
        out.push(word);
    }
    out
}

fn nonzero(n: u16) -> std::num::NonZeroU16 {
    std::num::NonZeroU16::new(n.max(1)).unwrap_or(std::num::NonZeroU16::MIN)
}

impl Session {
    /// Starts `shell` in `dir` with a screen of `rows` × `cols`.
    pub fn spawn(
        shell: &str,
        dir: &Path,
        (rows, cols): (u16, u16),
        scrollback: usize,
        ctx: &egui::Context,
    ) -> Result<Session, String> {
        let (rows, cols) = (rows.max(2), cols.max(10));
        let pty = portable_pty::native_pty_system();
        let pair = pty
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| e.to_string())?;
        let child = pair
            .slave
            .spawn_command(command(shell, dir))
            .map_err(|e| e.to_string())?;
        // The shell holds the slave side now; closing ours lets EOF through.
        drop(pair.slave);
        let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let parser = Arc::new(Mutex::new(vt100::Parser::new_with_callbacks(
            nonzero(rows),
            nonzero(cols),
            scrollback,
            Events::default(),
        )));
        let writer: Arc<Mutex<Box<dyn Write + Send>>> = Arc::new(Mutex::new(writer));
        let exited = Arc::new(AtomicBool::new(false));
        let generation = Arc::new(AtomicU64::new(0));
        {
            let parser = parser.clone();
            let writer = writer.clone();
            let exited = exited.clone();
            let generation = generation.clone();
            let ctx = ctx.clone();
            std::thread::Builder::new()
                .name("terminal-reader".into())
                .spawn(move || read_loop(reader, parser, writer, exited, generation, ctx))
                .map_err(|e| e.to_string())?;
        }
        Ok(Session {
            parser,
            writer,
            master: pair.master,
            child,
            exited,
            generation,
            size: (rows, cols),
        })
    }

    /// The screen, locked while the closure runs.
    pub fn with_parser<R>(&self, f: impl FnOnce(&mut Parser) -> R) -> R {
        let mut p = self.parser.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut p)
    }

    /// Sends bytes to the shell, as typed.
    pub fn write(&self, bytes: &[u8]) {
        if bytes.is_empty() || self.has_exited() {
            return;
        }
        let mut w = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let _ = w.write_all(bytes).and_then(|_| w.flush());
    }

    /// Pastes text, wrapped in bracketed-paste markers when the program
    /// asked for them (so shells do not run each pasted line).
    pub fn paste(&self, text: &str) {
        let bracketed = self.with_parser(|p| p.screen().bracketed_paste());
        self.write(&keys::paste_bytes(text, bracketed));
    }

    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    /// Resizes the screen and the PTY (the shell gets SIGWINCH).
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let (rows, cols) = (rows.max(2), cols.max(10));
        if (rows, cols) == self.size {
            return;
        }
        self.size = (rows, cols);
        self.with_parser(|p| p.screen_mut().set_size(nonzero(rows), nonzero(cols)));
        let _ = self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
    }

    /// The shell has exited (or its output closed).
    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::Relaxed)
    }

    /// Changes whenever output arrives.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// The title the shell set (OSC 0/2), if any.
    pub fn title(&self) -> Option<String> {
        self.with_parser(|p| p.callbacks().title.clone())
            .filter(|t| !t.is_empty())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        // Reap it so no zombie is left behind; it is gone after the kill.
        let _ = self.child.try_wait();
    }
}

/// Reads the shell's output until it closes.
fn read_loop(
    mut reader: Box<dyn Read + Send>,
    parser: Arc<Mutex<Parser>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    exited: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    ctx: egui::Context,
) {
    let mut buf = vec![0u8; 64 * 1024];
    let mut queries = keys::QueryScanner::default();
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let chunk = &buf[..n];
                let found = queries.scan(chunk);
                let reply = {
                    let mut p = parser.lock().unwrap_or_else(|e| e.into_inner());
                    p.process(chunk);
                    keys::replies(&found, p.screen())
                };
                if !reply.is_empty() {
                    let mut w = writer.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = w.write_all(&reply).and_then(|_| w.flush());
                }
                generation.fetch_add(1, Ordering::Relaxed);
                ctx.request_repaint();
            }
        }
    }
    exited.store(true, Ordering::Relaxed);
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_shell_words() {
        assert_eq!(split_words(""), Vec::<String>::new());
        assert_eq!(split_words("  bash  -l "), ["bash", "-l"]);
        assert_eq!(
            split_words(r#""C:\Program Files\Git\bin\bash.exe" --login"#),
            [r"C:\Program Files\Git\bin\bash.exe", "--login"]
        );
        assert_eq!(split_words("zsh -c 'echo hi'"), ["zsh", "-c", "echo hi"]);
        assert_eq!(split_words("a ''"), ["a", ""]);
    }

    #[test]
    fn command_runs_in_the_folder_with_a_color_terminal() {
        let dir = std::env::temp_dir();
        let cmd = command("sh -i", &dir);
        assert_eq!(cmd.get_argv(), &["sh", "-i"]);
        assert_eq!(cmd.get_cwd().map(std::path::PathBuf::from), Some(dir));
        assert_eq!(cmd.get_env("TERM"), Some("xterm-256color".as_ref()));
    }

    /// A real shell in a PTY: what it prints reaches the screen.
    #[cfg(unix)]
    #[test]
    fn a_shell_prints_to_the_screen_and_exits() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let s = Session::spawn("sh", dir.path(), (10, 40), 100, &ctx).unwrap();
        s.write(b"printf 'he''llo\\n'; exit\n");
        let start = std::time::Instant::now();
        while !s.has_exited() && start.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(s.has_exited(), "the shell did not exit");
        let text = s.with_parser(|p| p.screen().contents());
        // The prompt can land on the same line as the output ("$ hello"),
        // depending on when the shell reads the input.
        assert!(
            text.lines()
                .any(|l| l.trim_end().ends_with("hello") && !l.contains("printf")),
            "{text}"
        );
    }
}
