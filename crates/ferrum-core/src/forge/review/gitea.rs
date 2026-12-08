//! Gitea and Forgejo: close to GitHub's REST API, without review threads
//! that can be answered or resolved through the API.

use serde_json::{Value, json};

use super::super::gitea::auth;
use super::super::http::{self, str_at, unexpected};
use super::*;

fn repo_url(base: &str, repo: &HostedRepo) -> String {
    format!("{base}/repos/{}", repo.path)
}

fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[][..], |a| a.as_slice())
}

fn reviewer_state(s: &str) -> Option<ReviewerState> {
    Some(match s {
        "APPROVED" => ReviewerState::Approved,
        "REQUEST_CHANGES" => ReviewerState::ChangesRequested,
        "COMMENT" => ReviewerState::Commented,
        "REQUEST_REVIEW" => ReviewerState::Pending,
        _ => return None,
    })
}

pub fn detail(base: &str, repo: &HostedRepo, c: &Credentials, number: u64) -> Result<PullDetail> {
    let url = format!("{}/pulls/{number}", repo_url(base, repo));
    let body = http::get(&url, &auth(c))?;
    let mut pr = super::github::parse_detail(&body).ok_or_else(unexpected)?;
    let reviews = http::get(&format!("{url}/reviews"), &auth(c)).unwrap_or(Value::Null);
    let mut reviewers: Vec<Reviewer> = Vec::new();
    for r in array(&reviews) {
        let name = str_at(r, "/user/login");
        let Some(state) = reviewer_state(&str_at(r, "/state")) else {
            continue;
        };
        if name.is_empty()
            || (state == ReviewerState::Commented && reviewers.iter().any(|x| x.name == name))
        {
            continue;
        }
        reviewers.retain(|x| x.name != name);
        reviewers.push(Reviewer { name, state });
    }
    for r in array(body.get("requested_reviewers").unwrap_or(&Value::Null)) {
        let name = str_at(r, "/login");
        if !name.is_empty() && !reviewers.iter().any(|x| x.name == name) {
            reviewers.push(Reviewer {
                name,
                state: ReviewerState::Pending,
            });
        }
    }
    pr.reviewers = reviewers;
    if let Ok(r) = http::get(&repo_url(base, repo), &auth(c)) {
        let allowed = |k: &str| r.get(k).and_then(Value::as_bool).unwrap_or(true);
        let methods: Vec<MergeMethod> = [
            ("allow_merge_commits", MergeMethod::Merge),
            ("allow_squash_merge", MergeMethod::Squash),
            ("allow_rebase", MergeMethod::Rebase),
        ]
        .into_iter()
        .filter(|(k, _)| allowed(k))
        .map(|(_, m)| m)
        .collect();
        if !methods.is_empty() {
            pr.merge_methods = methods;
        }
    }
    Ok(pr)
}

pub fn files(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
) -> Result<Vec<ChangedFile>> {
    let text = http::get_text(
        &format!("{}/pulls/{number}.diff", repo_url(base, repo)),
        &auth(c),
    )?;
    Ok(split_diff(&text))
}

fn comment(v: &Value) -> Comment {
    Comment {
        id: v
            .get("id")
            .and_then(Value::as_u64)
            .map(|i| i.to_string())
            .unwrap_or_default(),
        author: str_at(v, "/user/login"),
        body: str_at(v, "/body"),
        created_at: {
            let c = str_at(v, "/created_at");
            if c.is_empty() {
                str_at(v, "/submitted_at")
            } else {
                c
            }
        },
        url: str_at(v, "/html_url"),
    }
}

/// Review comments on lines, one thread per file and line.
pub fn line_threads(list: &[Value]) -> Vec<Thread> {
    let mut out: Vec<Thread> = Vec::new();
    for v in list {
        let path = str_at(v, "/path");
        let new = v.get("position").and_then(Value::as_u64).filter(|l| *l > 0);
        let old = v
            .get("original_position")
            .and_then(Value::as_u64)
            .filter(|l| *l > 0);
        let (line, old_side) = match (new, old) {
            (Some(l), _) => (Some(l as u32), false),
            (None, Some(l)) => (Some(l as u32), true),
            _ => (None, false),
        };
        let c = comment(v);
        match out
            .iter_mut()
            .find(|t| t.path.as_deref() == Some(&path) && t.line == line && t.old_side == old_side)
        {
            Some(t) => t.comments.push(c),
            None => out.push(Thread {
                id: c.id.clone(),
                reply_to: None,
                path: Some(path),
                line,
                old_side,
                comments: vec![c],
                resolved: None,
                outdated: false,
                verdict: None,
            }),
        }
    }
    out
}

