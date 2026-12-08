use serde_json::{Value, json};

use super::super::mock;
use super::*;

fn repo(kind: ForgeKind, host: &str, path: &str) -> HostedRepo {
    HostedRepo {
        kind,
        host: host.into(),
        path: path.into(),
    }
}

fn creds() -> Credentials {
    Credentials::token("tok")
}

fn check(state: CheckState) -> Check {
    Check {
        name: "ci".into(),
        state,
        description: String::new(),
        url: String::new(),
        started_at: String::new(),
        completed_at: String::new(),
        run: None,
    }
}

#[test]
fn sums_up_checks() {
    use CheckState::*;
    assert_eq!(summarize(&[]), None);
    assert_eq!(summarize(&[check(Skipped), check(Success)]), Some(Success));
    assert_eq!(summarize(&[check(Success), check(Pending)]), Some(Pending));
    assert_eq!(
        summarize(&[check(Pending), check(Failure), check(Success)]),
        Some(Failure)
    );
    assert_eq!(summarize(&[check(Skipped)]), Some(Skipped));
}

#[test]
fn maps_check_states() {
    let run = |status: &str, conclusion: Value| {
        github::check_run(&json!({
            "name": "build", "status": status, "conclusion": conclusion,
            "details_url": "https://github.com/a/b/actions/runs/9/job/1",
        }))
    };
    assert_eq!(run("in_progress", Value::Null).state, CheckState::Pending);
    assert_eq!(run("queued", Value::Null).state, CheckState::Pending);
    assert_eq!(
        run("completed", json!("success")).state,
        CheckState::Success
    );
    assert_eq!(
        run("completed", json!("timed_out")).state,
        CheckState::Failure
    );
    assert_eq!(
        run("completed", json!("skipped")).state,
        CheckState::Skipped
    );
    assert_eq!(
        run("completed", json!("cancelled")).state,
        CheckState::Skipped
    );
    assert_eq!(run("completed", json!("failure")).run, Some(9));

    let status = |s: &str| github::commit_status(&json!({"context": "ci/x", "state": s})).state;
    assert_eq!(status("error"), CheckState::Failure);
    assert_eq!(status("pending"), CheckState::Pending);
    // Gitea names the field `status`.
    let gitea = github::commit_status(&json!({"context": "drone", "status": "success"}));
    assert_eq!(
        (gitea.name.as_str(), gitea.state),
        ("drone", CheckState::Success)
    );

    let job = |s: &str, allowed: bool| {
        gitlab::job(
            &json!({"name": "test", "stage": "verify", "status": s, "allow_failure": allowed}),
            5,
        )
    };
    assert_eq!(job("running", false).state, CheckState::Pending);
    assert_eq!(job("failed", false).state, CheckState::Failure);
    assert_eq!(job("failed", true).state, CheckState::Skipped);
    assert_eq!(job("manual", false).state, CheckState::Skipped);
    assert_eq!(job("success", false).name, "verify / test");
    assert_eq!(job("success", false).run, Some(5));

    let bb =
        |s: &str| bitbucket::build_status(&json!({"key": "k", "name": "Pipeline", "state": s}));
    assert_eq!(bb("SUCCESSFUL").state, CheckState::Success);
    assert_eq!(bb("INPROGRESS").state, CheckState::Pending);
    assert_eq!(bb("STOPPED").state, CheckState::Skipped);
    let server = bitbucket::build_status(
        &json!({"key": "k", "state": "FAILED", "dateAdded": 1_700_000_000_000_i64}),
    );
    assert_eq!(
        (
            server.name.as_str(),
            server.state,
            server.started_at.as_str()
        ),
        ("k", CheckState::Failure, "2023-11-14T22:13:20Z")
    );

    let az =
        azure::status(&json!({"state": "failed", "context": {"name": "build", "genre": "ci"}}));
    assert_eq!(
        (az.name.as_str(), az.state),
        ("ci/build", CheckState::Failure)
    );
}

