//! The file timeline: a file as it was at one of the commits of its history,
//! with the lines that changed since the commit before it in that history
//! (the older neighbour on the timeline, so stepping through the timeline
//! shows every change once).

use std::time::{Duration, Instant};

use similar::{Algorithm, DiffTag, capture_diff_slices_deadline};

use crate::model::FileCommit;
use crate::{Repo, Result};

/// Files larger than this are not shown (nor diffed).
pub const MAX_SIZE: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Same,
    Added,
    Removed,
}

/// A line of the diff between the previous revision and this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub kind: LineKind,
    pub text: String,
    /// Line number in this revision (1-based); `None` for removed lines.
    pub new_no: Option<u32>,
    /// Line number in the previous revision; `None` for added lines.
    pub old_no: Option<u32>,
}

/// What the timeline shows at one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Revision {
    /// Text: every line of both versions, in diff order.
    Text {
        lines: Vec<Line>,
        added: usize,
        removed: usize,
    },
    /// The file is not in this commit (deleted, or the path is wrong).
    Missing,
    Binary,
    TooLarge(usize),
}

impl Revision {
    /// Index (in `lines`) of the first changed line.
    pub fn first_change(&self) -> Option<usize> {
        match self {
            Revision::Text { lines, .. } => lines.iter().position(|l| l.kind != LineKind::Same),
            _ => None,
        }
    }
}

enum Content {
    Text(String),
    Missing,
    Binary,
    TooLarge(usize),
}

fn content(repo: &Repo, entry: &FileCommit) -> Result<Content> {
    let Some(bytes) = repo.file_in_commit(entry.commit.id, &entry.path)? else {
        return Ok(Content::Missing);
    };
    if bytes.len() > MAX_SIZE {
        return Ok(Content::TooLarge(bytes.len()));
    }
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return Ok(Content::Binary);
    }
    Ok(Content::Text(String::from_utf8_lossy(&bytes).into_owned()))
}

/// The file at `entries[index]` (newest first, as `Repo::file_history_at`
/// lists them), compared with `entries[index + 1]` (nothing for the oldest).
pub fn revision(repo: &Repo, entries: &[FileCommit], index: usize) -> Result<Revision> {
    let Some(entry) = entries.get(index) else {
        return Ok(Revision::Missing);
    };
    let new = match content(repo, entry)? {
        Content::Text(t) => t,
        Content::Missing => return Ok(Revision::Missing),
        Content::Binary => return Ok(Revision::Binary),
        Content::TooLarge(n) => return Ok(Revision::TooLarge(n)),
    };
    let old = match entries.get(index + 1) {
        Some(prev) => match content(repo, prev)? {
            Content::Text(t) => t,
            // Was binary or too large: show everything as added.
            _ => String::new(),
        },
        None => String::new(),
    };
    Ok(compare(&old, &new))
}

/// Line diff of two texts, every line included.
pub fn compare(old: &str, new: &str) -> Revision {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let deadline = Instant::now() + Duration::from_secs(2);
    let ops = capture_diff_slices_deadline(Algorithm::Myers, &a, &b, Some(deadline));
    let mut lines = Vec::with_capacity(a.len().max(b.len()));
    let (mut added, mut removed) = (0, 0);
    for op in ops {
        let (tag, ra, rb) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => {
                for (i, j) in ra.zip(rb) {
                    lines.push(Line {
                        kind: LineKind::Same,
                        text: b[j].to_owned(),
                        new_no: Some(j as u32 + 1),
                        old_no: Some(i as u32 + 1),
                    });
                }
            }
            _ => {
                for i in ra {
                    removed += 1;
                    lines.push(Line {
                        kind: LineKind::Removed,
                        text: a[i].to_owned(),
                        new_no: None,
                        old_no: Some(i as u32 + 1),
                    });
                }
                for j in rb {
                    added += 1;
                    lines.push(Line {
                        kind: LineKind::Added,
                        text: b[j].to_owned(),
                        new_no: Some(j as u32 + 1),
                        old_no: None,
                    });
                }
            }
        }
    }
    Revision::Text {
        lines,
        added,
        removed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestRepo;

    fn kinds(r: &Revision) -> Vec<(LineKind, &str)> {
        match r {
            Revision::Text { lines, .. } => {
                lines.iter().map(|l| (l.kind, l.text.as_str())).collect()
            }
            other => panic!("not text: {other:?}"),
        }
    }

    #[test]
    fn compare_keeps_every_line_in_order() {
        let r = compare("a\nb\nc\n", "a\nB\nc\nd\n");
        assert_eq!(
            kinds(&r),
            [
                (LineKind::Same, "a"),
                (LineKind::Removed, "b"),
                (LineKind::Added, "B"),
                (LineKind::Same, "c"),
                (LineKind::Added, "d"),
            ]
        );
        let Revision::Text {
            lines,
            added,
            removed,
        } = &r
        else {
            unreachable!()
        };
        assert_eq!((*added, *removed), (2, 1));
        assert_eq!(lines[2].new_no, Some(2));
        assert_eq!(lines[1].old_no, Some(2));
        assert_eq!(lines[4].new_no, Some(4));
        assert_eq!(r.first_change(), Some(1));
        assert_eq!(compare("x\n", "x\n").first_change(), None);
    }

    #[test]
    fn revisions_follow_renames_and_compare_with_the_older_neighbour() {
        let t = TestRepo::new();
        t.commit("old.txt", "one\ntwo\n", "first");
        t.commit("other.txt", "x\n", "unrelated");
        t.git.run(&["mv", "old.txt", "new.txt"]).unwrap();
        t.git.run(&["commit", "-q", "-m", "rename"]).unwrap();
        t.commit("new.txt", "one\n2\nthree\n", "edit");
        let repo = t.repo();
        let entries = repo.file_history_at("new.txt", "HEAD").unwrap();
        let summaries: Vec<&str> = entries.iter().map(|e| e.commit.summary.as_str()).collect();
        assert_eq!(summaries, ["edit", "rename", "first"]);

        let edit = revision(&repo, &entries, 0).unwrap();
        assert_eq!(
            kinds(&edit),
            [
                (LineKind::Same, "one"),
                (LineKind::Removed, "two"),
                (LineKind::Added, "2"),
                (LineKind::Added, "three"),
            ]
        );
        // The rename changed no line; the first commit adds them all.
        let rename = revision(&repo, &entries, 1).unwrap();
        assert_eq!(rename.first_change(), None);
        let first = revision(&repo, &entries, 2).unwrap();
        assert!(kinds(&first).iter().all(|(k, _)| *k == LineKind::Added));
        assert_eq!(revision(&repo, &entries, 3).unwrap(), Revision::Missing);
    }

    #[test]
    fn binary_files_are_not_diffed() {
        let t = TestRepo::new();
        t.write("b.bin", "a\0b");
        t.git.run(&["add", "-A"]).unwrap();
        t.git.run(&["commit", "-q", "-m", "bin"]).unwrap();
        let repo = t.repo();
        let entries = repo.file_history_at("b.bin", "HEAD").unwrap();
        assert_eq!(revision(&repo, &entries, 0).unwrap(), Revision::Binary);
    }
}
