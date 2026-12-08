//! Reviewing pull requests inside Ferrum: the details of a request, its
//! changed files, comment threads, reviews (approve / request changes /
//! comment with inline comments), merging, closing, and CI checks.
//!
//! Each service gets the same calls; what a service cannot do is reported by
//! [`Capabilities`] so the views can hide it instead of failing.

use crate::model::{ChangeKind, FileDiff};
use crate::{Error, Result};

use super::{Credentials, ForgeKind, HostedRepo};

mod azure;
mod bitbucket;
mod gitea;
mod github;
mod gitlab;
#[cfg(test)]
mod tests;

// ----- Data -----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestState {
    Open,
    Closed,
    Merged,
}

/// Where a reviewer stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewerState {
    Approved,
    ChangesRequested,
    Commented,
    /// Asked to review, has not yet.
    Pending,
    Dismissed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reviewer {
    pub name: String,
    pub state: ReviewerState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeMethod {
    Merge,
    Squash,
    Rebase,
}

/// A pull request with what the review view shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullDetail {
    pub number: u64,
    pub title: String,
    /// Description, in Markdown.
    pub body: String,
    pub author: String,
    pub source_branch: String,
    pub target_branch: String,
    pub url: String,
    pub draft: bool,
    pub state: RequestState,
    pub head_sha: String,
    pub base_sha: String,
    /// GitLab's `start_sha` for positions of inline comments.
    pub start_sha: String,
    pub labels: Vec<String>,
    pub reviewers: Vec<Reviewer>,
    pub created_at: String,
    pub updated_at: String,
    /// `None` while the service is still computing it.
    pub mergeable: Option<bool>,
    /// The ways the repository allows merging, preferred first.
    pub merge_methods: Vec<MergeMethod>,
}

/// A file changed by the request, with its unified diff (hunks only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub old_path: Option<String>,
    pub kind: ChangeKind,
    /// `@@` hunks; empty for binary or too large files.
    pub patch: String,
    pub additions: usize,
    pub deletions: usize,
}

impl ChangedFile {
    /// The diff for the diff viewer.
    pub fn diff(&self) -> FileDiff {
        let old = self.old_path.as_deref().unwrap_or(&self.path);
        let (from, to) = match self.kind {
            ChangeKind::Added => ("/dev/null".to_owned(), format!("b/{}", self.path)),
            ChangeKind::Deleted => (format!("a/{old}"), "/dev/null".to_owned()),
            _ => (format!("a/{old}"), format!("b/{}", self.path)),
        };
        let text = format!("--- {from}\n+++ {to}\n{}", self.patch);
        let mut diff = crate::file_log::parse_patch(&text).unwrap_or_else(|| FileDiff {
            path: self.path.clone(),
            old_path: None,
            kind: self.kind,
            binary: true,
            old_id: None,
            new_id: None,
            hunks: Vec::new(),
            additions: self.additions,
            deletions: self.deletions,
            old_mode: 0,
            new_mode: 0,
            skipped: None,
        });
        diff.path = self.path.clone();
        diff.old_path = self.old_path.clone().filter(|o| *o != self.path);
        diff.kind = self.kind;
        if diff.hunks.is_empty() {
            diff.binary = self.patch.trim().is_empty();
            diff.additions = self.additions;
            diff.deletions = self.deletions;
        }
        diff
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub id: String,
    pub author: String,
    pub body: String,
    pub created_at: String,
    /// Page in the browser (may be empty).
    pub url: String,
}

/// A conversation: a general comment (no `path`) or comments on a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    /// What `set_resolved` takes (GitHub: GraphQL node id; GitLab: discussion id…).
    pub id: String,
    /// What `reply` takes, when replies are possible.
    pub reply_to: Option<String>,
    pub path: Option<String>,
    pub line: Option<u32>,
    /// The line is on the old side of the diff.
    pub old_side: bool,
    pub comments: Vec<Comment>,
    /// `None` when the thread cannot be resolved.
    pub resolved: Option<bool>,
    /// The code it comments on has changed since.
    pub outdated: bool,
    /// A review's verdict, for review summaries ("approved").
    pub verdict: Option<ReviewerState>,
}

