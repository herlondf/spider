//! Account & Sync: the synced parts of the settings, their secrets,
//! repositories on another computer, and applying a sync in the app.

use std::collections::BTreeMap;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use spider_core::cloud::crypto::Kdf;
use spider_core::cloud::payload::{Document, Merged, SecretMap, Secrets, Section};
use spider_core::forge::ForgeKind;

use crate::app::SpiderApp;
use crate::cloud::{self, Account, CloudCmd, Indicator, LocalRepo, Part, SyncDone};
use crate::command::{Command, DevStep};
use crate::settings::{ForgeAccount, Settings, ThemeChoice};
use crate::ui::history_model::IssueRule;
use crate::ui_tests::{frames, git, harness, repo};

fn account(token: &str) -> ForgeAccount {
    ForgeAccount {
        kind: ForgeKind::GitHub,
        host: "github.com".into(),
        username: "ana".into(),
        token: token.into(),
        user: String::new(),
        notifications: true,
    }
}

#[test]
fn parts_move_between_computers_but_local_things_stay() {
    let mut a = Settings {
        theme: ThemeChoice::Dark,
        zoom: 1.25,
        ..Default::default()
    };
    a.prefs.git_path = "/opt/git/bin/git".into();
    a.prefs.tab_width = 2;
    a.history.compact_labels = true;
    a.ai.openai_model = "gpt-x".into();
    a.ai.openai_key = "sk-secret".into();
    a.accounts.push(account("ghp_1"));
    a.forge.review_prompt = "Be brief".into();
    a.forge
        .remotes
        .insert("/home/ana/x".into(), "upstream".into());
    a.profiles.push(crate::settings::Profile {
        label: "Work".into(),
        email: "ana@work".into(),
        ..Default::default()
    });

    let mut b = Settings::default();
    b.prefs.git_path = "C:/Git/git.exe".into();
    b.open_repos.push("/tmp/open".into());
    for part in Part::ALL {
        let (data, _) = cloud::without_secrets(&a, part);
        let mut data = data;
        cloud::keep_local_secrets(&b, part, &mut data);
        cloud::apply(&mut b, part, &data, &[]).unwrap();
    }
    assert_eq!(b.theme, ThemeChoice::Dark);
    assert_eq!(b.zoom, 1.25);
    assert_eq!(b.prefs.tab_width, 2);
    assert!(b.history.compact_labels);
    assert_eq!(b.ai.openai_model, "gpt-x");
    assert_eq!(b.profiles[0].email, "ana@work");
    assert_eq!(b.forge.review_prompt, "Be brief");
    // This computer's things stay.
    assert_eq!(b.prefs.git_path, "C:/Git/git.exe");
    assert!(b.forge.remotes.is_empty());
    assert_eq!(b.open_repos.len(), 1);
    // Secrets do not travel in the parts.
    assert_eq!(b.accounts[0].token, "");
    assert_eq!(b.ai.openai_key, "");

    let secrets = cloud::secrets(&a);
    assert_eq!(secrets["/accounts/accounts/0/token"], "ghp_1");
    assert_eq!(secrets["/ai/ai/openai_key"], "sk-secret");
    cloud::apply_secrets(&mut b, &secrets);
    assert_eq!(b.accounts[0].token, "ghp_1");
    assert_eq!(b.ai.openai_key, "sk-secret");

    // A part that is off is neither read nor written.
    b.cloud.off.insert("ai".into());
    assert!(!cloud::secrets(&b).keys().any(|k| k.starts_with("/ai")));
}

#[test]
fn a_part_keeps_its_fingerprint_until_it_changes() {
    let mut s = Settings::default();
    let before = cloud::fingerprint_of(&s, Part::Shortcuts);
    assert_eq!(before, cloud::fingerprint_of(&s, Part::Shortcuts));
    s.theme = ThemeChoice::Light;
    assert_eq!(before, cloud::fingerprint_of(&s, Part::Shortcuts));
    let p = cloud::fingerprint_of(&s, Part::Preferences);
    s.theme = ThemeChoice::Dark;
    assert_ne!(p, cloud::fingerprint_of(&s, Part::Preferences));
}

