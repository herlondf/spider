//! GitLab merge requests: discussions, approvals, pipelines.

use serde_json::{Value, json};

use super::super::gitlab::{auth, project};
use super::super::http::{self, str_at, unexpected};
use super::*;

fn mr_url(base: &str, repo: &HostedRepo, number: u64) -> String {
    format!("{base}/projects/{}/merge_requests/{number}", project(repo))
}

fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[][..], |a| a.as_slice())
}

pub fn parse_detail(v: &Value) -> Option<PullDetail> {
    let state = match str_at(v, "/state").as_str() {
        "opened" => RequestState::Open,
        "merged" => RequestState::Merged,
        _ => RequestState::Closed,
    };
    let status = {
        let d = str_at(v, "/detailed_merge_status");
        if d.is_empty() {
            str_at(v, "/merge_status")
        } else {
            d
        }
    };
    let mergeable = match status.as_str() {
        "mergeable" | "can_be_merged" => Some(true),
        "checking" | "unchecked" | "preparing" | "" => None,
        _ => Some(false),
    };
    let head = str_at(v, "/diff_refs/head_sha");
    Some(PullDetail {
        number: v.get("iid")?.as_u64()?,
        title: str_at(v, "/title"),
        body: str_at(v, "/description"),
        author: str_at(v, "/author/username"),
        source_branch: str_at(v, "/source_branch"),
        target_branch: str_at(v, "/target_branch"),
        url: str_at(v, "/web_url"),
        draft: v.get("draft").and_then(Value::as_bool).unwrap_or(false),
        state,
        head_sha: if head.is_empty() {
            str_at(v, "/sha")
        } else {
            head
        },
        base_sha: str_at(v, "/diff_refs/base_sha"),
        start_sha: str_at(v, "/diff_refs/start_sha"),
        labels: array(v.get("labels").unwrap_or(&Value::Null))
            .iter()
            .filter_map(|l| l.as_str().map(str::to_owned))
            .collect(),
        reviewers: array(v.get("reviewers").unwrap_or(&Value::Null))
            .iter()
            .map(|r| Reviewer {
                name: str_at(r, "/username"),
                state: ReviewerState::Pending,
            })
            .collect(),
        created_at: str_at(v, "/created_at"),
        updated_at: str_at(v, "/updated_at"),
        mergeable,
        merge_methods: vec![MergeMethod::Merge, MergeMethod::Squash],
    })
}

/// Marks who approved (`approved_by` of the approvals API).
pub fn apply_approvals(pr: &mut PullDetail, approvals: &Value) {
    for a in array(approvals.get("approved_by").unwrap_or(&Value::Null)) {
        let name = str_at(a, "/user/username");
        match pr.reviewers.iter_mut().find(|r| r.name == name) {
            Some(r) => r.state = ReviewerState::Approved,
            None if !name.is_empty() => pr.reviewers.push(Reviewer {
                name,
                state: ReviewerState::Approved,
            }),
            None => {}
        }
    }
}

pub fn detail(base: &str, repo: &HostedRepo, c: &Credentials, number: u64) -> Result<PullDetail> {
    let url = mr_url(base, repo, number);
    let body = http::get(&url, &auth(c))?;
    let mut pr = parse_detail(&body).ok_or_else(unexpected)?;
    // Approvals need a paid tier on some servers: optional.
    if let Ok(a) = http::get(&format!("{url}/approvals"), &auth(c)) {
        apply_approvals(&mut pr, &a);
    }
    Ok(pr)
}

