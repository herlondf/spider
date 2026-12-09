//! Branch intent: a Markdown plan per branch ("what this branch is for",
//! with a checklist), kept in git notes so it can be pushed and fetched.
//!
//! Notes annotate objects, not branches. To follow a branch through new
//! commits, amends and rebases, the note is attached to a blob that names
//! the branch: the object id of `spider-intent\nrefs/heads/NAME\n`. That
//! id only depends on the name, so the note stays with the branch whatever
//! happens to its commits. Renaming the branch moves the note; deleting it
//! removes the note (still in the history of the notes ref).
//!
//! The notes live in [`NOTES_REF`]. Sharing fetches the remote's notes into
//! `refs/notes/remotes/REMOTE/…` and merges them (`git notes merge -s
//! union`, so concurrent edits keep both texts), then pushes.

use std::collections::HashMap;

use git2::{ObjectType, Oid};

use crate::cli::Git;
use crate::{Error, Repo, Result};

/// The notes ref holding the intents.
pub const NOTES_REF: &str = "refs/notes/spider-intent";
/// First line of the blobs the notes are attached to.
const KEY_PREFIX: &str = "spider-intent";

fn key_text(branch: &str) -> String {
    format!("{KEY_PREFIX}\nrefs/heads/{branch}\n")
}

/// The object the intent of `branch` is attached to.
pub fn key(branch: &str) -> Oid {
    Oid::hash_object(ObjectType::Blob, key_text(branch).as_bytes()).unwrap_or(Oid::ZERO_SHA1)
}

/// Where a remote's intents are fetched to.
pub fn remote_ref(remote: &str) -> String {
    let leaf = NOTES_REF.trim_start_matches("refs/notes/");
    format!("refs/notes/remotes/{remote}/{leaf}")
}

fn read_raw(repo: &git2::Repository, branch: &str) -> Option<String> {
    let note = repo.find_note(Some(NOTES_REF), key(branch)).ok()?;
    let text = String::from_utf8_lossy(note.message_bytes()).into_owned();
    (!text.trim().is_empty()).then_some(text)
}

/// The intent of a local branch.
pub fn read(repo: &Repo, branch: &str) -> Option<String> {
    read_raw(repo.raw(), branch)
}

/// The intents of the given branches, by name.
pub fn read_all<'a>(
    repo: &Repo,
    branches: impl Iterator<Item = &'a str>,
) -> HashMap<String, String> {
    let raw = repo.raw();
    if raw.find_reference(NOTES_REF).is_err() {
        return HashMap::new();
    }
    branches
        .filter_map(|b| read_raw(raw, b).map(|t| (b.to_owned(), t)))
        .collect()
}

/// The intent of `branch` in the repository at `git`'s folder (for code
/// that only has a `Git`, like prompts).
pub fn read_at(git: &Git, branch: &str) -> Option<String> {
    let repo = git2::Repository::discover(git.dir()).ok()?;
    read_raw(&repo, branch)
}

fn signature(repo: &git2::Repository) -> Result<git2::Signature<'static>> {
    Ok(repo
        .signature()
        .or_else(|_| git2::Signature::now("Spider", "spider@localhost"))?)
}

/// Saves the intent of `branch`; empty text removes it.
pub fn write(git: &Git, branch: &str, text: &str) -> Result<()> {
    if text.trim().is_empty() {
        return remove(git, branch);
    }
    let repo = git2::Repository::discover(git.dir())?;
    // The note's object is written too, so `git notes` and fsck see it.
    let key = repo.blob(key_text(branch).as_bytes())?;
    let sig = signature(&repo)?;
    let mut text = text.trim_end().to_owned();
    text.push('\n');
    repo.note(&sig, &sig, Some(NOTES_REF), key, &text, true)?;
    Ok(())
}

/// Removes the intent of `branch` (nothing to do when it has none).
pub fn remove(git: &Git, branch: &str) -> Result<()> {
    let repo = git2::Repository::discover(git.dir())?;
    if repo.find_note(Some(NOTES_REF), key(branch)).is_err() {
        return Ok(());
    }
    let sig = signature(&repo)?;
    repo.note_delete(key(branch), Some(NOTES_REF), &sig, &sig)?;
    Ok(())
}

/// Moves the intent of a renamed branch. Errors are ignored by callers: a
/// rename must not fail because of its plan.
pub fn rename(git: &Git, old: &str, new: &str) -> Result<()> {
    let Some(text) = read_at(git, old) else {
        return Ok(());
    };
    write(git, new, &text)?;
    remove(git, old)
}