#[test]
fn repositories_are_found_by_remote_on_the_other_computer() {
    let here = repo();
    git(
        here.path(),
        &["remote", "add", "origin", "git@github.com:ana/alpha.git"],
    );
    let mut a = Settings::default();
    let e = a.library.entry(here.path());
    e.name = "Alpha".into();
    e.color = Some([1, 2, 3]);
    e.folder = "work".into();
    a.library.folders.push("work".into());
    a.library.workspaces.push(crate::repos::Workspace {
        name: "client".into(),
        ..Default::default()
    });
    let key = cloud::local_index(&[here.path().to_path_buf()])[0]
        .shared_key
        .clone();
    assert!(key.starts_with("common:"));
    a.history.repos.entry(key).or_default().issue_rules = vec![IssueRule {
        pattern: "#(\\d+)".into(),
        url: "https://t/$1".into(),
    }];
    let mut data = cloud::extract(&a, Part::Repositories);
    cloud::enrich_repositories(&mut data);
    let entry = &data["repos"][0];
    assert_eq!(entry["remote"], "git@github.com:ana/alpha.git");
    assert_eq!(entry["issue_rules"][0]["url"], "https://t/$1");
    // Another repository, only on the first computer.
    data["repos"].as_array_mut().unwrap().push(serde_json::json!({
        "path": "/nowhere/beta", "name": "", "folder": "", "remote": "https://github.com/ana/beta.git"
    }));

    // The second computer has alpha elsewhere, cloned over HTTPS.
    let there = repo();
    git(
        there.path(),
        &["remote", "add", "origin", "https://github.com/ana/alpha"],
    );
    let mut b = Settings::default();
    b.library.entry(there.path());
    let index = cloud::local_index(&[there.path().to_path_buf()]);
    cloud::apply(&mut b, Part::Repositories, &data, &index).unwrap();
    let got = b.library.get(there.path()).unwrap();
    assert_eq!((got.name.as_str(), got.folder.as_str()), ("Alpha", "work"));
    assert_eq!(got.color, Some([1, 2, 3]));
    assert_eq!(b.library.folders, ["work"]);
    assert!(b.library.workspaces.iter().any(|w| w.name == "client"));
    let rules = &b.history.repos[&index[0].shared_key].issue_rules;
    assert_eq!(rules[0].pattern, "#(\\d+)");
    assert_eq!(b.cloud.remote_repos.len(), 1);
    assert_eq!(b.cloud.remote_repos[0].name, "beta");

    // Once cloned here, it leaves the list.
    let index = vec![LocalRepo {
        remote: "github.com/ana/beta".into(),
        ..Default::default()
    }];
    cloud::prune_remote_repos(&mut b, &index);
    assert!(b.cloud.remote_repos.is_empty());
}

#[test]
fn the_local_key_is_made_once_and_private() {
    let dir = tempfile::tempdir().unwrap();
    let k = cloud::local_key(dir.path()).unwrap();
    assert_eq!(k, cloud::local_key(dir.path()).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join("sync.key"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "only the user may read it");
    }
    let sealed = cloud::seal_text(&k, "refresh-1");
    assert_eq!(cloud::open_text(&k, &sealed).as_deref(), Some("refresh-1"));
}

fn signed_in(h: &mut Harness<'_, SpiderApp>) {
    let local = cloud::local_key(&cloud::data_dir().unwrap()).unwrap();
    let c = &mut h.state_mut().settings.cloud;
    c.account = Some(Account {
        email: "ana@example.com".into(),
        name: "Ana Lima".into(),
        picture: String::new(),
    });
    c.refresh = Some(cloud::seal_text(&local, "rt"));
}

fn run(h: &mut Harness<'_, SpiderApp>, cmd: Command) {
    let ctx = h.ctx.clone();
    h.state_mut().handle(cmd, &ctx);
    frames(h);
}

#[test]
fn changes_here_are_stamped_after_the_first_look() {
    let dir = repo();
    let mut h = harness(dir.path());
    signed_in(&mut h);
    h.state_mut().notice_changes();
    let stamps = h.state().settings.cloud.stamps.clone();
    assert_eq!(stamps["preferences"].updated, 0);
    assert!(h.state().cloud.dirty_since.is_none());
    h.state_mut().settings.zoom = 1.5;
    h.state_mut().notice_changes();
    assert!(h.state().settings.cloud.stamps["preferences"].updated > 0);
    assert_eq!(
        h.state().settings.cloud.stamps["shortcuts"],
        stamps["shortcuts"]
    );
    assert!(h.state().cloud.dirty_since.is_some());
}

