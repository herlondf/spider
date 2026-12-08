//! The built-in terminal panel with a real shell (`sh`, so Unix only).

use std::time::{Duration, Instant};

use eframe::egui::{Event, Key, Modifiers};
use egui_kittest::Harness;

use crate::app::SpiderApp;
use crate::command::Command;
use crate::tab::View;
use crate::terminal::TerminalCmd;
use crate::ui_tests::{frames, harness, repo};

fn handle(h: &mut Harness<'_, SpiderApp>, cmd: Command) {
    let ctx = h.ctx.clone();
    h.state_mut().handle(cmd, &ctx);
    frames(h);
}

fn screen(h: &Harness<'_, SpiderApp>) -> String {
    h.state().tabs[0]
        .terminal
        .session
        .as_ref()
        .map(|s| s.with_parser(|p| p.screen().contents()))
        .unwrap_or_default()
}

/// Steps frames until the screen has a line `want`.
fn wait_for_line(h: &mut Harness<'_, SpiderApp>, want: &str) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) {
        h.step();
        if screen(h).lines().any(|l| l.trim_end() == want) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("no line {want:?} on the screen:\n{}", screen(h));
}

fn focused(h: &Harness<'_, SpiderApp>) -> bool {
    crate::ui::terminal::has_focus(&h.ctx, &h.state().tabs[0])
}

#[cfg(unix)]
#[test]
fn the_panel_runs_a_shell_in_the_repository_and_keeps_the_keys() {
    let dir = repo();
    let mut h = harness(dir.path());
    h.state_mut().settings.terminal.shell = "sh".into();
    frames(&mut h);
    assert!(!h.state().tabs[0].terminal.open);

    handle(&mut h, Command::Terminal(TerminalCmd::ToggleFocus));
    assert!(h.state().tabs[0].terminal.open);
    assert!(h.state().tabs[0].terminal.session.is_some());
    assert!(focused(&h), "the terminal takes the focus when shown");

    // Typed text and Enter reach the shell, which runs in the repository.
    h.event(Event::Text(
        "echo spider-$((40+2)); basename \"$PWD\"".into(),
    ));
    h.key_press(Key::Enter);
    wait_for_line(&mut h, "spider-42");
    let name = dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    wait_for_line(&mut h, &name);

    // App shortcuts do not fire while the terminal has the focus: Ctrl+2
    // (local changes) goes to the shell.
    assert_eq!(h.state().tabs[0].view, View::History);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Num2);
    frames(&mut h);
    assert_eq!(h.state().tabs[0].view, View::History);

    // Ctrl+C without a selection interrupts instead of copying.
    // Wait until the shell runs the command: a Ctrl+C typed ahead reaches the
    // shell at its prompt and the sleep would run to the end.
    h.event(Event::Text("echo before-$((0+1)); sleep 30".into()));
    h.key_press(Key::Enter);
    wait_for_line(&mut h, "before-1");
    std::thread::sleep(Duration::from_millis(300));
    // Ctrl+C: the copy event elsewhere, a key on macOS (Cmd+C copies there).
    if cfg!(target_os = "macos") {
        h.key_press_modifiers(Modifiers::CTRL, Key::C);
    } else {
        h.event(Event::Copy);
    }
    h.step();
    h.event(Event::Text("echo after-$((1+1))".into()));
    h.key_press(Key::Enter);
    wait_for_line(&mut h, "after-2");

    // The shortcut hides the focused terminal; the shell keeps running.
    handle(&mut h, Command::Terminal(TerminalCmd::ToggleFocus));
    assert!(!h.state().tabs[0].terminal.open);
    assert!(h.state().tabs[0].terminal.session.is_some());
    assert!(!focused(&h));

    // Shown again, the same session is there.
    handle(&mut h, Command::Terminal(TerminalCmd::Show));
    assert!(screen(&h).contains("after-2"));

    // When the shell exits, Enter starts a new one.
    h.event(Event::Text("exit".into()));
    h.key_press(Key::Enter);
    let start = Instant::now();
    while !h.state().tabs[0]
        .terminal
        .session
        .as_ref()
        .is_some_and(|s| s.has_exited())
    {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "the shell did not exit"
        );
        h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    frames(&mut h);
    h.key_press(Key::Enter);
    frames(&mut h);
    let s = h.state().tabs[0].terminal.session.as_ref();
    assert!(s.is_some_and(|s| !s.has_exited()), "a new shell runs");
}

#[test]
fn the_toggle_follows_the_focus() {
    use crate::terminal::TabTerminal;
    let mut t = TabTerminal::default();
    t.apply(TerminalCmd::ToggleFocus, false);
    assert!(t.open && t.focus_next);
    // Shown but not focused: the shortcut focuses it.
    t.focus_next = false;
    t.apply(TerminalCmd::ToggleFocus, false);
    assert!(t.open && t.focus_next);
    // Focused: the shortcut hides it.
    t.apply(TerminalCmd::ToggleFocus, true);
    assert!(!t.open);
    // The button toggles whatever the focus.
    t.apply(TerminalCmd::Toggle, false);
    assert!(t.open);
    t.apply(TerminalCmd::Toggle, false);
    assert!(!t.open);
    t.apply(TerminalCmd::Restart, false);
    assert!(t.open && t.session.is_none());
}

#[test]
fn the_toolbar_button_shows_the_panel() {
    let dir = repo();
    let mut h = harness(dir.path());
    frames(&mut h);
    let ids: Vec<&str> = crate::keymap::Action::ALL.iter().map(|a| a.id()).collect();
    assert!(ids.contains(&"toggle_terminal"));
    // The toolbar button shows the panel.
    use egui_kittest::kittest::Queryable;
    h.state_mut().settings.terminal.shell = "sh".into();
    h.get_by_label(&format!("{} Terminal", crate::icons::TERMINAL))
        .click();
    frames(&mut h);
    assert!(h.state().tabs[0].terminal.open);
}