impl Thread {
    /// Time of the first comment, for ordering.
    pub fn created_at(&self) -> &str {
        self.comments
            .first()
            .map(|c| c.created_at.as_str())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewEvent {
    Comment,
    Approve,
    RequestChanges,
}

/// An inline comment written in Ferrum, sent with the review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftComment {
    pub path: String,
    pub line: u32,
    pub old_side: bool,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CheckState {
    // Ordered by how much it matters in a summary.
    Skipped,
    Success,
    Pending,
    Failure,
}

/// A CI check: a check run, commit status, pipeline job or build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub state: CheckState,
    pub description: String,
    /// Log or page in the browser.
    pub url: String,
    pub started_at: String,
    pub completed_at: String,
    /// What `rerun_failed` restarts: a GitHub Actions run or GitLab pipeline.
    pub run: Option<u64>,
}

/// The state that sums up `checks`: any failure, else anything pending, else
/// success (skipped checks only count when there is nothing else).
pub fn summarize(checks: &[Check]) -> Option<CheckState> {
    let worst = checks.iter().map(|c| c.state).max()?;
    Some(worst)
}

/// What a service lets Ferrum do with a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub detail: bool,
    pub files: bool,
    pub comment: bool,
    pub inline: bool,
    pub reply: bool,
    pub resolve: bool,
    pub approve: bool,
    pub request_changes: bool,
    pub merge: bool,
    pub reopen: bool,
    pub checks: bool,
    pub rerun: bool,
}

pub fn capabilities(kind: ForgeKind) -> Capabilities {
    let all = Capabilities {
        detail: true,
        files: true,
        comment: true,
        inline: true,
        reply: true,
        resolve: true,
        approve: true,
        request_changes: true,
        merge: true,
        reopen: true,
        checks: true,
        rerun: false,
    };
    match kind {
        ForgeKind::GitHub | ForgeKind::GitLab => Capabilities { rerun: true, ..all },
        ForgeKind::Gitea => Capabilities {
            reply: false,
            resolve: false,
            ..all
        },
        ForgeKind::Bitbucket => Capabilities {
            reopen: false,
            ..all
        },
        ForgeKind::Azure => Capabilities {
            files: false,
            inline: false,
            ..all
        },
        ForgeKind::BitbucketServer => Capabilities {
            detail: false,
            files: false,
            comment: false,
            inline: false,
            reply: false,
            resolve: false,
            approve: false,
            request_changes: false,
            merge: false,
            reopen: false,
            checks: true,
            rerun: false,
        },
    }
}

fn unsupported(kind: ForgeKind, what: &str) -> Error {
    Error::Other(format!(
        "{what} is not supported for {} in Ferrum; use the website",
        kind.name()
    ))
}

// ----- Requests -----

pub fn pull_detail(repo: &HostedRepo, c: &Credentials, number: u64) -> Result<PullDetail> {
    let base = repo.api_base();
    match repo.kind {
        ForgeKind::GitHub => github::detail(&base, repo, c, number),
        ForgeKind::GitLab => gitlab::detail(&base, repo, c, number),
        ForgeKind::Gitea => gitea::detail(&base, repo, c, number),
        ForgeKind::Bitbucket => bitbucket::detail(&base, repo, c, number),
        ForgeKind::Azure => azure::detail(&base, repo, c, number),
        ForgeKind::BitbucketServer => Err(unsupported(repo.kind, "Reviewing")),
    }
}