/// Fetches a remote's intents and merges them into ours. Returns `false`
/// when the remote has none.
pub fn fetch(git: &Git, remote: &str, progress: &mut dyn FnMut(&str)) -> Result<bool> {
    let tracking = remote_ref(remote);
    let spec = format!("+{NOTES_REF}:{tracking}");
    // Asked first: git's "couldn't find remote ref" is translated.
    if git
        .run(&["ls-remote", remote, NOTES_REF])?
        .trim()
        .is_empty()
    {
        return Ok(false);
    }
    git.run_streaming(&["fetch", "--progress", remote, &spec], |l| progress(l))?;
    let repo = git2::Repository::discover(git.dir())?;
    let theirs = repo.refname_to_id(&tracking)?;
    match repo.refname_to_id(NOTES_REF) {
        Err(_) => {
            repo.reference(NOTES_REF, theirs, true, "spider: fetch intents")?;
        }
        Ok(ours) if ours == theirs || repo.graph_descendant_of(ours, theirs)? => {}
        Ok(_) => {
            git.run(&[
                "-c",
                "user.name=Spider",
                "-c",
                "user.email=spider@localhost",
                "notes",
                &format!("--ref={NOTES_REF}"),
                "merge",
                "-q",
                "-s",
                "union",
                &tracking,
            ])?;
        }
    }
    Ok(true)
}

/// Pushes our intents to a remote, merging the remote's first.
pub fn push(git: &Git, remote: &str, progress: &mut dyn FnMut(&str)) -> Result<()> {
    fetch(git, remote, progress)?;
    let repo = git2::Repository::discover(git.dir())?;
    if repo.find_reference(NOTES_REF).is_err() {
        return Err(Error::Other("There are no branch intents to push.".into()));
    }
    let spec = format!("{NOTES_REF}:{NOTES_REF}");
    git.run_streaming(&["push", "--progress", remote, &spec], |l| progress(l))?;
    Ok(())
}

/// Items of the Markdown checklist (`- [ ]` / `- [x]`): (done, total).
pub fn checklist(text: &str) -> (usize, usize) {
    let mut done = 0;
    let mut total = 0;
    for line in text.lines() {
        let l = line.trim_start();
        let rest = l
            .strip_prefix("- ")
            .or_else(|| l.strip_prefix("* "))
            .or_else(|| l.strip_prefix("+ "))
            .or_else(|| {
                let digits = l.find(|c: char| !c.is_ascii_digit())?;
                (digits > 0)
                    .then(|| l[digits..].strip_prefix(". "))
                    .flatten()
            });
        let Some(rest) = rest else { continue };
        // An empty item (the template's "- [ ] ") is not a task yet.
        if rest.get(3..).is_none_or(|t| t.trim().is_empty()) {
            continue;
        }
        if rest.starts_with("[ ]") {
            total += 1;
        } else if rest.starts_with("[x]") || rest.starts_with("[X]") {
            total += 1;
            done += 1;
        }
    }
    (done, total)
}

/// A one-line title: the first heading, or else the first line.
pub fn title(text: &str) -> String {
    let lines = || text.lines().map(str::trim).filter(|l| !l.is_empty());
    let heading = lines().find(|l| l.starts_with('#'));
    let line = heading.or_else(|| lines().next()).unwrap_or_default();
    line.trim_start_matches('#').trim().to_owned()
}

/// Ticks or unticks the `n`th checklist item (0-based).
pub fn toggle(text: &str, n: usize) -> String {
    let mut seen = 0;
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let mut l = line.to_owned();
        if checklist(line).1 == 1 {
            if seen == n {
                if let Some(i) = l.find("[ ]") {
                    l.replace_range(i..i + 3, "[x]");
                } else if let Some(i) = l.find("[x]").or_else(|| l.find("[X]")) {
                    l.replace_range(i..i + 3, "[ ]");
                }
            }
            seen += 1;
        }
        out.push(l);
    }
    let mut s = out.join("\n");
    if text.ends_with('\n') {
        s.push('\n');
    }
    s
}

/// What a new intent starts with, with the section titles in the UI's
/// language.
pub fn template(goal: &str, plan: &str, out_of_scope: &str) -> String {
    format!("## {goal}\n\n\n\n## {plan}\n\n- [ ] \n\n## {out_of_scope}\n\n")
}

