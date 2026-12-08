//! Azure DevOps pull requests: threads, votes, completion and statuses.
//! The REST API has no patches of the changed files, so the files tab
//! points to the website.

use serde_json::{Value, json};

use super::super::azure::{auth, branch, organization, repo_api, values};
use super::super::http::{self, str_at, unexpected};
use super::*;

const VERSION: &str = "api-version=7.0";

fn pr_url(base: &str, repo: &HostedRepo, number: u64) -> Result<String> {
    Ok(format!("{}/pullrequests/{number}", repo_api(base, repo)?))
}

fn vote_state(vote: i64) -> ReviewerState {
    match vote {
        v if v >= 5 => ReviewerState::Approved,
        v if v <= -5 => ReviewerState::ChangesRequested,
        _ => ReviewerState::Pending,
    }
}

pub fn parse_detail(v: &Value, repo: &HostedRepo) -> Option<PullDetail> {
    let number = v.get("pullRequestId")?.as_u64()?;
    let state = match str_at(v, "/status").as_str() {
        "active" => RequestState::Open,
        "completed" => RequestState::Merged,
        _ => RequestState::Closed,
    };
    let reviewers = v
        .get("reviewers")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|r| Reviewer {
                    name: str_at(r, "/displayName"),
                    state: vote_state(r.get("vote").and_then(Value::as_i64).unwrap_or(0)),
                })
                .collect()
        })
        .unwrap_or_default();
    let mergeable = match str_at(v, "/mergeStatus").as_str() {
        "succeeded" => Some(true),
        "conflicts" | "failure" | "rejectedByPolicy" => Some(false),
        _ => None,
    };
    let author = str_at(v, "/createdBy/uniqueName");
    Some(PullDetail {
        number,
        title: str_at(v, "/title"),
        body: str_at(v, "/description"),
        author: if author.is_empty() {
            str_at(v, "/createdBy/displayName")
        } else {
            author
        },
        source_branch: branch(&str_at(v, "/sourceRefName")),
        target_branch: branch(&str_at(v, "/targetRefName")),
        url: repo.request_url(number),
        draft: v.get("isDraft").and_then(Value::as_bool).unwrap_or(false),
        state,
        head_sha: str_at(v, "/lastMergeSourceCommit/commitId"),
        base_sha: str_at(v, "/lastMergeTargetCommit/commitId"),
        start_sha: String::new(),
        labels: v
            .get("labels")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|l| str_at(l, "/name")).collect())
            .unwrap_or_default(),
        reviewers,
        created_at: str_at(v, "/creationDate"),
        updated_at: str_at(v, "/creationDate"),
        mergeable,
        merge_methods: vec![MergeMethod::Merge, MergeMethod::Squash, MergeMethod::Rebase],
    })
}

pub fn detail(base: &str, repo: &HostedRepo, c: &Credentials, number: u64) -> Result<PullDetail> {
    let body = http::get(
        &format!("{}?{VERSION}", pr_url(base, repo, number)?),
        &auth(c),
    )?;
    parse_detail(&body, repo).ok_or_else(unexpected)
}

pub fn parse_threads(list: &[Value]) -> Vec<Thread> {
    list.iter()
        .filter(|t| t.get("isDeleted").and_then(Value::as_bool) != Some(true))
        .filter_map(|t| {
            let comments: Vec<Comment> = t
                .get("comments")
                .and_then(Value::as_array)?
                .iter()
                .filter(|c| str_at(c, "/commentType") != "system")
                .filter(|c| c.get("isDeleted").and_then(Value::as_bool) != Some(true))
                .map(|c| Comment {
                    id: c
                        .get("id")
                        .and_then(Value::as_u64)
                        .map(|i| i.to_string())
                        .unwrap_or_default(),
                    author: str_at(c, "/author/displayName"),
                    body: str_at(c, "/content"),
                    created_at: str_at(c, "/publishedDate"),
                    url: String::new(),
                })
                .collect();
            if comments.is_empty() {
                return None;
            }
            let id = t.get("id").and_then(Value::as_u64)?.to_string();
            let ctx = t.get("threadContext").filter(|c| !c.is_null());
            let right = ctx
                .and_then(|c| c.pointer("/rightFileStart/line"))
                .and_then(Value::as_u64);
            let left = ctx
                .and_then(|c| c.pointer("/leftFileStart/line"))
                .and_then(Value::as_u64);
            let status = str_at(t, "/status");
            Some(Thread {
                reply_to: Some(id.clone()),
                id,
                path: ctx
                    .map(|c| str_at(c, "/filePath").trim_start_matches('/').to_owned())
                    .filter(|p| !p.is_empty()),
                line: right.or(left).map(|l| l as u32),
                old_side: right.is_none() && left.is_some(),
                comments,
                resolved: (!status.is_empty() && status != "unknown")
                    .then(|| status != "active" && status != "pending"),
                outdated: false,
                verdict: None,
            })
        })
        .collect()
}