pub fn parse_diffs(list: &[Value]) -> Vec<ChangedFile> {
    list.iter()
        .map(|d| {
            let path = str_at(d, "/new_path");
            let old = str_at(d, "/old_path");
            let flag = |k: &str| d.get(k).and_then(Value::as_bool).unwrap_or(false);
            let kind = if flag("new_file") {
                ChangeKind::Added
            } else if flag("deleted_file") {
                ChangeKind::Deleted
            } else if flag("renamed_file") {
                ChangeKind::Renamed
            } else {
                ChangeKind::Modified
            };
            let patch = str_at(d, "/diff");
            let (additions, deletions) = count_lines(&patch);
            ChangedFile {
                old_path: (!old.is_empty() && old != path).then_some(old),
                path,
                kind,
                patch,
                additions,
                deletions,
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
    let url = mr_url(base, repo, number);
    let mut out = Vec::new();
    for page in 1..=20 {
        match http::get(&format!("{url}/diffs?per_page=100&page={page}"), &auth(c)) {
            Ok(body) => {
                let list = array(&body);
                out.extend(parse_diffs(list));
                if list.len() < 100 {
                    return Ok(out);
                }
            }
            // GitLab before 15.7 has only `/changes`.
            Err(_) if page == 1 => {
                let body = http::get(&format!("{url}/changes"), &auth(c))?;
                return Ok(parse_diffs(array(
                    body.get("changes").ok_or_else(unexpected)?,
                )));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

pub fn parse_discussions(list: &[Value]) -> Vec<Thread> {
    let mut out = Vec::new();
    for d in list {
        let notes: Vec<&Value> = array(d.get("notes").unwrap_or(&Value::Null))
            .iter()
            .filter(|n| n.get("system").and_then(Value::as_bool) != Some(true))
            .collect();
        let Some(first) = notes.first() else {
            continue;
        };
        let pos = first.get("position");
        let new_line = pos.and_then(|p| p.get("new_line")).and_then(Value::as_u64);
        let old_line = pos.and_then(|p| p.get("old_line")).and_then(Value::as_u64);
        let path = pos.map(|p| {
            let n = str_at(p, "/new_path");
            if n.is_empty() {
                str_at(p, "/old_path")
            } else {
                n
            }
        });
        let resolvable = first
            .get("resolvable")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let id = str_at(d, "/id");
        out.push(Thread {
            reply_to: Some(id.clone()),
            id,
            path: path.filter(|p| !p.is_empty()),
            line: new_line.or(old_line).map(|l| l as u32),
            old_side: new_line.is_none() && old_line.is_some(),
            comments: notes
                .iter()
                .map(|n| Comment {
                    id: n
                        .get("id")
                        .and_then(Value::as_u64)
                        .map(|i| i.to_string())
                        .unwrap_or_default(),
                    author: str_at(n, "/author/username"),
                    body: str_at(n, "/body"),
                    created_at: str_at(n, "/created_at"),
                    url: String::new(),
                })
                .collect(),
            resolved: resolvable.then(|| {
                first
                    .get("resolved")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            }),
            outdated: false,
            verdict: None,
        });
    }
    out
}

pub fn threads(base: &str, repo: &HostedRepo, c: &Credentials, number: u64) -> Result<Vec<Thread>> {
    let url = mr_url(base, repo, number);
    let mut out = Vec::new();
    for page in 1..=10 {
        let body = http::get(
            &format!("{url}/discussions?per_page=100&page={page}"),
            &auth(c),
        )?;
        let list = array(&body);
        out.extend(parse_discussions(list));
        if list.len() < 100 {
            break;
        }
    }
    Ok(out)
}

pub fn comment(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    body: &str,
) -> Result<()> {
    let url = format!("{}/notes", mr_url(base, repo, number));
    http::post(&url, &auth(c), &json!({"body": body})).map(drop)
}

pub fn reply(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    discussion: &str,
    body: &str,
) -> Result<()> {
    let url = format!(
        "{}/discussions/{discussion}/notes",
        mr_url(base, repo, number)
    );
    http::post(&url, &auth(c), &json!({"body": body})).map(drop)
}

pub fn set_resolved(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    discussion: &str,
    resolved: bool,
) -> Result<()> {
    let url = format!(
        "{}/discussions/{discussion}?resolved={resolved}",
        mr_url(base, repo, number)
    );
    http::update(&url, &auth(c), &json!({}), true).map(drop)
}

/// A discussion on a line of the diff.
pub fn position(pr: &PullDetail, d: &DraftComment) -> Value {
    let mut p = json!({
        "position_type": "text",
        "base_sha": pr.base_sha, "start_sha": pr.start_sha, "head_sha": pr.head_sha,
        "new_path": d.path, "old_path": d.path,
    });
    if d.old_side {
        p["old_line"] = json!(d.line);
    } else {
        p["new_line"] = json!(d.line);
    }
    json!({"body": d.body, "position": p})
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
    let url = mr_url(base, repo, pr.number);
    for d in drafts {
        http::post(&format!("{url}/discussions"), &auth(c), &position(pr, d))?;
    }
    if !body.trim().is_empty() {
        comment(base, repo, c, pr.number, body)?;
    }
    match event {
        ReviewEvent::Approve => {
            http::post(&format!("{url}/approve"), &auth(c), &json!({})).map(drop)
        }
        // GitLab has no "request changes" verdict: take back an approval.
        ReviewEvent::RequestChanges => {
            let _ = http::post(&format!("{url}/unapprove"), &auth(c), &json!({}));
            Ok(())
        }
        ReviewEvent::Comment => Ok(()),
    }
}

pub fn merge(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    pr: &PullDetail,
    method: MergeMethod,
) -> Result<()> {
    let mut payload = json!({"squash": method == MergeMethod::Squash});
    if !pr.head_sha.is_empty() {
        payload["sha"] = json!(pr.head_sha);
    }
    let url = format!("{}/merge", mr_url(base, repo, pr.number));
    http::update(&url, &auth(c), &payload, true).map(drop)
}

pub fn set_open(
    base: &str,
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    open: bool,
) -> Result<()> {
    let event = if open { "reopen" } else { "close" };
    http::update(
        &mr_url(base, repo, number),
        &auth(c),
        &json!({"state_event": event}),
        true,
    )
    .map(drop)
}

pub fn job(v: &Value, pipeline: u64) -> Check {
    let status = str_at(v, "/status");
    let allowed = v
        .get("allow_failure")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let state = match status.as_str() {
        "success" => CheckState::Success,
        "failed" if allowed => CheckState::Skipped,
        "failed" => CheckState::Failure,
        "created" | "pending" | "running" | "waiting_for_resource" | "preparing" | "scheduled" => {
            CheckState::Pending
        }
        _ => CheckState::Skipped,
    };
    let stage = str_at(v, "/stage");
    let name = str_at(v, "/name");
    Check {
        name: if stage.is_empty() {
            name
        } else {
            format!("{stage} / {name}")
        },
        state,
        description: if status == "failed" && allowed {
            "failed (allowed to fail)".into()
        } else {
            status
        },
        url: str_at(v, "/web_url"),
        started_at: str_at(v, "/started_at"),
        completed_at: str_at(v, "/finished_at"),
        run: Some(pipeline),
    }
}

pub fn checks(base: &str, repo: &HostedRepo, c: &Credentials, sha: &str) -> Result<Vec<Check>> {
    let proj = format!("{base}/projects/{}", project(repo));
    let pipelines = http::get(
        &format!("{proj}/pipelines?sha={}&per_page=1", http::encode(sha)),
        &auth(c),
    )?;
    let Some(id) = array(&pipelines)
        .first()
        .and_then(|p| p.get("id"))
        .and_then(Value::as_u64)
    else {
        return Ok(Vec::new());
    };
    let jobs = http::get(
        &format!("{proj}/pipelines/{id}/jobs?per_page=100"),
        &auth(c),
    )?;
    Ok(array(&jobs).iter().map(|j| job(j, id)).collect())
}

pub fn rerun(base: &str, repo: &HostedRepo, c: &Credentials, pipeline: u64) -> Result<()> {
    let url = format!(
        "{base}/projects/{}/pipelines/{pipeline}/retry",
        project(repo)
    );
    http::post(&url, &auth(c), &json!({})).map(drop)
}