#[test]
fn github_detail_and_reviews() {
    let pr = github::parse_detail(&json!({
        "number": 4, "title": "T", "body": "**hi**", "user": {"login": "ana"},
        "head": {"ref": "f", "sha": "h1"}, "base": {"ref": "main", "sha": "b1"},
        "state": "closed", "merged_at": "2026-01-01T00:00:00Z",
        "labels": [{"name": "bug"}], "mergeable": null,
    }))
    .unwrap();
    assert_eq!(pr.state, RequestState::Merged);
    assert_eq!((pr.head_sha.as_str(), pr.base_sha.as_str()), ("h1", "b1"));
    assert_eq!(pr.labels, vec!["bug"]);
    assert_eq!(pr.mergeable, None);

    let reviews = [
        json!({"user": {"login": "bo"}, "state": "CHANGES_REQUESTED"}),
        json!({"user": {"login": "bo"}, "state": "COMMENTED"}),
        json!({"user": {"login": "cy"}, "state": "APPROVED"}),
        json!({"user": {"login": "cy"}, "state": "DISMISSED"}),
        json!({"user": {"login": "di"}, "state": "APPROVED"}),
    ];
    let list = github::reviewers(&reviews, &[json!({"login": "di"}), json!({"login": "ed"})]);
    let get = |n: &str| list.iter().find(|r| r.name == n).map(|r| r.state);
    assert_eq!(get("bo"), Some(ReviewerState::ChangesRequested));
    assert_eq!(get("cy"), Some(ReviewerState::Dismissed));
    // Asked again after approving: pending.
    assert_eq!(get("di"), Some(ReviewerState::Pending));
    assert_eq!(get("ed"), Some(ReviewerState::Pending));

    let methods = github::merge_methods(&json!({"allow_merge_commit": false}));
    assert_eq!(methods, vec![MergeMethod::Squash, MergeMethod::Rebase]);
}

#[test]
fn github_threads_from_graphql() {
    let data = json!({"data": {"repository": {"pullRequest": {
        "reviewThreads": {"nodes": [{
            "id": "PRRT_1", "isResolved": false, "isOutdated": true, "path": "src/a.rs",
            "line": null, "originalLine": 12, "diffSide": "RIGHT",
            "comments": {"nodes": [
                {"databaseId": 101, "author": {"login": "bo"}, "body": "why?", "createdAt": "2026-01-02T00:00:00Z", "url": "u"},
                {"databaseId": 102, "author": {"login": "ana"}, "body": "because", "createdAt": "2026-01-03T00:00:00Z", "url": "u"}
            ]}
        }]},
        "comments": {"nodes": [{"databaseId": 7, "author": {"login": "cy"}, "body": "LGTM", "createdAt": "2026-01-01T00:00:00Z", "url": "u"}]},
        "reviews": {"nodes": [
            {"databaseId": 8, "author": {"login": "cy"}, "body": "", "state": "APPROVED", "submittedAt": "2026-01-04T00:00:00Z", "url": "u"},
            {"databaseId": 9, "author": {"login": "cy"}, "body": "", "state": "COMMENTED", "submittedAt": "2026-01-04T00:00:00Z", "url": "u"}
        ]}
    }}}});
    let threads = github::parse_threads(&data);
    assert_eq!(threads.len(), 3);
    let t = &threads[0];
    assert_eq!(t.path.as_deref(), Some("src/a.rs"));
    assert_eq!((t.line, t.old_side, t.outdated), (Some(12), false, true));
    assert_eq!(t.resolved, Some(false));
    assert_eq!(t.reply_to.as_deref(), Some("101"));
    assert_eq!(t.comments.len(), 2);
    assert_eq!(threads[1].comments[0].body, "LGTM");
    assert_eq!(threads[2].verdict, Some(ReviewerState::Approved));
}

