//! GitHub: REST for requests, reviews and checks; GraphQL for review
//! threads (the only API that says whether a thread is resolved).

use serde_json::{Value, json};

use super::super::github::auth;
use super::super::http::{self, str_at, unexpected};
use super::*;

fn repo_url(base: &str, repo: &HostedRepo) -> String {
    format!("{base}/repos/{}", repo.path)
}

fn graphql_url(base: &str) -> String {
    match base.strip_suffix("/v3") {
        // GitHub Enterprise: https://host/api/v3 -> https://host/api/graphql
        Some(api) => format!("{api}/graphql"),
        None => format!("{base}/graphql"),
    }
}

fn graphql(base: &str, c: &Credentials, query: &str, vars: Value) -> Result<Value> {
    let body = http::post(
        &graphql_url(base),
        &auth(c),
        &json!({"query": query, "variables": vars}),
    )?;
    if let Some(errors) = body.get("errors").and_then(Value::as_array)
        && !errors.is_empty()
    {
        let text: Vec<String> = errors.iter().map(|e| str_at(e, "/message")).collect();
        return Err(Error::Other(text.join("; ")));
    }
    Ok(body)
}

pub fn reviewer_state(s: &str) -> Option<ReviewerState> {
    Some(match s {
        "APPROVED" => ReviewerState::Approved,
        "CHANGES_REQUESTED" => ReviewerState::ChangesRequested,
        "COMMENTED" => ReviewerState::Commented,
        "DISMISSED" => ReviewerState::Dismissed,
        "PENDING" => ReviewerState::Pending,
        _ => return None,
    })
}

/// The latest verdict of each reviewer, then the ones still asked to review.
pub fn reviewers(reviews: &[Value], requested: &[Value]) -> Vec<Reviewer> {
    let mut out: Vec<Reviewer> = Vec::new();
    for r in reviews {
        let name = str_at(r, "/user/login");
        let Some(state) = reviewer_state(&str_at(r, "/state")) else {
            continue;
        };
        if name.is_empty() || state == ReviewerState::Pending {
            continue;
        }
        match out.iter_mut().find(|x| x.name == name) {
            // A comment does not undo an approval or a change request.
            Some(x) if state == ReviewerState::Commented && x.state != ReviewerState::Dismissed => {
            }
            Some(x) => x.state = state,
            None => out.push(Reviewer { name, state }),
        }
    }
    for r in requested {
        let name = str_at(r, "/login");
        if !name.is_empty() {
            out.retain(|x| x.name != name);
            out.push(Reviewer {
                name,
                state: ReviewerState::Pending,
            });
        }
    }
    out
}

pub fn parse_detail(v: &Value) -> Option<PullDetail> {
    let state = if v.get("merged").and_then(Value::as_bool) == Some(true)
        || !v.get("merged_at").is_none_or(Value::is_null)
    {
        RequestState::Merged
    } else if str_at(v, "/state") == "open" {
        RequestState::Open
    } else {
        RequestState::Closed
    };
    Some(PullDetail {
        number: v.get("number")?.as_u64()?,
        title: str_at(v, "/title"),
        body: str_at(v, "/body"),
        author: str_at(v, "/user/login"),
        source_branch: str_at(v, "/head/ref"),
        target_branch: str_at(v, "/base/ref"),
        url: str_at(v, "/html_url"),
        draft: v.get("draft").and_then(Value::as_bool).unwrap_or(false),
        state,
        head_sha: str_at(v, "/head/sha"),
        base_sha: str_at(v, "/base/sha"),
        start_sha: String::new(),
        labels: v
            .get("labels")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|l| str_at(l, "/name")).collect())
            .unwrap_or_default(),
        reviewers: Vec::new(),
        created_at: str_at(v, "/created_at"),
        updated_at: str_at(v, "/updated_at"),
        mergeable: v.get("mergeable").and_then(Value::as_bool),
        merge_methods: vec![MergeMethod::Merge, MergeMethod::Squash, MergeMethod::Rebase],
    })
}