pub fn changed_files(
    repo: &HostedRepo,
    c: &Credentials,
    pr: &PullDetail,
) -> Result<Vec<ChangedFile>> {
    let base = repo.api_base();
    match repo.kind {
        ForgeKind::GitHub => github::files(&base, repo, c, pr.number),
        ForgeKind::GitLab => gitlab::files(&base, repo, c, pr.number),
        ForgeKind::Gitea => gitea::files(&base, repo, c, pr.number),
        ForgeKind::Bitbucket => bitbucket::files(&base, repo, c, pr.number),
        ForgeKind::Azure | ForgeKind::BitbucketServer => {
            Err(unsupported(repo.kind, "Showing the changed files"))
        }
    }
}

/// Comment threads, general ones and on lines, oldest first.
pub fn threads(repo: &HostedRepo, c: &Credentials, pr: &PullDetail) -> Result<Vec<Thread>> {
    let base = repo.api_base();
    let mut list = match repo.kind {
        ForgeKind::GitHub => github::threads(&base, repo, c, pr.number),
        ForgeKind::GitLab => gitlab::threads(&base, repo, c, pr.number),
        ForgeKind::Gitea => gitea::threads(&base, repo, c, pr.number),
        ForgeKind::Bitbucket => bitbucket::threads(&base, repo, c, pr.number),
        ForgeKind::Azure => azure::threads(&base, repo, c, pr.number),
        ForgeKind::BitbucketServer => Err(unsupported(repo.kind, "Comments")),
    }?;
    list.retain(|t| !t.comments.is_empty() || t.verdict.is_some());
    list.sort_by(|a, b| a.created_at().cmp(b.created_at()));
    Ok(list)
}

/// A general comment on the request.
pub fn add_comment(repo: &HostedRepo, c: &Credentials, number: u64, body: &str) -> Result<()> {
    let base = repo.api_base();
    match repo.kind {
        ForgeKind::GitHub | ForgeKind::Gitea => {
            let auth = if repo.kind == ForgeKind::GitHub {
                super::github::auth(c)
            } else {
                super::gitea::auth(c)
            };
            let url = format!("{base}/repos/{}/issues/{number}/comments", repo.path);
            super::http::post(&url, &auth, &serde_json::json!({"body": body})).map(drop)
        }
        ForgeKind::GitLab => gitlab::comment(&base, repo, c, number, body),
        ForgeKind::Bitbucket => bitbucket::comment(&base, repo, c, number, body, None),
        ForgeKind::Azure => azure::comment(&base, repo, c, number, body),
        ForgeKind::BitbucketServer => Err(unsupported(repo.kind, "Commenting")),
    }
}

pub fn reply(
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    thread: &Thread,
    body: &str,
) -> Result<()> {
    let base = repo.api_base();
    let Some(to) = thread.reply_to.as_deref() else {
        return Err(unsupported(repo.kind, "Replying"));
    };
    match repo.kind {
        ForgeKind::GitHub => github::reply(&base, repo, c, number, to, body),
        ForgeKind::GitLab => gitlab::reply(&base, repo, c, number, to, body),
        ForgeKind::Bitbucket => bitbucket::comment(&base, repo, c, number, body, Some(to)),
        ForgeKind::Azure => azure::reply(&base, repo, c, number, to, body),
        _ => Err(unsupported(repo.kind, "Replying")),
    }
}

pub fn set_resolved(
    repo: &HostedRepo,
    c: &Credentials,
    number: u64,
    thread: &Thread,
    resolved: bool,
) -> Result<()> {
    let base = repo.api_base();
    match repo.kind {
        ForgeKind::GitHub => github::set_resolved(&base, c, &thread.id, resolved),
        ForgeKind::GitLab => gitlab::set_resolved(&base, repo, c, number, &thread.id, resolved),
        ForgeKind::Bitbucket => {
            bitbucket::set_resolved(&base, repo, c, number, &thread.id, resolved)
        }
        ForgeKind::Azure => azure::set_resolved(&base, repo, c, number, &thread.id, resolved),
        _ => Err(unsupported(repo.kind, "Resolving threads")),
    }
}