#[test]
fn github_review_requests() {
    let m = mock::serve(|method, path| {
        let body = match (method, path) {
            ("GET", "/api/v3/repos/a/b/pulls/3") => json!({
                "number": 3, "title": "T", "state": "open", "user": {"login": "ana"},
                "head": {"ref": "f", "sha": "abc"}, "base": {"ref": "main", "sha": "def"},
                "requested_reviewers": [{"login": "bo"}],
            }),
            ("GET", "/api/v3/repos/a/b/pulls/3/reviews?per_page=100") => json!([]),
            ("GET", "/api/v3/repos/a/b") => json!({"allow_rebase_merge": false}),
            ("GET", p) if p.starts_with("/api/v3/repos/a/b/pulls/3/files") => json!([
                {"filename": "a.txt", "status": "modified", "additions": 1, "deletions": 1,
                 "patch": "@@ -1 +1 @@\n-old\n+new"},
                {"filename": "img.png", "status": "added", "additions": 0, "deletions": 0},
            ]),
            ("GET", "/api/v3/repos/a/b/commits/abc/check-runs?per_page=100") => json!({
                "check_runs": [{"name": "build", "status": "completed", "conclusion": "failure",
                    "details_url": "https://github.com/a/b/actions/runs/77/job/1"}]
            }),
            ("GET", "/api/v3/repos/a/b/commits/abc/status") => json!({
                "statuses": [{"context": "deploy", "state": "pending"}]
            }),
            _ => json!({}),
        };
        (200, Vec::new(), body.to_string())
    });
    let r = repo(ForgeKind::GitHub, &m.base, "a/b");
    let pr = pull_detail(&r, &creds(), 3).unwrap();
    assert_eq!(pr.reviewers[0].state, ReviewerState::Pending);
    assert_eq!(
        pr.merge_methods,
        vec![MergeMethod::Merge, MergeMethod::Squash]
    );

    let files = changed_files(&r, &creds(), &pr).unwrap();
    assert_eq!(files.len(), 2);
    let diff = files[0].diff();
    assert_eq!((diff.path.as_str(), diff.hunks.len()), ("a.txt", 1));
    assert_eq!((diff.additions, diff.deletions), (1, 1));
    let png = files[1].diff();
    assert!(png.binary && png.hunks.is_empty());
    assert_eq!(png.kind, ChangeKind::Added);

    let list = checks(&r, &creds(), "abc").unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(summarize(&list), Some(CheckState::Failure));
    assert_eq!(rerun_failed(&r, &creds(), &list).unwrap(), 1);
    let got = m.last();
    assert_eq!(
        (got.method.as_str(), got.path.as_str()),
        (
            "POST",
            "/api/v3/repos/a/b/actions/runs/77/rerun-failed-jobs"
        )
    );

    let draft = DraftComment {
        path: "a.txt".into(),
        line: 1,
        old_side: true,
        body: "hm".into(),
    };
    submit_review(
        &r,
        &creds(),
        &pr,
        ReviewEvent::RequestChanges,
        "fix",
        &[draft],
    )
    .unwrap();
    let got = m.last();
    assert_eq!(got.path, "/api/v3/repos/a/b/pulls/3/reviews");
    let sent: Value = serde_json::from_str(&got.body).unwrap();
    assert_eq!(sent["event"], "REQUEST_CHANGES");
    assert_eq!(sent["commit_id"], "abc");
    assert_eq!(sent["comments"][0]["side"], "LEFT");
    assert_eq!(sent["comments"][0]["line"], 1);

    merge(&r, &creds(), &pr, MergeMethod::Squash).unwrap();
    let got = m.last();
    assert_eq!(
        (got.method.as_str(), got.path.as_str()),
        ("PUT", "/api/v3/repos/a/b/pulls/3/merge")
    );
    assert!(got.body.contains("\"squash\""));

    set_open(&r, &creds(), 3, false).unwrap();
    let got = m.last();
    assert_eq!(got.method, "PATCH");
    assert!(got.body.contains("closed"));

    add_comment(&r, &creds(), 3, "hello").unwrap();
    assert_eq!(m.last().path, "/api/v3/repos/a/b/issues/3/comments");

    let thread = Thread {
        id: "PRRT_1".into(),
        reply_to: Some("101".into()),
        path: Some("a.txt".into()),
        line: Some(1),
        old_side: false,
        comments: Vec::new(),
        resolved: Some(false),
        outdated: false,
        verdict: None,
    };
    reply(&r, &creds(), 3, &thread, "ok").unwrap();
    assert_eq!(
        m.last().path,
        "/api/v3/repos/a/b/pulls/3/comments/101/replies"
    );
    set_resolved(&r, &creds(), 3, &thread, true).unwrap();
    let got = m.last();
    assert_eq!(got.path, "/api/graphql");
    assert!(got.body.contains("resolveReviewThread") && got.body.contains("PRRT_1"));
}

#[test]
fn graphql_errors_are_reported() {
    let m = mock::serve(|_, _| {
        (
            200,
            Vec::new(),
            json!({"errors": [{"message": "no access"}]}).to_string(),
        )
    });
    let r = repo(ForgeKind::GitHub, &m.base, "a/b");
    let pr = github::parse_detail(&json!({"number": 1})).unwrap();
    let err = threads(&r, &creds(), &pr).unwrap_err().to_string();
    assert!(err.contains("no access"), "{err}");
}

