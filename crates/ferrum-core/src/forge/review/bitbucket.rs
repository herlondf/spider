//! Bitbucket Cloud pull requests, and build statuses on Bitbucket Server.

use serde_json::{Value, json};

use super::super::bitbucket::{auth, first_of, values};
use super::super::http::{self, iso_time, str_at, unexpected};
use super::*;

fn pr_url(base: &str, repo: &HostedRepo, number: u64) -> String {
    format!("{base}/repositories/{}/pullrequests/{number}", repo.path)
}

fn user(v: &Value) -> String {
    first_of(v, &["/nickname", "/display_name", "/username"])
}

pub fn parse_detail(v: &Value) -> Option<PullDetail> {
    let state = match str_at(v, "/state").as_str() {
        "OPEN" => RequestState::Open,
        "MERGED" => RequestState::Merged,
        _ => RequestState::Closed,
    };
    let reviewers = v
        .get("participants")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|p| {
                    let approved = p.get("approved").and_then(Value::as_bool) == Some(true);
                    let state = match (approved, str_at(p, "/state").as_str()) {
                        (true, _) | (_, "approved") => ReviewerState::Approved,
                        (_, "changes_requested") => ReviewerState::ChangesRequested,
                        _ if str_at(p, "/role") == "REVIEWER" => ReviewerState::Pending,
                        _ => return None,
                    };
                    Some(Reviewer {
                        name: user(p.get("user")?),
                        state,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(PullDetail {
        number: v.get("id")?.as_u64()?,
        title: str_at(v, "/title"),
        body: str_at(v, "/description"),
        author: v.get("author").map(user).unwrap_or_default(),
        source_branch: str_at(v, "/source/branch/name"),
        target_branch: str_at(v, "/destination/branch/name"),
        url: str_at(v, "/links/html/href"),
        draft: v.get("draft").and_then(Value::as_bool).unwrap_or(false),
        state,
        head_sha: str_at(v, "/source/commit/hash"),
        base_sha: str_at(v, "/destination/commit/hash"),
        start_sha: String::new(),
        labels: Vec::new(),
        reviewers,
        created_at: str_at(v, "/created_on"),
        updated_at: str_at(v, "/updated_on"),
        mergeable: None,
        merge_methods: vec![MergeMethod::Merge, MergeMethod::Squash, MergeMethod::Rebase],
    })
}

pub fn detail(base: &str, repo: &HostedRepo, c: &Credentials, number: u64) -> Result<PullDetail> {
    let body = http::get(&pr_url(base, repo, number), &auth(c))?;
    parse_detail(&body).ok_or_else(unexpected)
}

pub fn files(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
) -> Result<Vec<ChangedFile>> {
    let text = http::get_text(&format!("{}/diff", pr_url(base, repo, number)), &auth(c))?;
    Ok(split_diff(&text))
}

/// Comments grouped into threads under their first comment.
pub fn parse_comments(list: &[Value]) -> Vec<Thread> {
    let id_of = |v: &Value| v.get("id").and_then(Value::as_u64);
    let parent_of = |v: &Value| v.pointer("/parent/id").and_then(Value::as_u64);
    let by_id: std::collections::HashMap<u64, &Value> =
        list.iter().filter_map(|v| Some((id_of(v)?, v))).collect();
    let root = |v: &Value| {
        // Follow parents up to the comment that started the thread.
        let mut id = id_of(v)?;
        let mut parent = parent_of(v);
        for _ in 0..100 {
            match parent.and_then(|p| by_id.get(&p)) {
                Some(p) => {
                    id = id_of(p)?;
                    parent = parent_of(p);
                }
                None => break,
            }
        }
        Some(id)
    };
    let mut out: Vec<Thread> = Vec::new();
    let mut sorted: Vec<&Value> = list.iter().collect();
    sorted.sort_by_key(|v| str_at(v, "/created_on"));
    for v in sorted {
        if v.get("deleted").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(root_id) = root(v) else { continue };
        let comment = Comment {
            id: id_of(v).map(|i| i.to_string()).unwrap_or_default(),
            author: v.get("user").map(user).unwrap_or_default(),
            body: str_at(v, "/content/raw"),
            created_at: str_at(v, "/created_on"),
            url: str_at(v, "/links/html/href"),
        };
        let key = root_id.to_string();
        if let Some(t) = out.iter_mut().find(|t| t.id == key) {
            t.comments.push(comment);
            continue;
        }
        let inline = v.get("inline");
        let to = inline.and_then(|i| i.get("to")).and_then(Value::as_u64);
        let from = inline.and_then(|i| i.get("from")).and_then(Value::as_u64);
        let resolved = !v.get("resolution").is_none_or(Value::is_null);
        out.push(Thread {
            id: key.clone(),
            reply_to: Some(key),
            path: inline.map(|i| str_at(i, "/path")).filter(|p| !p.is_empty()),
            line: to.or(from).map(|l| l as u32),
            old_side: to.is_none() && from.is_some(),
            comments: vec![comment],
            resolved: inline.is_some().then_some(resolved),
            outdated: false,
            verdict: None,
        });
    }
    out
}

pub fn threads(base: &str, repo: &HostedRepo, c: &Credentials, number: u64) -> Result<Vec<Thread>> {
    let mut url = format!("{}/comments?pagelen=100", pr_url(base, repo, number));
    let mut all = Vec::new();
    for _ in 0..10 {
        let body = http::get(&url, &auth(c))?;
        all.extend(values(&body)?.iter().cloned());
        match body.get("next").and_then(Value::as_str) {
            Some(next) if !next.is_empty() => url = next.to_owned(),
            _ => break,
        }
    }
    Ok(parse_comments(&all))
}

pub fn comment(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    body: &str,
    parent: Option<&str>,
) -> Result<()> {
    let mut payload = json!({"content": {"raw": body}});
    if let Some(p) = parent.and_then(|p| p.parse::<u64>().ok()) {
        payload["parent"] = json!({"id": p});
    }
    let url = format!("{}/comments", pr_url(base, repo, number));
    http::post(&url, &auth(c), &payload).map(drop)
}

pub fn set_resolved(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    id: &str,
    resolved: bool,
) -> Result<()> {
    let url = format!("{}/comments/{id}/resolve", pr_url(base, repo, number));
    if resolved {
        http::post(&url, &auth(c), &json!({})).map(drop)
    } else {
        http::delete(&url, &auth(c))
    }
}

pub fn inline_payload(d: &DraftComment) -> Value {
    let key = if d.old_side { "from" } else { "to" };
    json!({"content": {"raw": d.body}, "inline": {"path": d.path, key: d.line}})
}

pub fn review(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    event: ReviewEvent,
    body: &str,
    drafts: &[DraftComment],
) -> Result<()> {
    let url = pr_url(base, repo, number);
    for d in drafts {
        http::post(&format!("{url}/comments"), &auth(c), &inline_payload(d))?;
    }
    if !body.trim().is_empty() {
        comment(base, repo, c, number, body, None)?;
    }
    let verdict = match event {
        ReviewEvent::Approve => "approve",
        ReviewEvent::RequestChanges => "request-changes",
        ReviewEvent::Comment => return Ok(()),
    };
    http::post(&format!("{url}/{verdict}"), &auth(c), &json!({})).map(drop)
}

pub fn merge(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    method: MergeMethod,
) -> Result<()> {
    let strategy = match method {
        MergeMethod::Merge => "merge_commit",
        MergeMethod::Squash => "squash",
        MergeMethod::Rebase => "fast_forward",
    };
    let url = format!("{}/merge", pr_url(base, repo, number));
    http::post(&url, &auth(c), &json!({"merge_strategy": strategy})).map(drop)
}

pub fn decline(base: &str, repo: &HostedRepo, c: &Credentials, number: u64) -> Result<()> {
    let url = format!("{}/decline", pr_url(base, repo, number));
    http::post(&url, &auth(c), &json!({})).map(drop)
}

/// A build status (Cloud and Server use the same states).
pub fn build_status(v: &Value) -> Check {
    let state = match str_at(v, "/state").as_str() {
        "SUCCESSFUL" => CheckState::Success,
        "FAILED" => CheckState::Failure,
        "INPROGRESS" => CheckState::Pending,
        _ => CheckState::Skipped,
    };
    let time = |key: &str| {
        let s = str_at(v, &format!("/{key}"));
        if !s.is_empty() {
            return s;
        }
        // Server: milliseconds.
        v.get(key)
            .and_then(Value::as_i64)
            .map(|ms| iso_time(ms / 1000))
            .unwrap_or_default()
    };
    let name = first_of(v, &["/name", "/key"]);
    Check {
        name,
        state,
        description: str_at(v, "/description"),
        url: str_at(v, "/url"),
        started_at: {
            let s = time("created_on");
            if s.is_empty() { time("dateAdded") } else { s }
        },
        completed_at: if state == CheckState::Pending {
            String::new()
        } else {
            time("updated_on")
        },
        run: None,
    }
}

pub fn checks(base: &str, repo: &HostedRepo, c: &Credentials, sha: &str) -> Result<Vec<Check>> {
    let url = format!(
        "{base}/repositories/{}/commit/{sha}/statuses?pagelen=100",
        repo.path
    );
    let body = http::get(&url, &auth(c))?;
    Ok(values(&body)?.iter().map(build_status).collect())
}

/// Bitbucket Server keeps build statuses in its own REST module.
pub fn server_checks(base: &str, c: &Credentials, sha: &str) -> Result<Vec<Check>> {
    let root = base.strip_suffix("/rest/api/1.0").unwrap_or(base);
    let url = format!("{root}/rest/build-status/1.0/commits/{sha}?limit=100");
    let body = http::get(&url, &auth(c))?;
    Ok(values(&body)?.iter().map(build_status).collect())
}
