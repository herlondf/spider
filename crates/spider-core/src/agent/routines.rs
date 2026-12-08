//! Suggestions the assistant makes on its own, found with git alone (no AI
//! request): worktrees and branches to clean up, a branch to review, work
//! that was never pushed, old stashes and a merge or rebase left halfway.
//! Each has a stable [`Suggestion::key`], so "don't ask again" can stick
//! until the situation changes.

use std::path::Path;

use crate::model::{BranchKind, RepoState};
use crate::{Oid, Repo, Result};

/// Which routines run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub worktrees: bool,
    pub merged_branches: bool,
    pub gone_branches: bool,
    pub review: bool,
    /// Commits not pushed for more than this many days (`None`: off).
    pub unpushed_days: Option<u32>,
    /// Stashes older than this many days (`None`: off).
    pub stash_days: Option<u32>,
    pub stopped: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            worktrees: true,
            merged_branches: true,
            gone_branches: true,
            review: true,
            unpushed_days: Some(3),
            stash_days: Some(30),
            stopped: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A linked worktree whose folder is gone (`missing`) or whose branch
    /// is merged into `base`.
    Worktree {
        path: String,
        branch: Option<String>,
        missing: bool,
        base: String,
    },
    /// Local branches whose commits are all in `base`.
    MergedBranches { base: String, branches: Vec<String> },
    /// Local branches whose upstream was deleted on the remote.
    GoneBranches(Vec<String>),
    /// The current branch has commits not reviewed yet.
    Review {
        branch: String,
        base: String,
        commits: usize,
        head: Oid,
    },
    /// Commits of `branch` not pushed to its upstream for `days`.
    Unpushed {
        branch: String,
        commits: usize,
        days: i64,
    },
    /// Stashes older than `days` (index and message).
    OldStashes {
        stashes: Vec<(usize, String)>,
        days: i64,
    },
    /// A merge, rebase, cherry-pick… waits to be continued or aborted.
    Stopped(RepoState),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// Stable while the situation is the same; "don't ask again" stores it.
    pub key: String,
    pub kind: Kind,
}

const DAY: i64 = 24 * 60 * 60;

/// Finds the suggestions for `repo`. `reviewed(branch)` is the head that was
/// last reviewed (or dismissed) for that branch. `now` in Unix seconds.
pub fn detect(
    repo: &Repo,
    opts: &Options,
    reviewed: &dyn Fn(&str) -> Option<Oid>,
    now: i64,
) -> Result<Vec<Suggestion>> {
    let mut out = Vec::new();
    let raw = repo.raw();
    let base = crate::cleanup::default_base(repo);
    let head = repo.head_branch();
    let branches = repo.branches()?;
    let merged_into = |tip: Oid, base: &str| -> bool {
        raw.revparse_single(base)
            .and_then(|o| o.peel_to_commit())
            .map(|b| b.id() == tip || raw.graph_descendant_of(b.id(), tip).unwrap_or(false))
            .unwrap_or(false)
    };

    if opts.stopped {
        let state = repo.state();
        if state != RepoState::Clean && state != RepoState::Bisect {
            out.push(Suggestion {
                key: format!("stopped:{state:?}"),
                kind: Kind::Stopped(state),
            });
        }
    }

    if opts.worktrees
        && let Some(base) = &base
    {
        for w in repo
            .worktrees()?
            .into_iter()
            .filter(|w| !w.is_main && !w.locked)
        {
            let missing = !Path::new(&w.path).exists();
            let merged = !missing
                && w.branch.as_ref().is_some_and(|b| {
                    b != base
                        && branches
                            .iter()
                            .find(|i| i.kind == BranchKind::Local && &i.name == b)
                            .and_then(|i| i.target)
                            .is_some_and(|tip| merged_into(tip, base))
                });
            if missing || merged {
                out.push(Suggestion {
                    key: format!("worktree:{}", w.path),
                    kind: Kind::Worktree {
                        path: w.path,
                        branch: w.branch,
                        missing,
                        base: base.clone(),
                    },
                });
            }
        }
    }

    if opts.merged_branches
        && let Some(base) = &base
    {
        let names: Vec<String> = crate::cleanup::merged_branches(repo, base)?
            .into_iter()
            .filter(|m| m.remote.is_none())
            .map(|m| m.name)
            .collect();
        if !names.is_empty() {
            out.push(Suggestion {
                key: format!("merged:{}", names.join(",")),
                kind: Kind::MergedBranches {
                    base: base.clone(),
                    branches: names,
                },
            });
        }
    }

    if opts.gone_branches {
        let names: Vec<String> = branches
            .iter()
            .filter(|b| b.kind == BranchKind::Local && b.missing_upstream.is_some())
            .filter(|b| Some(&b.name) != head.as_ref())
            .map(|b| b.name.clone())
            .collect();
        if !names.is_empty() {
            out.push(Suggestion {
                key: format!("gone:{}", names.join(",")),
                kind: Kind::GoneBranches(names),
            });
        }
    }

    if opts.review
        && let (Some(branch), Some(base)) = (&head, &base)
        && branch != base
        && let Some(tip) = repo.head_oid()
        && reviewed(branch) != Some(tip)
    {
        let commits = count(repo, &format!("{base}..{tip}"));
        if commits > 0 {
            out.push(Suggestion {
                key: format!("review:{branch}:{tip}"),
                kind: Kind::Review {
                    branch: branch.clone(),
                    base: base.clone(),
                    commits,
                    head: tip,
                },
            });
        }
    }

    if let Some(days) = opts.unpushed_days {
        for b in branches.iter().filter(|b| b.kind == BranchKind::Local) {
            let (Some(up), Some((ahead, _))) = (&b.upstream, b.ahead_behind) else {
                continue;
            };
            if ahead == 0 {
                continue;
            }
            // The oldest commit not pushed yet.
            let oldest = repo
                .git()
                .run(&[
                    "log",
                    "--reverse",
                    "--format=%H %ct",
                    &format!("{up}..{}", b.name),
                ])
                .ok()
                .and_then(|o| {
                    let line = o.lines().next()?.to_owned();
                    let (id, t) = line.split_once(' ')?;
                    Some((id.to_owned(), t.trim().parse::<i64>().ok()?))
                });
            let Some((id, time)) = oldest else { continue };
            let age = (now - time) / DAY;
            if age >= days as i64 {
                out.push(Suggestion {
                    key: format!("unpushed:{}:{id}", b.name),
                    kind: Kind::Unpushed {
                        branch: b.name.clone(),
                        commits: ahead,
                        days: age,
                    },
                });
            }
        }
    }

    if let Some(days) = opts.stash_days {
        let old: Vec<(usize, String, i64)> = repo
            .stashes()?
            .into_iter()
            .filter_map(|s| {
                let time = raw.find_commit(s.id).ok()?.time().seconds();
                ((now - time) / DAY >= days as i64).then_some((s.index, s.message, time))
            })
            .collect();
        if let Some(oldest) = old.iter().map(|s| s.2).min() {
            out.push(Suggestion {
                key: format!("stashes:{}", old.len()),
                kind: Kind::OldStashes {
                    days: (now - oldest) / DAY,
                    stashes: old.into_iter().map(|(i, m, _)| (i, m)).collect(),
                },
            });
        }
    }
    Ok(out)
}

fn count(repo: &Repo, range: &str) -> usize {
    repo.git()
        .run(&["rev-list", "--count", range])
        .ok()
        .and_then(|o| o.trim().parse().ok())
        .unwrap_or(0)
}