#[test]
fn gitlab_merge_requests() {
    let pr_json = json!({
        "iid": 5, "title": "T", "description": "d", "state": "opened",
        "author": {"username": "ana"}, "source_branch": "f", "target_branch": "main",
        "labels": ["ui"], "reviewers": [{"username": "bo"}, {"username": "cy"}],
        "detailed_merge_status": "mergeable", "sha": "h",
        "diff_refs": {"base_sha": "b", "start_sha": "s", "head_sha": "h"},
    });
    let mut pr = gitlab::parse_detail(&pr_json).unwrap();
    gitlab::apply_approvals(
        &mut pr,
        &json!({"approved_by": [{"user": {"username": "cy"}}]}),
    );
    assert_eq!(pr.mergeable, Some(true));
    assert_eq!(pr.reviewers[0].state, ReviewerState::Pending);
    assert_eq!(pr.reviewers[1].state, ReviewerState::Approved);
    assert_eq!(pr.labels, vec!["ui"]);

    let files = gitlab::parse_diffs(&[json!({
        "old_path": "a", "new_path": "b", "renamed_file": true, "diff": "@@ -1 +1 @@\n-x\n+y\n"
    })]);
    assert_eq!(files[0].kind, ChangeKind::Renamed);
    assert_eq!(files[0].old_path.as_deref(), Some("a"));
    assert_eq!((files[0].additions, files[0].deletions), (1, 1));

    let threads = gitlab::parse_discussions(&[
        json!({"id": "d1", "notes": [{"id": 1, "system": true, "body": "added 1 commit"}]}),
        json!({"id": "d2", "notes": [
            {"id": 2, "body": "nit", "author": {"username": "bo"}, "resolvable": true, "resolved": true,
             "position": {"new_path": "b", "old_path": "a", "new_line": null, "old_line": 4}},
            {"id": 3, "body": "done", "author": {"username": "ana"}}
        ]}),
    ]);
    assert_eq!(threads.len(), 1);
    let t = &threads[0];
    assert_eq!(
        (t.line, t.old_side, t.resolved),
        (Some(4), true, Some(true))
    );
    assert_eq!(t.comments.len(), 2);
    assert_eq!(t.reply_to.as_deref(), Some("d2"));

    let pos = gitlab::position(
        &pr,
        &DraftComment {
            path: "b".into(),
            line: 9,
            old_side: false,
            body: "x".into(),
        },
    );
    assert_eq!(pos["position"]["new_line"], 9);
    assert_eq!(pos["position"]["start_sha"], "s");
    assert!(pos["position"].get("old_line").is_none());

    let m = mock::serve(|method, path| {
        let body = match (method, path) {
            ("GET", p) if p.contains("/pipelines?sha=h") => json!([{"id": 31}]),
            ("GET", p) if p.contains("/pipelines/31/jobs") => {
                json!([{"name": "lint", "stage": "test", "status": "failed"}])
            }
            _ => json!({}),
        };
        (200, Vec::new(), body.to_string())
    });
    let r = repo(ForgeKind::GitLab, &m.base, "g/r");
    let list = checks(&r, &creds(), "h").unwrap();
    assert_eq!(list[0].state, CheckState::Failure);
    rerun_failed(&r, &creds(), &list).unwrap();
    assert_eq!(m.last().path, "/api/v4/projects/g%2Fr/pipelines/31/retry");

    submit_review(&r, &creds(), &pr, ReviewEvent::Approve, "", &[]).unwrap();
    assert_eq!(
        m.last().path,
        "/api/v4/projects/g%2Fr/merge_requests/5/approve"
    );
    set_open(&r, &creds(), 5, false).unwrap();
    assert!(m.last().body.contains("close"));
}

#[test]
fn gitea_reviews() {
    let pr =
        github::parse_detail(&json!({"number": 2, "state": "open", "head": {"sha": "h"}})).unwrap();
    let drafts = [DraftComment {
        path: "x".into(),
        line: 3,
        old_side: false,
        body: "b".into(),
    }];
    let p = gitea::review_payload(&pr, ReviewEvent::Approve, "ok", &drafts);
    assert_eq!(p["event"], "APPROVED");
    assert_eq!(p["comments"][0]["new_position"], 3);

    let threads = gitea::line_threads(&[
        json!({"id": 1, "path": "x", "position": 3, "body": "a", "user": {"login": "bo"}}),
        json!({"id": 2, "path": "x", "position": 3, "body": "b", "user": {"login": "ana"}}),
        json!({"id": 3, "path": "x", "position": 0, "original_position": 7, "body": "c"}),
    ]);
    assert_eq!(threads.len(), 2);
    assert_eq!(threads[0].comments.len(), 2);
    assert_eq!((threads[1].line, threads[1].old_side), (Some(7), true));
}