/// Merge methods the repository allows (all, when it does not say).
pub fn merge_methods(repo: &Value) -> Vec<MergeMethod> {
    let allowed = |k: &str| repo.get(k).and_then(Value::as_bool).unwrap_or(true);
    let list: Vec<MergeMethod> = [
        ("allow_merge_commit", MergeMethod::Merge),
        ("allow_squash_merge", MergeMethod::Squash),
        ("allow_rebase_merge", MergeMethod::Rebase),
    ]
    .into_iter()
    .filter(|(k, _)| allowed(k))
    .map(|(_, m)| m)
    .collect();
    if list.is_empty() {
        vec![MergeMethod::Merge]
    } else {
        list
    }
}

pub fn detail(base: &str, repo: &HostedRepo, c: &Credentials, number: u64) -> Result<PullDetail> {
    let url = format!("{}/pulls/{number}", repo_url(base, repo));
    let body = http::get(&url, &auth(c))?;
    let mut pr = parse_detail(&body).ok_or_else(unexpected)?;
    let reviews = http::get(&format!("{url}/reviews?per_page=100"), &auth(c))?;
    let requested = body
        .get("requested_reviewers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    pr.reviewers = reviewers(reviews.as_array().map_or(&[][..], |a| a), &requested);
    // Without access to the repository settings, offer every method.
    if let Ok(r) = http::get(&repo_url(base, repo), &auth(c)) {
        pr.merge_methods = merge_methods(&r);
    }
    Ok(pr)
}

pub fn parse_files(list: &[Value]) -> Vec<ChangedFile> {
    list.iter()
        .map(|f| {
            let path = str_at(f, "/filename");
            let old = str_at(f, "/previous_filename");
            ChangedFile {
                old_path: (!old.is_empty() && old != path).then_some(old),
                path,
                kind: change_kind(&str_at(f, "/status")),
                patch: str_at(f, "/patch"),
                additions: f.get("additions").and_then(Value::as_u64).unwrap_or(0) as usize,
                deletions: f.get("deletions").and_then(Value::as_u64).unwrap_or(0) as usize,
            }
        })
        .collect()
}

pub fn files(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
) -> Result<Vec<ChangedFile>> {
    let mut out = Vec::new();
    // GitHub lists at most 3000 files, 100 per page; 10 pages is plenty.
    for page in 1..=10 {
        let url = format!(
            "{}/pulls/{number}/files?per_page=100&page={page}",
            repo_url(base, repo)
        );
        let body = http::get(&url, &auth(c))?;
        let list = body.as_array().ok_or_else(unexpected)?;
        out.extend(parse_files(list));
        if list.len() < 100 {
            break;
        }
    }
    Ok(out)
}

const THREADS_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){\
reviewThreads(first:100){nodes{id isResolved isOutdated path line originalLine diffSide \
comments(first:100){nodes{databaseId author{login} body createdAt url}}}}\
comments(first:100){nodes{databaseId author{login} body createdAt url}}\
reviews(first:100){nodes{databaseId author{login} body state submittedAt url}}}}}";

fn gql_comment(v: &Value) -> Comment {
    Comment {
        id: v
            .get("databaseId")
            .and_then(Value::as_u64)
            .map(|i| i.to_string())
            .unwrap_or_default(),
        author: str_at(v, "/author/login"),
        body: str_at(v, "/body"),
        created_at: {
            let c = str_at(v, "/createdAt");
            if c.is_empty() {
                str_at(v, "/submittedAt")
            } else {
                c
            }
        },
        url: str_at(v, "/url"),
    }
}

fn nodes<'a>(v: &'a Value, pointer: &str) -> &'a [Value] {
    v.pointer(pointer)
        .and_then(Value::as_array)
        .map_or(&[][..], |a| a.as_slice())
}