/// Sends a review: the verdict, its summary and the inline comments.
pub fn submit_review(
    repo: &HostedRepo,
    c: &Credentials,
    pr: &PullDetail,
    event: ReviewEvent,
    body: &str,
    drafts: &[DraftComment],
) -> Result<()> {
    let base = repo.api_base();
    match repo.kind {
        ForgeKind::GitHub => github::review(&base, repo, c, pr, event, body, drafts),
        ForgeKind::GitLab => gitlab::review(&base, repo, c, pr, event, body, drafts),
        ForgeKind::Gitea => gitea::review(&base, repo, c, pr, event, body, drafts),
        ForgeKind::Bitbucket => bitbucket::review(&base, repo, c, pr.number, event, body, drafts),
        ForgeKind::Azure => azure::review(&base, repo, c, pr.number, event, body),
        ForgeKind::BitbucketServer => Err(unsupported(repo.kind, "Reviewing")),
    }
}

pub fn merge(
    repo: &HostedRepo,
    c: &Credentials,
    pr: &PullDetail,
    method: MergeMethod,
) -> Result<()> {
    let base = repo.api_base();
    match repo.kind {
        ForgeKind::GitHub => github::merge(&base, repo, c, pr, method),
        ForgeKind::GitLab => gitlab::merge(&base, repo, c, pr, method),
        ForgeKind::Gitea => gitea::merge(&base, repo, c, pr.number, method),
        ForgeKind::Bitbucket => bitbucket::merge(&base, repo, c, pr.number, method),
        ForgeKind::Azure => azure::merge(&base, repo, c, pr, method),
        ForgeKind::BitbucketServer => Err(unsupported(repo.kind, "Merging")),
    }
}

/// Closes (`open = false`) or reopens the request.
pub fn set_open(repo: &HostedRepo, c: &Credentials, number: u64, open: bool) -> Result<()> {
    let base = repo.api_base();
    let state = if open { "open" } else { "closed" };
    match repo.kind {
        ForgeKind::GitHub | ForgeKind::Gitea => {
            let auth = if repo.kind == ForgeKind::GitHub {
                super::github::auth(c)
            } else {
                super::gitea::auth(c)
            };
            let url = format!("{base}/repos/{}/pulls/{number}", repo.path);
            super::http::update(&url, &auth, &serde_json::json!({"state": state}), false).map(drop)
        }
        ForgeKind::GitLab => gitlab::set_open(&base, repo, c, number, open),
        ForgeKind::Bitbucket if !open => bitbucket::decline(&base, repo, c, number),
        ForgeKind::Azure => azure::set_open(&base, repo, c, number, open),
        _ => Err(unsupported(repo.kind, "Reopening")),
    }
}

/// CI checks of a commit.
pub fn checks(repo: &HostedRepo, c: &Credentials, sha: &str) -> Result<Vec<Check>> {
    if sha.trim().is_empty() {
        return Ok(Vec::new());
    }
    let base = repo.api_base();
    match repo.kind {
        ForgeKind::GitHub => github::checks(&base, repo, c, sha),
        ForgeKind::GitLab => gitlab::checks(&base, repo, c, sha),
        ForgeKind::Gitea => gitea::checks(&base, repo, c, sha),
        ForgeKind::Bitbucket => bitbucket::checks(&base, repo, c, sha),
        ForgeKind::BitbucketServer => bitbucket::server_checks(&base, c, sha),
        ForgeKind::Azure => azure::checks(&base, repo, c, sha),
    }
}