#[test]
fn bitbucket_comments_and_detail() {
    let pr = bitbucket::parse_detail(&json!({
        "id": 9, "title": "T", "state": "OPEN", "author": {"nickname": "ana"},
        "source": {"branch": {"name": "f"}, "commit": {"hash": "abc123"}},
        "destination": {"branch": {"name": "main"}},
        "participants": [
            {"user": {"nickname": "bo"}, "role": "REVIEWER", "approved": true},
            {"user": {"nickname": "cy"}, "role": "REVIEWER", "approved": false, "state": "changes_requested"},
            {"user": {"nickname": "di"}, "role": "PARTICIPANT", "approved": false},
        ],
    }))
    .unwrap();
    assert_eq!(pr.reviewers.len(), 2);
    assert_eq!(pr.reviewers[1].state, ReviewerState::ChangesRequested);

    let threads = bitbucket::parse_comments(&[
        json!({"id": 1, "content": {"raw": "root"}, "created_on": "1", "inline": {"path": "a", "to": 5}}),
        json!({"id": 2, "content": {"raw": "reply"}, "created_on": "2", "parent": {"id": 1}}),
        json!({"id": 3, "content": {"raw": "deeper"}, "created_on": "3", "parent": {"id": 2}}),
        json!({"id": 4, "content": {"raw": "general"}, "created_on": "4"}),
        json!({"id": 5, "content": {"raw": "gone"}, "created_on": "5", "deleted": true}),
    ]);
    assert_eq!(threads.len(), 2);
    assert_eq!(threads[0].comments.len(), 3);
    assert_eq!(
        (threads[0].line, threads[0].resolved),
        (Some(5), Some(false))
    );
    assert_eq!(threads[1].path, None);

    let p = bitbucket::inline_payload(&DraftComment {
        path: "a".into(),
        line: 2,
        old_side: true,
        body: "x".into(),
    });
    assert_eq!(p["inline"]["from"], 2);
}

#[test]
fn azure_threads() {
    let threads = azure::parse_threads(&[
        json!({"id": 1, "status": "active", "threadContext": {"filePath": "/src/a.cs", "rightFileStart": {"line": 3}},
               "comments": [{"id": 1, "content": "hm", "author": {"displayName": "Bo"}, "commentType": "text"}]}),
        json!({"id": 2, "status": "fixed", "threadContext": null,
               "comments": [{"id": 1, "content": "ok", "author": {"displayName": "Ana"}, "commentType": "text"}]}),
        json!({"id": 3, "comments": [{"id": 1, "content": "Policy", "commentType": "system"}]}),
    ]);
    assert_eq!(threads.len(), 2);
    assert_eq!(threads[0].path.as_deref(), Some("src/a.cs"));
    assert_eq!(threads[0].resolved, Some(false));
    assert_eq!(threads[1].resolved, Some(true));
    assert_eq!(threads[1].path, None);
}

#[test]
fn splits_raw_diffs() {
    let text = "diff --git a/a.txt b/a.txt\nindex 1..2 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n x\n-y\n+z\n\
diff --git a/new file.md b/new file.md\nnew file mode 100644\n--- /dev/null\n+++ b/new file.md\n@@ -0,0 +1 @@\n+hi\n\
diff --git a/old.rs b/new.rs\nsimilarity index 90%\nrename from old.rs\nrename to new.rs\n\
diff --git a/bin.png b/bin.png\nBinary files a/bin.png and b/bin.png differ\n";
    let files = split_diff(text);
    assert_eq!(files.len(), 4);
    assert_eq!((files[0].additions, files[0].deletions), (1, 1));
    assert_eq!(files[1].path, "new file.md");
    assert_eq!(files[1].kind, ChangeKind::Added);
    assert_eq!(files[2].kind, ChangeKind::Renamed);
    assert_eq!(files[2].old_path.as_deref(), Some("old.rs"));
    assert_eq!(files[2].path, "new.rs");
    assert!(files[3].patch.is_empty());
    let d = files[0].diff();
    assert_eq!(d.hunks[0].lines.len(), 3);
}

#[test]
fn bitbucket_server_is_checks_only() {
    let caps = capabilities(ForgeKind::BitbucketServer);
    assert!(caps.checks && !caps.detail && !caps.merge);
    let r = repo(ForgeKind::BitbucketServer, "bb.corp", "P/r");
    assert!(pull_detail(&r, &creds(), 1).is_err());
    assert!(capabilities(ForgeKind::GitHub).rerun);
    assert!(!capabilities(ForgeKind::Gitea).resolve);
}