/// Threads from the GraphQL answer.
pub fn parse_threads(data: &Value) -> Vec<Thread> {
    let pr = "/data/repository/pullRequest";
    let mut out = Vec::new();
    for t in nodes(data, &format!("{pr}/reviewThreads/nodes")) {
        let comments: Vec<Comment> = nodes(t, "/comments/nodes")
            .iter()
            .map(gql_comment)
            .collect();
        let line = t
            .get("line")
            .and_then(Value::as_u64)
            .or_else(|| t.get("originalLine").and_then(Value::as_u64))
            .map(|l| l as u32);
        out.push(Thread {
            id: str_at(t, "/id"),
            reply_to: comments.first().map(|c| c.id.clone()),
            path: Some(str_at(t, "/path")),
            line,
            old_side: str_at(t, "/diffSide") == "LEFT",
            comments,
            resolved: t.get("isResolved").and_then(Value::as_bool),
            outdated: t
                .get("isOutdated")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            verdict: None,
        });
    }
    for c in nodes(data, &format!("{pr}/comments/nodes")) {
        out.push(general(gql_comment(c), None));
    }
    for r in nodes(data, &format!("{pr}/reviews/nodes")) {
        let verdict = reviewer_state(&str_at(r, "/state"));
        let comment = gql_comment(r);
        // Reviews without a summary only matter for their verdict.
        if comment.body.trim().is_empty()
            && !matches!(
                verdict,
                Some(ReviewerState::Approved | ReviewerState::ChangesRequested)
            )
        {
            continue;
        }
        out.push(general(comment, verdict));
    }
    out
}

fn general(comment: Comment, verdict: Option<ReviewerState>) -> Thread {
    Thread {
        id: comment.id.clone(),
        reply_to: None,
        path: None,
        line: None,
        old_side: false,
        comments: vec![comment],
        resolved: None,
        outdated: false,
        verdict,
    }
}

pub fn threads(base: &str, repo: &HostedRepo, c: &Credentials, number: u64) -> Result<Vec<Thread>> {
    let (owner, name) = repo.owner_and_name();
    let data = graphql(
        base,
        c,
        THREADS_QUERY,
        json!({"owner": owner, "name": name, "number": number}),
    )?;
    Ok(parse_threads(&data))
}

pub fn reply(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    to: &str,
    body: &str,
) -> Result<()> {
    let url = format!(
        "{}/pulls/{number}/comments/{to}/replies",
        repo_url(base, repo)
    );
    http::post(&url, &auth(c), &json!({"body": body})).map(drop)
}

pub fn set_resolved(base: &str, c: &Credentials, thread: &str, resolved: bool) -> Result<()> {
    let mutation = if resolved {
        "mutation($id:ID!){resolveReviewThread(input:{threadId:$id}){thread{id}}}"
    } else {
        "mutation($id:ID!){unresolveReviewThread(input:{threadId:$id}){thread{id}}}"
    };
    graphql(base, c, mutation, json!({"id": thread})).map(drop)
}

pub fn review_payload(
    pr: &PullDetail,
    event: ReviewEvent,
    body: &str,
    drafts: &[DraftComment],
) -> Value {
    let event = match event {
        ReviewEvent::Comment => "COMMENT",
        ReviewEvent::Approve => "APPROVE",
        ReviewEvent::RequestChanges => "REQUEST_CHANGES",
    };
    let comments: Vec<Value> = drafts
        .iter()
        .map(|d| {
            json!({
                "path": d.path, "line": d.line, "body": d.body,
                "side": if d.old_side { "LEFT" } else { "RIGHT" },
            })
        })
        .collect();
    let mut payload = json!({"event": event, "body": body, "comments": comments});
    if !pr.head_sha.is_empty() {
        payload["commit_id"] = json!(pr.head_sha);
    }
    payload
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
    pr: &PullDetail,
    method: MergeMethod,
) -> Result<()> {
    let method = match method {
        MergeMethod::Merge => "merge",
        MergeMethod::Squash => "squash",
        MergeMethod::Rebase => "rebase",
    };
    let mut payload = json!({"merge_method": method});
    if !pr.head_sha.is_empty() {
        payload["sha"] = json!(pr.head_sha);
    }
    let url = format!("{}/pulls/{}/merge", repo_url(base, repo), pr.number);
    http::update(&url, &auth(c), &payload, true).map(drop)
}

