//! UI tests of the Git hooks window and of branch intents.

use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use crate::app::SpiderApp;
use crate::command::Command;
use crate::ui_tests::{frames, git, harness, repo, settle};

fn handle(h: &mut Harness<'_, SpiderApp>, c: Command) {
    let ctx = h.ctx.clone();
    h.state_mut().handle(c, &ctx);
    frames(h);
}

/// Steps frames until `cond` holds.
fn wait(h: &mut Harness<'_, SpiderApp>, what: &str, cond: impl Fn(&SpiderApp) -> bool) {
    for _ in 0..1000 {
        h.step();
        if cond(h.state()) {
            frames(h);
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn hooks_window_creates_saves_and_runs_a_hook() {
    let dir = repo();
    let p = dir.path();
    let mut h = harness(p);
    handle(&mut h, crate::ui::hooks::open_command());
    assert!(h.state().tabs[0].hooks.open);
    h.get_by_label_contains("Git hooks of");

    handle(
        &mut h,
        crate::ui::history_options::cmd(|t, _| crate::ui::hooks::dev_step(t, "pre-commit")),
    );
    h.get_by_label("Block commits on main and master").click();
    frames(&mut h);
    assert!(h.state().tabs[0].hooks.text.contains("main|master"));
    h.get_by_label("Save").click();
    frames(&mut h);
    let file = p.join(".git/hooks/pre-commit");
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("main|master")
    );

    // An active hook runs on demand, its output in the window.
    h.get_by_label(&crate::icons::text(crate::icons::PLAY, "Run now"))
        .click();
    settle(&mut h);
    // In the window's output (and in the error the hook's failure shows).
    let shown = h.query_all_by_label_contains("Commits on main are not allowed");
    assert!(shown.count() >= 1);

    // And git runs it too: committing on main is refused.
    git(p, &["add", "-A"]);
    let commit = std::process::Command::new("git")
        .current_dir(p)
        .args(["commit", "-q", "-m", "blocked"])
        .output()
        .unwrap();
    assert!(!commit.status.success());

    h.get_by_label("Turn off").click();
    frames(&mut h);
    h.get_by_label("Turn on");
    h.get_by_label("Delete…").click();
    frames(&mut h);
    h.get_by_label("Delete").click();
    frames(&mut h);
    assert!(!file.exists());
    h.get_by_label_contains("Earlier versions (");
}

#[test]
fn intent_card_shows_the_plan_and_ticks_items() {
    let dir = repo();
    let p = dir.path();
    git(p, &["switch", "-q", "-c", "feature"]);
    let g = spider_core::cli::Git::new(p);
    spider_core::intent::write(&g, "feature", "# Add login\n\n- [x] form\n- [ ] tests\n").unwrap();
    let mut h = harness(p);
    wait(&mut h, "the intent", |a| {
        a.tabs[0].intents.contains_key("feature")
    });
    h.get_by_label("Add login");
    h.get_by_label("1 of 2 done");
    h.get_by_label("tests").click();
    frames(&mut h);
    let text = spider_core::intent::read_at(&g, "feature").unwrap();
    assert!(text.contains("- [x] tests"), "{text}");
    h.get_by_label("2 of 2 done");

    // Renaming the branch keeps its plan.
    handle(
        &mut h,
        Command::Run(crate::command::Op::RenameBranch {
            old: "feature".into(),
            new: "login".into(),
        }),
    );
    settle(&mut h);
    wait(&mut h, "the reload", |a| {
        a.tabs[0].intents.contains_key("login")
    });
    assert!(!h.state().tabs[0].intents.contains_key("feature"));

    // The editor saves through the window.
    handle(
        &mut h,
        crate::ui::history_options::cmd(|t, _| crate::ui::intent::dev_step(t, "")),
    );
    h.get_by_label_contains("Intent of login");
}
