//! UI tests of the first-run setup assistant.

use egui_kittest::kittest::Queryable;

use crate::i18n::Language;
use crate::ui::setup::Step;
use crate::ui_tests::{frames, harness, repo};

type H = egui_kittest::Harness<'static, crate::app::SpiderApp>;

/// Opens the assistant from Help > Setup wizard….
fn open_from_menu(h: &mut H) {
    h.query_all_by_label("Help").next().unwrap().click();
    frames(h);
    h.get_by_label_contains("Setup wizard…").click();
    frames(h);
}

fn step(h: &H) -> Step {
    h.state().setup.step()
}

#[test]
fn does_not_open_by_itself_in_tests_and_opens_from_the_menu() {
    let dir = repo();
    let mut h = harness(dir.path());
    frames(&mut h);
    assert!(!h.state().setup.open);
    assert!(h.query_by_label_contains("Welcome to Spider").is_none());
    open_from_menu(&mut h);
    assert!(h.state().setup.open);
    assert_eq!(step(&h), Step::Welcome);
    assert!(h.query_by_label_contains("Welcome to Spider").is_some());
}

#[test]
fn next_skip_back_and_finish_later() {
    let dir = repo();
    let mut h = harness(dir.path());
    frames(&mut h);
    open_from_menu(&mut h);
    h.get_by_label_contains("Next").click();
    frames(&mut h);
    assert_eq!(step(&h), Step::Sync);
    h.get_by_label("Skip").click();
    frames(&mut h);
    assert_eq!(step(&h), Step::Identity);
    assert!(h.query_by_label_contains("into every commit").is_some());
    h.get_by_label_contains("Back").click();
    frames(&mut h);
    assert_eq!(step(&h), Step::Sync);

    // "Finish later" closes and remembers the step for the next start.
    h.get_by_label("Finish later").click();
    frames(&mut h);
    assert!(!h.state().setup.open);
    let prefs = &h.state().settings.setup;
    assert!(prefs.started && !prefs.done);
    assert_eq!(prefs.step, Step::Sync.index());
}

#[test]
fn the_last_step_finishes_for_good() {
    let dir = repo();
    let mut h = harness(dir.path());
    frames(&mut h);
    open_from_menu(&mut h);
    // The side bar jumps to a step.
    h.get_by_label_contains("Ready").click();
    frames(&mut h);
    assert_eq!(step(&h), Step::Done);
    assert!(h.query_by_label_contains("Command palette").is_some());
    h.get_by_label("Open Spider").click();
    frames(&mut h);
    assert!(!h.state().setup.open);
    assert!(h.state().settings.setup.done);
}

#[test]
fn welcome_changes_language_theme_and_density() {
    let dir = repo();
    let mut h = harness(dir.path());
    frames(&mut h);
    open_from_menu(&mut h);
    h.get_by_label("Português (Brasil)").click();
    h.step();
    // Changed in the settings, which the next frame applies; put English
    // back at once so tests running in parallel keep their labels.
    assert_eq!(h.state().settings.language, Language::PortugueseBrazil);
    h.state_mut().settings.language = Language::English;
    h.get_by_label("High contrast").click();
    h.step();
    assert_eq!(
        h.state().settings.theme,
        crate::settings::ThemeChoice::HighContrast
    );
    h.get_by_label("Compact").click();
    h.step();
    assert_eq!(
        h.state().settings.prefs.density,
        crate::theme::Density::Compact
    );
}
