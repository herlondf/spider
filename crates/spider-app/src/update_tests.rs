//! UI tests of the "Update Spider" window.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use crate::app::SpiderApp;
use crate::command::{Command, DevStep};
use crate::icons;
use crate::ui_tests::{frames, harness, repo};

fn handle(h: &mut Harness<'_, SpiderApp>, c: Command) {
    let ctx = h.ctx.clone();
    h.state_mut().handle(c, &ctx);
    frames(h);
}

#[test]
fn the_update_button_opens_the_window() {
    let dir = repo();
    let mut h = harness(dir.path());
    frames(&mut h);
    assert!(h.query_by_label("Update Spider").is_none());
    let v = ("9.9.9".to_owned(), "https://example.com".to_owned());
    h.state_mut().settings.background.update_available = Some(v);
    frames(&mut h);
    h.get_by_label(&icons::text(icons::ARROW_CIRCLE_UP, "Update"))
        .click();
    frames(&mut h);
    h.get_by_label("Update Spider");
    h.get_by_label("Version 9.9.9 is available");
    h.get_by_label("Release notes");
    h.get_by_label("Close").click();
    frames(&mut h);
    assert!(h.query_by_label("Update Spider").is_none());
}

#[test]
fn self_updating_formats_offer_to_install() {
    let dir = repo();
    let mut h = harness(dir.path());
    handle(&mut h, Command::DevStep(DevStep::Update("appimage".into())));
    h.get_by_label("Install and restart");

    // get.sh copies update themselves on Linux (and get.ps1 ones on Windows).
    #[cfg(any(target_os = "linux", windows))]
    {
        handle(&mut h, Command::DevStep(DevStep::Update("script".into())));
        h.get_by_label("Install and restart");
    }
}

#[test]
fn other_formats_say_how_to_update() {
    let dir = repo();
    let mut h = harness(dir.path());
    handle(&mut h, Command::DevStep(DevStep::Update("flatpak".into())));
    h.get_by_label("This copy is updated by Flatpak.");
}
