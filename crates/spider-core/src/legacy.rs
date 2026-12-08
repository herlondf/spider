//! Data left by Spider's former name, Ferrum, moved to the current names.
//!
//! Ferrum kept restore points and backups in `refs/ferrum/…` and the stack
//! parent of a branch in `branch.<name>.ferrumParent`. Opening a repository
//! moves both to the Spider names once, so the timeline and stacks keep
//! working after the rename.

use std::path::Path;

/// The ref namespace Ferrum used.
const OLD_REFS: &str = "refs/ferrum/";
/// The ref namespace Spider uses.
const NEW_REFS: &str = "refs/spider/";
/// Ferrum's stack parent key (git config keys are case-insensitive).
const OLD_PARENT_KEY: &str = "ferrumparent";

/// The shared custom commands file Ferrum read, relative to the work tree.
pub const OLD_SHARED_COMMANDS: &str = ".ferrum/custom-commands.json";

/// What [`migrate_repo`] moved.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Migrated {
    pub refs: usize,
    pub parents: usize,
}

/// Moves Ferrum's refs and stack parents in the repository at `path` to the
/// Spider names. Refs that already exist under the new name are kept and the
/// old ones dropped. Cheap when there is nothing to move.
pub fn migrate_repo(path: &Path) -> Result<Migrated, git2::Error> {
    let repo = git2::Repository::open(path)?;
    let mut done = Migrated::default();

    let old: Vec<(String, git2::Oid)> = repo
        .references_glob(&format!("{OLD_REFS}*"))?
        .filter_map(Result::ok)
        .filter_map(|r| Some((r.name().ok()?.to_owned(), r.target()?)))
        .collect();
    for (name, oid) in old {
        let new = format!("{NEW_REFS}{}", &name[OLD_REFS.len()..]);
        if repo.find_reference(&new).is_err() {
            repo.reference(&new, oid, false, "spider: move from refs/ferrum")?;
            done.refs += 1;
        }
        repo.find_reference(&name)?.delete()?;
    }

    let mut config = repo.config()?.open_level(git2::ConfigLevel::Local)?;
    let mut old_keys = Vec::new();
    {
        let mut entries = config.entries(Some(r"^branch\..*\.ferrumparent$"))?;
        while let Some(entry) = entries.next() {
            let entry = entry?;
            if let (Ok(name), Ok(value)) = (entry.name(), entry.value()) {
                old_keys.push((name.to_owned(), value.to_owned()));
            }
        }
    }
    for (key, value) in old_keys {
        let branch = &key["branch.".len()..key.len() - OLD_PARENT_KEY.len() - 1];
        let new = format!("branch.{branch}.{}", crate::stack::PARENT_KEY);
        if config.get_string(&new).is_err() {
            config.set_str(&new, &value)?;
            done.parents += 1;
        }
        config.remove(&key)?;
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn moves_refs_and_stack_parents_once() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        git(p, &["init", "-q", "-b", "main"]);
        git(
            p,
            &[
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "one",
            ],
        );
        let head = git(p, &["rev-parse", "HEAD"]);
        git(p, &["update-ref", "refs/ferrum/restore/1/HEAD", &head]);
        git(p, &["update-ref", "refs/ferrum/backup/main/1", &head]);
        git(p, &["config", "branch.feat/a.ferrumParent", "main"]);

        let done = migrate_repo(p).unwrap();
        assert_eq!(
            done,
            Migrated {
                refs: 2,
                parents: 1
            }
        );
        assert_eq!(git(p, &["rev-parse", "refs/spider/restore/1/HEAD"]), head);
        assert_eq!(git(p, &["rev-parse", "refs/spider/backup/main/1"]), head);
        assert_eq!(git(p, &["for-each-ref", "refs/ferrum/"]), "");
        assert_eq!(
            git(
                p,
                &[
                    "config",
                    &format!("branch.feat/a.{}", crate::stack::PARENT_KEY)
                ]
            ),
            "main"
        );
        assert!(
            Command::new("git")
                .args(["config", "branch.feat/a.ferrumParent"])
                .current_dir(p)
                .status()
                .unwrap()
                .code()
                == Some(1)
        );

        assert_eq!(migrate_repo(p).unwrap(), Migrated::default());
    }
}