pub fn threads(base: &str, repo: &HostedRepo, c: &Credentials, number: u64) -> Result<Vec<Thread>> {
    let url = format!("{}/threads?{VERSION}", pr_url(base, repo, number)?);
    let body = http::get(&url, &auth(c))?;
    Ok(parse_threads(values(&body)?))
}

pub fn comment(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    body: &str,
) -> Result<()> {
    let url = format!("{}/threads?{VERSION}", pr_url(base, repo, number)?);
    let payload = json!({
        "comments": [{"parentCommentId": 0, "content": body, "commentType": 1}],
        "status": 1,
    });
    http::post(&url, &auth(c), &payload).map(drop)
}

pub fn reply(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    thread: &str,
    body: &str,
) -> Result<()> {
    let url = format!(
        "{}/threads/{thread}/comments?{VERSION}",
        pr_url(base, repo, number)?
    );
    let payload = json!({"parentCommentId": 1, "content": body, "commentType": 1});
    http::post(&url, &auth(c), &payload).map(drop)
}

pub fn set_resolved(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    thread: &str,
    resolved: bool,
) -> Result<()> {
    let url = format!("{}/threads/{thread}?{VERSION}", pr_url(base, repo, number)?);
    let status = if resolved { "fixed" } else { "active" };
    http::update(&url, &auth(c), &json!({"status": status}), false).map(drop)
}

/// The signed-in user's id, which votes are filed under.
fn my_id(base: &str, c: &Credentials) -> Result<String> {
    let org = organization(c)?;
    let body = http::get(&format!("{base}/{org}/_apis/connectionData"), &auth(c))?;
    let id = str_at(&body, "/authenticatedUser/id");
    if id.is_empty() {
        return Err(unexpected());
    }
    Ok(id)
}

pub fn review(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    event: ReviewEvent,
    body: &str,
) -> Result<()> {
    if !body.trim().is_empty() {
        comment(base, repo, c, number, body)?;
    }
    let vote = match event {
        ReviewEvent::Approve => 10,
        ReviewEvent::RequestChanges => -5,
        ReviewEvent::Comment => return Ok(()),
    };
    let me = my_id(base, c)?;
    let url = format!("{}/reviewers/{me}?{VERSION}", pr_url(base, repo, number)?);
    http::update(&url, &auth(c), &json!({"vote": vote}), true).map(drop)
}

pub fn merge(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    pr: &PullDetail,
    method: MergeMethod,
) -> Result<()> {
    let strategy = match method {
        MergeMethod::Merge => "noFastForward",
        MergeMethod::Squash => "squash",
        MergeMethod::Rebase => "rebase",
    };
    let url = format!("{}?{VERSION}", pr_url(base, repo, pr.number)?);
    let payload = json!({
        "status": "completed",
        "lastMergeSourceCommit": {"commitId": pr.head_sha},
        "completionOptions": {"mergeStrategy": strategy},
    });
    http::update(&url, &auth(c), &payload, false).map(drop)
}

pub fn set_open(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    open: bool,
) -> Result<()> {
    let url = format!("{}?{VERSION}", pr_url(base, repo, number)?);
    let status = if open { "active" } else { "abandoned" };
    http::update(&url, &auth(c), &json!({"status": status}), false).map(drop)
}

pub fn status(v: &Value) -> Check {
    let state = match str_at(v, "/state").as_str() {
        "succeeded" => CheckState::Success,
        "failed" | "error" => CheckState::Failure,
        "pending" => CheckState::Pending,
        _ => CheckState::Skipped,
    };
    let genre = str_at(v, "/context/genre");
    let name = str_at(v, "/context/name");
    Check {
        name: if genre.is_empty() {
            name
        } else {
            format!("{genre}/{name}")
        },
        state,
        description: str_at(v, "/description"),
        url: str_at(v, "/targetUrl"),
        started_at: str_at(v, "/creationDate"),
        completed_at: if state == CheckState::Pending {
            String::new()
        } else {
            str_at(v, "/updatedDate")
        },
        run: None,
    }
}

pub fn checks(base: &str, repo: &HostedRepo, c: &Credentials, sha: &str) -> Result<Vec<Check>> {
    let url = format!("{}/commits/{sha}/statuses?{VERSION}", repo_api(base, repo)?);
    let body = http::get(&url, &auth(c))?;
    let mut list: Vec<Check> = values(&body)?.iter().map(status).collect();
    // The newest status of each context comes first; keep only that one.
    let mut seen = std::collections::HashSet::new();
    list.retain(|c| seen.insert(c.name.clone()));
    Ok(list)
}