#[test]
fn a_sync_from_another_computer_is_applied_and_its_secrets_unlocked() {
    let dir = repo();
    let mut h = harness(dir.path());
    signed_in(&mut h);
    h.state_mut().settings.accounts.push(account(""));
    h.state_mut().notice_changes();

    // What the other computer uploaded.
    let mut other = Settings {
        zoom: 1.1,
        ..Default::default()
    };
    other.accounts.push(account("ghp_from_laptop"));
    let kdf = Kdf::with_cost(1024, 1);
    let key = kdf.derive("hunter2-long").unwrap();
    let mut secrets = SecretMap::new();
    secrets.insert(
        "/accounts/accounts/0/token".into(),
        "ghp_from_laptop".into(),
    );
    let mut take = BTreeMap::new();
    for part in [Part::Preferences, Part::Accounts] {
        let (data, _) = cloud::without_secrets(&other, part);
        take.insert(part.id().to_owned(), Section { updated: 500, data });
    }
    let done = SyncDone {
        outcome: spider_core::cloud::Outcome {
            merged: Merged {
                doc: Document {
                    version: 3,
                    ..Default::default()
                },
                take,
                take_secrets: Some(Secrets::seal(&secrets, &key, &kdf, 400)),
                upload: false,
            },
            file_id: "f1".into(),
            uploaded: false,
        },
        index: Vec::new(),
    };
    h.state_mut().apply_sync(done);
    frames(&mut h);
    let s = &h.state().settings;
    assert_eq!(s.zoom, 1.1);
    assert_eq!(s.cloud.file_id, "f1");
    assert_eq!(s.cloud.stamps["preferences"].updated, 500);
    assert_eq!(
        s.accounts[0].token, "",
        "locked until the password is given"
    );
    assert_eq!(h.state().cloud.indicator(&s.cloud), Some(Indicator::Locked));
    // Applying is not a change made here.
    h.state_mut().notice_changes();
    assert!(h.state().cloud.dirty_since.is_none());

    run(
        &mut h,
        Command::DevStep(DevStep::SettingsSection("sync".into())),
    );
    h.get_by_label_contains("Sign out");
    h.get_by_label_contains("Ana Lima");
    h.get_by_label("Unlock");

    run(
        &mut h,
        Command::Cloud(CloudCmd::Unlock("wrong-pass".into())),
    );
    wait(&mut h, |h| h.state().cloud.derive.is_none());
    assert_eq!(h.state().settings.accounts[0].token, "");
    run(
        &mut h,
        Command::Cloud(CloudCmd::Unlock("hunter2-long".into())),
    );
    wait(&mut h, |h| h.state().cloud.derive.is_none());
    let s = &h.state().settings;
    assert_eq!(s.accounts[0].token, "ghp_from_laptop");
    assert!(s.cloud.key.is_some());
    assert_eq!(s.cloud.stamps["secrets"].updated, 400);
    assert_eq!(h.state().cloud.indicator(&s.cloud), None);

    run(&mut h, Command::Cloud(CloudCmd::SignOut));
    let s = &h.state().settings;
    assert!(!s.cloud.signed_in() && s.cloud.key.is_none() && s.cloud.stamps.is_empty());
    // The settings themselves stay.
    assert_eq!(s.accounts[0].token, "ghp_from_laptop");
}

fn wait(h: &mut Harness<'_, SpiderApp>, cond: impl Fn(&Harness<'_, SpiderApp>) -> bool) {
    for _ in 0..500 {
        h.step();
        if cond(h) {
            frames(h);
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out");
}

#[test]
fn signed_out_section_explains_the_setup() {
    let dir = repo();
    let mut h = harness(dir.path());
    run(
        &mut h,
        Command::DevStep(DevStep::SettingsSection("sync".into())),
    );
    h.get_by_label(&format!(
        "{}  Sign in with Google",
        crate::icons::USER_CIRCLE
    ));
    h.get_by_label("Advanced").click();
    frames(&mut h);
    h.get_by_label("Client ID");
}