/// Starts the failed checks again; returns how many runs were restarted.
pub fn rerun_failed(repo: &HostedRepo, c: &Credentials, checks: &[Check]) -> Result<usize> {
    let mut runs: Vec<u64> = checks
        .iter()
        .filter(|c| c.state == CheckState::Failure)
        .filter_map(|c| c.run)
        .collect();
    runs.sort_unstable();
    runs.dedup();
    let base = repo.api_base();
    for run in &runs {
        match repo.kind {
            ForgeKind::GitHub => github::rerun(&base, repo, c, *run)?,
            ForgeKind::GitLab => gitlab::rerun(&base, repo, c, *run)?,
            _ => return Err(unsupported(repo.kind, "Re-running checks")),
        }
    }
    Ok(runs.len())
}

// ----- Shared parsing -----

/// Splits a `git diff` of many files (`diff --git` sections) into files.
pub fn split_diff(text: &str) -> Vec<ChangedFile> {
    let mut files = Vec::new();
    let mut section: Vec<&str> = Vec::new();
    let flush = |section: &mut Vec<&str>, files: &mut Vec<ChangedFile>| {
        if let Some(f) = parse_section(section) {
            files.push(f);
        }
        section.clear();
    };
    for line in text.lines() {
        if line.starts_with("diff --git ") && !section.is_empty() {
            flush(&mut section, &mut files);
        }
        section.push(line);
    }
    flush(&mut section, &mut files);
    files
}

fn parse_section(lines: &[&str]) -> Option<ChangedFile> {
    let header = lines.first()?.strip_prefix("diff --git ")?;
    let strip = |p: &str| {
        let p = p.trim().trim_matches('"');
        p.strip_prefix("a/")
            .or_else(|| p.strip_prefix("b/"))
            .unwrap_or(p)
            .to_owned()
    };
    // "a/x b/x": split at " b/" (paths may have spaces).
    let (mut old, mut new) = match header.find(" b/") {
        Some(i) => (strip(&header[..i]), strip(&header[i + 1..])),
        None => {
            let p = strip(header);
            (p.clone(), p)
        }
    };
    let mut kind = ChangeKind::Modified;
    let mut patch = String::new();
    let (mut additions, mut deletions) = (0, 0);
    let mut in_hunk = false;
    for line in &lines[1..] {
        if line.starts_with("@@") {
            in_hunk = true;
        }
        if in_hunk {
            match line.as_bytes().first() {
                Some(b'+') => additions += 1,
                Some(b'-') => deletions += 1,
                _ => {}
            }
            patch.push_str(line);
            patch.push('\n');
            continue;
        }
        if line.starts_with("new file") {
            kind = ChangeKind::Added;
        } else if line.starts_with("deleted file") {
            kind = ChangeKind::Deleted;
        } else if let Some(p) = line.strip_prefix("rename from ") {
            old = p.to_owned();
            kind = ChangeKind::Renamed;
        } else if let Some(p) = line.strip_prefix("rename to ") {
            new = p.to_owned();
            kind = ChangeKind::Renamed;
        } else if let Some(p) = line.strip_prefix("+++ ")
            && p != "/dev/null"
        {
            new = strip(p);
        }
    }
    Some(ChangedFile {
        old_path: (old != new).then_some(old),
        path: new,
        kind,
        patch,
        additions,
        deletions,
    })
}

/// `added`, `removed`, `renamed`… as the services name them.
fn change_kind(status: &str) -> ChangeKind {
    match status {
        "added" | "new" | "ADDED" => ChangeKind::Added,
        "removed" | "deleted" | "DELETED" => ChangeKind::Deleted,
        "renamed" | "RENAMED" | "MOVED" => ChangeKind::Renamed,
        "copied" => ChangeKind::Copied,
        _ => ChangeKind::Modified,
    }
}

/// Counts the added and removed lines of hunks.
fn count_lines(patch: &str) -> (usize, usize) {
    let mut counts = (0, 0);
    for line in patch.lines() {
        if line.starts_with("+++") || line.starts_with("---") {
            continue;
        }
        match line.as_bytes().first() {
            Some(b'+') => counts.0 += 1,
            Some(b'-') => counts.1 += 1,
            _ => {}
        }
    }
    counts
}
