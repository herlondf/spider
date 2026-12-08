//! UI tests of reviewing a pull request and its CI checks. A local HTTP
//! server stands in for GitHub Enterprise; nothing reaches the internet.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};
use spider_core::forge::ForgeKind;

use crate::app::SpiderApp;
use crate::command::Command;
use crate::settings::ForgeAccount;
use crate::tab::View;
use crate::ui_tests::{frames, git, harness, repo, settle};

/// Requests received: (method, path, body).
type Log = Arc<Mutex<Vec<(String, String, String)>>>;

/// The answer of the fake GitHub API for a request.
fn route(method: &str, path: &str) -> Value {
    let pr = "/api/v3/repos/acme/app/pulls/7";
    match (method, path) {
        ("GET", "/api/v3/repos/acme/app/pulls?state=open&per_page=100") => json!([{
            "number": 7, "title": "Add graph", "user": {"login": "bo"},
            "head": {"ref": "feature", "sha": "abc"}, "base": {"ref": "main"},
            "html_url": "u", "updated_at": "2026-01-01T00:00:00Z"
        }]),
        ("GET", p) if p == pr => json!({
            "number": 7, "title": "Add graph", "body": "Draws the **graph**.",
            "state": "open", "user": {"login": "bo"},
            "head": {"ref": "feature", "sha": "abc"}, "base": {"ref": "main", "sha": "def"},
            "labels": [{"name": "ui"}], "requested_reviewers": [{"login": "ana"}],
            "html_url": "u", "updated_at": "2026-01-01T00:00:00Z"
        }),
        ("GET", p) if p.starts_with(&format!("{pr}/reviews")) => json!([]),
        ("GET", p) if p.starts_with(&format!("{pr}/files")) => json!([{
            "filename": "a.txt", "status": "modified", "additions": 1, "deletions": 0,
            "patch": "@@ -1 +1,2 @@\n one\n+two"
        }]),
        ("GET", "/api/v3/repos/acme/app") => json!({}),
        ("POST", "/api/graphql") => json!({"data": {"repository": {"pullRequest": {
            "reviewThreads": {"nodes": [{
                "id": "T1", "isResolved": false, "isOutdated": false, "path": "a.txt",
                "line": 2, "diffSide": "RIGHT",
                "comments": {"nodes": [{"databaseId": 11, "author": {"login": "ana"},
                    "body": "Why two?", "createdAt": "2026-01-02T00:00:00Z", "url": ""}]}
            }]},
            "comments": {"nodes": []},
            "reviews": {"nodes": []}
        }}}}),
        ("GET", p) if p.starts_with("/api/v3/repos/acme/app/commits/abc/check-runs") => json!({
            "check_runs": [{"name": "build", "status": "completed", "conclusion": "failure",
                "details_url": "https://ghe/acme/app/actions/runs/5/job/1",
                "started_at": "2026-01-01T10:00:00Z", "completed_at": "2026-01-01T10:01:00Z"}]
        }),
        ("GET", "/api/v3/repos/acme/app/commits/abc/status") => json!({"statuses": []}),
        _ => json!({}),
    }
}

fn serve() -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let log: Log = Arc::default();
    let seen = log.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            let mut parts = line.split_whitespace();
            let (method, path) = (
                parts.next().unwrap_or("").to_owned(),
                parts.next().unwrap_or("").to_owned(),
            );
            let mut len = 0;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; len];
            let _ = reader.read_exact(&mut body);
            let reply = route(&method, &path).to_string();
            seen.lock()
                .unwrap()
                .push((method, path, String::from_utf8_lossy(&body).into_owned()));
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (base, log)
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

fn has(h: &Harness<'_, SpiderApp>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn posted(log: &Log, path: &str) -> Option<String> {
    log.lock()
        .unwrap()
        .iter()
        .find(|r| r.0 == "POST" && r.1 == path)
        .map(|r| r.2.clone())
}

#[test]
fn reviews_a_pull_request_and_shows_checks() {
    let (base, log) = serve();
    let dir = repo();
    let mut h = harness(dir.path());
    frames(&mut h);
    git(
        dir.path(),
        &["remote", "add", "origin", &format!("{base}/acme/app.git")],
    );
    {
        let app = h.state_mut();
        app.settings.accounts.push(ForgeAccount {
            kind: ForgeKind::GitHub,
            host: base.clone(),
            username: "ana".into(),
            token: "tok".into(),
            user: String::new(),
            notifications: false,
        });
        crate::hosted::sync_registry(&app.settings);
        let t = &mut app.tabs[0];
        t.remotes = t.repo.remotes().unwrap();
        t.hosted = crate::hosted::hosted_for(t);
    }
    // The list loads as a job: wait for the opening refresh first.
    settle(&mut h);
    let ctx = h.ctx.clone();
    h.state_mut()
        .handle(Command::SetView(View::PullRequests), &ctx);
    // Rows are painted, not labels: look at the state.
    wait(&mut h, |h| {
        h.state().tabs[0]
            .prs
            .list
            .as_ref()
            .is_some_and(|l| l.len() == 1)
    });
    // The list asks for the checks of each request.
    wait(&mut h, |h| {
        h.state().tabs[0].prs.checks.states.get(&7)
            == Some(&spider_core::forge::review::CheckState::Failure)
    });

    // Open the review: description, reviewers and the thread on a line.
    {
        let t = &mut h.state_mut().tabs[0];
        let pr = t.prs.list.as_ref().unwrap()[0].clone();
        crate::ui::pr_review::open(t, &pr);
    }
    wait(&mut h, |h| has(h, "Why two?"));
    assert!(has(&h, "bo wants to merge feature into main"));
    assert!(has(&h, "a.txt:2"));

    // Files and checks are loaded after the request.
    wait(&mut h, |h| {
        h.state().tabs[0]
            .prs
            .detail
            .as_ref()
            .is_some_and(|d| d.files.is_some() && d.checks.is_some())
    });
    h.get_by_label_contains("Files changed (1)").click();
    frames(&mut h);
    h.get_by_label_contains("Checks (1)").click();
    frames(&mut h);
    assert!(has(&h, "Checks failed: 1 failed"));
    h.get_by_label_contains("Re-run failed").click();
    wait(&mut h, |_| {
        posted(
            &log,
            "/api/v3/repos/acme/app/actions/runs/5/rerun-failed-jobs",
        )
        .is_some()
    });

    // Approve with a summary.
    h.get_by_label_contains("Conversation (1)").click();
    frames(&mut h);
    h.get_by(|n| n.placeholder() == Some("Review summary (optional)"))
        .focus();
    frames(&mut h);
    h.get_by(|n| n.placeholder() == Some("Review summary (optional)"))
        .type_text("Looks good");
    frames(&mut h);
    h.get_by_label_contains("Approve").click();
    wait(&mut h, |_| {
        posted(&log, "/api/v3/repos/acme/app/pulls/7/reviews").is_some()
    });
    let sent: Value =
        serde_json::from_str(&posted(&log, "/api/v3/repos/acme/app/pulls/7/reviews").unwrap())
            .unwrap();
    assert_eq!(sent["event"], "APPROVE");
    assert_eq!(sent["body"], "Looks good");
    assert_eq!(sent["commit_id"], "abc");
    // The summary is cleared once sent.
    wait(&mut h, |h| {
        h.state().tabs[0]
            .prs
            .detail
            .as_ref()
            .is_some_and(|d| !d.busy())
    });

    // Back to the list.
    h.get_by_label_contains("All pull requests").click();
    frames(&mut h);
    assert!(h.state().tabs[0].prs.detail.is_none());
}