/// The Actions run of a check, from its page `…/actions/runs/123/job/456`.
fn actions_run(url: &str) -> Option<u64> {
    let rest = url.split_once("/actions/runs/")?.1;
    rest.split(['/', '?', '#']).next()?.parse().ok()
}

pub fn check_run(v: &Value) -> Check {
    let status = str_at(v, "/status");
    let state = if status != "completed" {
        CheckState::Pending
    } else {
        match str_at(v, "/conclusion").as_str() {
            "success" => CheckState::Success,
            "failure" | "timed_out" | "action_required" | "startup_failure" => CheckState::Failure,
            _ => CheckState::Skipped,
        }
    };
    let details = str_at(v, "/details_url");
    let url = if details.is_empty() {
        str_at(v, "/html_url")
    } else {
        details
    };
    let mut description = str_at(v, "/output/title");
    if description.is_empty() && status == "completed" {
        description = str_at(v, "/conclusion");
    }
    Check {
        name: str_at(v, "/name"),
        state,
        description,
        run: actions_run(&url),
        url,
        started_at: str_at(v, "/started_at"),
        completed_at: str_at(v, "/completed_at"),
    }
}

/// A commit status (`state`, Gitea: `status`).
pub fn commit_status(v: &Value) -> Check {
    let mut state = str_at(v, "/state");
    if state.is_empty() {
        state = str_at(v, "/status");
    }
    let state = match state.as_str() {
        "success" => CheckState::Success,
        "failure" | "error" => CheckState::Failure,
        "pending" => CheckState::Pending,
        _ => CheckState::Skipped,
    };
    let done = state != CheckState::Pending;
    Check {
        name: str_at(v, "/context"),
        state,
        description: str_at(v, "/description"),
        url: str_at(v, "/target_url"),
        started_at: str_at(v, "/created_at"),
        completed_at: if done {
            str_at(v, "/updated_at")
        } else {
            String::new()
        },
        run: None,
    }
}

pub fn checks(base: &str, repo: &HostedRepo, c: &Credentials, sha: &str) -> Result<Vec<Check>> {
    let url = format!("{}/commits/{sha}", repo_url(base, repo));
    let runs = http::get(&format!("{url}/check-runs?per_page=100"), &auth(c))?;
    let mut out: Vec<Check> = nodes(&runs, "/check_runs").iter().map(check_run).collect();
    // Commit statuses (older integrations); a repository may have none.
    if let Ok(status) = http::get(&format!("{url}/status"), &auth(c)) {
        out.extend(nodes(&status, "/statuses").iter().map(commit_status));
    }
    Ok(out)
}

pub fn rerun(base: &str, repo: &HostedRepo, c: &Credentials, run: u64) -> Result<()> {
    let url = format!(
        "{}/actions/runs/{run}/rerun-failed-jobs",
        repo_url(base, repo)
    );
    http::post(&url, &auth(c), &json!({})).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_actions_runs() {
        assert_eq!(
            actions_run("https://github.com/a/b/actions/runs/42/job/7"),
            Some(42)
        );
        assert_eq!(actions_run("https://ci.example.com/build/3"), None);
        assert_eq!(
            graphql_url("https://api.github.com"),
            "https://api.github.com/graphql"
        );
        assert_eq!(
            graphql_url("https://ghe.corp/api/v3"),
            "https://ghe.corp/api/graphql"
        );
    }
}