/// `text` without checklist items that have no text yet (for previews).
pub fn without_empty_items(text: &str) -> String {
    let mut out: Vec<&str> = text
        .lines()
        .filter(|l| {
            let t = l.trim();
            !matches!(t, "- [ ]" | "* [ ]" | "+ [ ]" | "- [x]" | "- [X]")
        })
        .collect();
    if text.ends_with('\n') {
        out.push("");
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestRepo;

    #[test]
    fn follows_the_branch_through_commits_rebase_and_rename() {
        let t = TestRepo::new();
        t.commit("a.txt", "a", "first");
        t.git.run(&["switch", "-q", "-c", "feature"]).unwrap();
        let plan = "# Add login\n\n- [x] form\n- [ ] tests\n";
        write(&t.git, "feature", plan).unwrap();
        assert_eq!(read(&t.repo(), "feature").as_deref(), Some(plan));

        // Headings survive (no comment stripping).
        t.commit("b.txt", "b", "work");
        t.git.run(&["switch", "-q", "main"]).unwrap();
        t.commit("c.txt", "c", "main moves");
        t.git.run(&["switch", "-q", "feature"]).unwrap();
        t.git.run(&["rebase", "-q", "main"]).unwrap();
        t.git
            .run(&["commit", "-q", "--amend", "-m", "work again"])
            .unwrap();
        assert_eq!(read(&t.repo(), "feature").as_deref(), Some(plan));
        let all = read_all(&t.repo(), ["main", "feature"].into_iter());
        assert_eq!(all.len(), 1);

        // `git notes` sees it too.
        let shown = t
            .git
            .run(&[
                "notes",
                &format!("--ref={NOTES_REF}"),
                "show",
                &key("feature").to_string(),
            ])
            .unwrap();
        assert_eq!(shown, plan);

        crate::ops::rename_branch(&t.git, "feature", "login").unwrap();
        assert_eq!(read(&t.repo(), "feature"), None);
        assert_eq!(read(&t.repo(), "login").as_deref(), Some(plan));

        t.git.run(&["switch", "-q", "main"]).unwrap();
        crate::ops::delete_branch(&t.git, "login", true).unwrap();
        assert_eq!(read(&t.repo(), "login"), None);

        write(&t.git, "main", "x").unwrap();
        write(&t.git, "main", "  ").unwrap();
        assert_eq!(read(&t.repo(), "main"), None);
    }

    #[test]
    fn push_and_fetch_merge_intents() {
        let server = TestRepo::new();
        server.commit("a.txt", "a", "first");
        let a = TestRepo::new();
        a.git
            .run(&["remote", "add", "origin", &server.path().to_string_lossy()])
            .unwrap();
        a.git.run(&["fetch", "-q", "origin"]).unwrap();
        let b = TestRepo::new();
        b.git
            .run(&["remote", "add", "origin", &server.path().to_string_lossy()])
            .unwrap();

        // Nothing on the remote yet.
        assert!(!fetch(&b.git, "origin", &mut |_| {}).unwrap());

        write(&a.git, "feature", "plan from a").unwrap();
        push(&a.git, "origin", &mut |_| {}).unwrap();
        assert!(fetch(&b.git, "origin", &mut |_| {}).unwrap());
        assert_eq!(read(&b.repo(), "feature").as_deref(), Some("plan from a\n"));

        // Both sides change other branches: the merge keeps all.
        write(&b.git, "other", "plan from b").unwrap();
        write(&a.git, "third", "another from a").unwrap();
        push(&a.git, "origin", &mut |_| {}).unwrap();
        push(&b.git, "origin", &mut |_| {}).unwrap();
        fetch(&a.git, "origin", &mut |_| {}).unwrap();
        let all = read_all(&a.repo(), ["feature", "other", "third"].into_iter());
        assert_eq!(all.len(), 3, "{all:?}");
    }

    #[test]
    fn checklist_title_and_toggle() {
        let text = "# Title here\n- [ ] one\n* [x] two\n1. [X] three\n- plain\n- [ ] \n";
        assert_eq!(checklist(text), (2, 3));
        assert!(!without_empty_items(text).contains("- [ ] \n"));
        assert_eq!(title(text), "Title here");
        assert_eq!(title("\n first line\nsecond"), "first line");
        let t = toggle(text, 0);
        assert_eq!(checklist(&t), (3, 3));
        let t = toggle(&t, 1);
        assert!(t.contains("* [ ] two"));
        assert!(t.ends_with('\n'));
    }
}