pub fn threads(base: &str, repo: &HostedRepo, c: &Credentials, number: u64) -> Result<Vec<Thread>> {
    let url = repo_url(base, repo);
    let general = http::get(&format!("{url}/issues/{number}/comments"), &auth(c))?;
    let mut out: Vec<Thread> = array(&general)
        .iter()
        .map(|v| Thread {
            id: str_at(v, "/id"),
            reply_to: None,
            path: None,
            line: None,
            old_side: false,
            comments: vec![comment(v)],
            resolved: None,
            outdated: false,
            verdict: None,
        })
        .collect();
    let reviews = http::get(&format!("{url}/pulls/{number}/reviews"), &auth(c))?;
    let mut line_comments = Vec::new();
    for r in array(&reviews) {
        let verdict = reviewer_state(&str_at(r, "/state"));
        let c0 = comment(r);
        if !c0.body.trim().is_empty()
            || matches!(
                verdict,
                Some(ReviewerState::Approved | ReviewerState::ChangesRequested)
            )
        {
            out.push(Thread {
                id: c0.id.clone(),
                reply_to: None,
                path: None,
                line: None,
                old_side: false,
                comments: vec![c0],
                resolved: None,
                outdated: false,
                verdict,
            });
        }
        let count = r.get("comments_count").and_then(Value::as_u64).unwrap_or(0);
        if let Some(id) = r.get("id").and_then(Value::as_u64)
            && count > 0
        {
            let list = http::get(
                &format!("{url}/pulls/{number}/reviews/{id}/comments"),
                &auth(c),
            )?;
            line_comments.extend(array(&list).iter().cloned());
        }
    }
    out.extend(line_threads(&line_comments));
    Ok(out)
}

pub fn review_payload(
    pr: &PullDetail,
    event: ReviewEvent,
    body: &str,
    drafts: &[DraftComment],
) -> Value {
    let event = match event {
        ReviewEvent::Comment => "COMMENT",
        ReviewEvent::Approve => "APPROVED",
        ReviewEvent::RequestChanges => "REQUEST_CHANGES",
    };
    let comments: Vec<Value> = drafts
        .iter()
        .map(|d| {
            let key = if d.old_side {
                "old_position"
            } else {
                "new_position"
            };
            json!({"path": d.path, "body": d.body, key: d.line})
        })
        .collect();
    json!({"event": event, "body": body, "commit_id": pr.head_sha, "comments": comments})
}

pub fn review(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    pr: &PullDetail,
    event: ReviewEvent,
    body: &str,
    drafts: &[DraftComment],
) -> Result<()> {
    let url = format!("{}/pulls/{}/reviews", repo_url(base, repo), pr.number);
    http::post(&url, &auth(c), &review_payload(pr, event, body, drafts)).map(drop)
}

pub fn merge(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    method: MergeMethod,
) -> Result<()> {
    let how = match method {
        MergeMethod::Merge => "merge",
        MergeMethod::Squash => "squash",
        MergeMethod::Rebase => "rebase",
    };
    let url = format!("{}/pulls/{number}/merge", repo_url(base, repo));
    http::post(&url, &auth(c), &json!({"Do": how})).map(drop)
}

pub fn checks(base: &str, repo: &HostedRepo, c: &Credentials, sha: &str) -> Result<Vec<Check>> {
    let body = http::get(
        &format!("{}/commits/{sha}/status", repo_url(base, repo)),
        &auth(c),
    )?;
    Ok(array(body.get("statuses").unwrap_or(&Value::Null))
        .iter()
        .map(super::github::commit_status)
        .collect())
}
