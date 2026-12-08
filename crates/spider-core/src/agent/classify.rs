//! Which git commands the assistant may run on its own (they only read),
//! which ones wait for the user's approval (they change something), and
//! which ones it may never run (they start programs other than git, or set
//! up git to start them later).

/// What a `git` command line does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// Reads only: runs without asking.
    Read,
    /// Changes the repository (or a remote): the user approves it first.
    Write { danger: Option<Danger> },
    /// Never run; the reason is shown to the model.
    Forbidden(String),
}

/// Changes worth a red warning on the approval card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Danger {
    /// Force push, deleting or pruning remote branches.
    RemoteRewrite,
    /// `reset --hard`, `checkout -- path`, `restore`, `clean`…: drops local work.
    DropsWork,
    /// Deletes branches, stashes or reflog entries.
    DeletesRefs,
    /// Rewrites history (filter-repo, filter-branch).
    RewritesHistory,
}

/// Subcommands that only read (some have write forms checked below).
const READ: &[&str] = &[
    "status",
    "log",
    "show",
    "diff",
    "blame",
    "annotate",
    "shortlog",
    "describe",
    "rev-parse",
    "rev-list",
    "ls-files",
    "ls-tree",
    "ls-remote",
    "cat-file",
    "grep",
    "merge-base",
    "name-rev",
    "for-each-ref",
    "count-objects",
    "show-ref",
    "whatchanged",
    "range-diff",
    "check-ignore",
    "check-attr",
    "check-ref-format",
    "cherry",
    "diff-tree",
    "diff-files",
    "diff-index",
    "version",
    "show-branch",
    "verify-commit",
    "verify-tag",
    "fsck",
    "bisect-log",
];

/// Subcommands that may change something; anything else is unknown (an
/// alias could run a shell command) and refused.
const WRITE: &[&str] = &[
    "add",
    "am",
    "apply",
    "bisect",
    "branch",
    "checkout",
    "cherry-pick",
    "clean",
    "clone",
    "commit",
    "config",
    "fetch",
    "filter-repo",
    "gc",
    "init",
    "lfs",
    "merge",
    "mv",
    "notes",
    "prune",
    "pull",
    "push",
    "rebase",
    "reflog",
    "remote",
    "repack",
    "replace",
    "reset",
    "restore",
    "revert",
    "rm",
    "sparse-checkout",
    "stash",
    "submodule",
    "switch",
    "symbolic-ref",
    "tag",
    "update-index",
    "update-ref",
    "worktree",
    "maintenance",
    "format-patch",
];

/// Subcommands that start other programs or servers.
const FORBIDDEN: &[&str] = &[
    "difftool",
    "mergetool",
    "filter-branch",
    "instaweb",
    "daemon",
    "web--browse",
    "send-email",
    "imap-send",
    "credential",
    "credential-store",
    "credential-cache",
    "help",
    "gui",
    "citool",
    "gitk",
    "upload-pack",
    "receive-pack",
    "shell",
    "http-backend",
    "remote-ext",
    "hook",
];

/// Options that run programs, write files elsewhere or change how git runs.
const BAD_OPTIONS: &[&str] = &[
    "--exec",
    "--upload-pack",
    "--receive-pack",
    "--ext-diff",
    "--output",
    "--open-files-in-pager",
    "--config-env",
    "--exec-path",
    "--textconv",
    "--run",
];

/// Config keys that make git run a program later.
const BAD_CONFIG: &[&str] = &[
    "alias.",
    "core.pager",
    "core.editor",
    "core.sshcommand",
    "core.hookspath",
    "core.fsmonitor",
    "core.askpass",
    "core.gitproxy",
    "diff.external",
    "credential.",
    "sequence.editor",
    "gpg.",
    "pager.",
    "filter.",
    "merge.tool",
    "diff.tool",
    "difftool.",
    "mergetool.",
    "include.",
    "includeif.",
    "uploadpack.",
    "receivepack.",
    "remote.",
    "url.",
    "http.",
    "ssh.",
    "protocol.",
    "safe.directory",
    "init.templatedir",
    "browser.",
    "web.browser",
    "instaweb.",
    "sendemail.",
];

fn forbidden(why: &str) -> Access {
    Access::Forbidden(why.to_owned())
}

/// Classifies `git <args>` (without `git` itself).
pub fn classify(args: &[String]) -> Access {
    let Some(sub) = args.first().map(String::as_str) else {
        return forbidden("No git subcommand was given.");
    };
    if sub.starts_with('-') {
        return forbidden(
            "Global git options are not allowed; start with the subcommand (git runs in the repository already).",
        );
    }
    if FORBIDDEN.contains(&sub) {
        return forbidden("This git command starts other programs; it is not available here.");
    }
    let rest = &args[1..];
    for a in rest {
        let lower = a.to_ascii_lowercase();
        if BAD_OPTIONS
            .iter()
            .any(|o| lower == *o || lower.starts_with(&format!("{o}=")))
        {
            return forbidden(&format!(
                "The option {a} is not allowed: it runs programs or writes outside the repository."
            ));
        }
    }
    if sub == "grep" && rest.iter().any(|a| a.starts_with("-O")) {
        return forbidden("git grep -O opens files in another program; it is not available here.");
    }
    let has = |flags: &[&str]| rest.iter().any(|a| flags.contains(&a.as_str()));
    let positional = || rest.iter().filter(|a| !a.starts_with('-')).count();
    let word = |i: usize| rest.get(i).map(String::as_str);
    let write = |danger: Option<Danger>| Access::Write { danger };

    if READ.contains(&sub) {
        return Access::Read;
    }
    if !WRITE.contains(&sub) {
        return forbidden(&format!(
            "Unknown git command \"{sub}\" (it may be an alias, which can run any program); use a standard git command."
        ));
    }
    match sub {
        "branch" => {
            if has(&["-D"]) || (has(&["-d", "--delete"]) && has(&["-f", "--force"])) {
                return write(Some(Danger::DeletesRefs));
            }
            let writes = has(&[
                "-d",
                "--delete",
                "-m",
                "-M",
                "--move",
                "-c",
                "-C",
                "--copy",
                "-u",
                "--unset-upstream",
                "--edit-description",
                "-f",
                "--force",
                "-t",
                "--track",
                "--no-track",
            ]) || rest.iter().any(|a| a.starts_with("--set-upstream-to"));
            let lists = has(&["-l", "--list", "-a", "--all", "-r", "--remotes"])
                || rest.iter().any(|a| {
                    [
                        "--merged",
                        "--no-merged",
                        "--contains",
                        "--no-contains",
                        "--points-at",
                    ]
                    .iter()
                    .any(|f| a.starts_with(f))
                });
            if writes || (positional() > 0 && !lists) {
                write(None)
            } else {
                Access::Read
            }
        }
        "tag" => {
            if has(&["-d", "--delete"]) {
                return write(Some(Danger::DeletesRefs));
            }
            let lists = has(&["-l", "--list", "-n"])
                || rest
                    .iter()
                    .any(|a| a.starts_with("--contains") || a.starts_with("--points-at"));
            if positional() == 0 || lists {
                Access::Read
            } else {
                write(None)
            }
        }
        "stash" => match word(0) {
            Some("list" | "show") => Access::Read,
            Some("drop" | "clear") => write(Some(Danger::DeletesRefs)),
            _ => write(None),
        },
        "worktree" => match word(0) {
            Some("list") => Access::Read,
            Some("remove") if has(&["-f", "--force"]) => write(Some(Danger::DropsWork)),
            _ => write(None),
        },
        "remote" => match word(0) {
            None | Some("-v" | "--verbose" | "show" | "get-url") => Access::Read,
            Some("set-url") => forbidden(
                "Changing a remote's URL is not available here; use the remote's menu in the sidebar.",
            ),
            Some("prune") => write(Some(Danger::DeletesRefs)),
            _ => write(None),
        },
        "notes" => match word(0) {
            None | Some("list" | "show") => Access::Read,
            _ => write(None),
        },
        "reflog" => match word(0) {
            Some("expire" | "delete") => write(Some(Danger::DeletesRefs)),
            _ => Access::Read,
        },
        "config" => config(rest),
        "submodule" => {
            if has(&["foreach"]) {
                forbidden("git submodule foreach runs shell commands; it is not available here.")
            } else if matches!(word(0), None | Some("status" | "summary")) {
                Access::Read
            } else {
                write(None)
            }
        }
        "bisect" => match word(0) {
            Some("run") => forbidden("git bisect run starts a program; it is not available here."),
            Some("log" | "visualize" | "view") => Access::Read,
            _ => write(None),
        },
        "rebase" => {
            if has(&["-x", "-i", "--interactive"]) {
                forbidden(
                    "Interactive rebase and --exec are not available here; use the rebase planner of the app.",
                )
            } else {
                write(None)
            }
        }
        "symbolic-ref" => {
            if positional() <= 1 && !has(&["-d", "--delete"]) {
                Access::Read
            } else {
                write(None)
            }
        }
        "sparse-checkout" => match word(0) {
            Some("list") => Access::Read,
            _ => write(None),
        },
        "lfs" => match word(0) {
            Some("ls-files" | "status" | "env" | "locks" | "track") if positional() <= 1 => {
                Access::Read
            }
            _ => write(None),
        },
        "push" => {
            let force = has(&["-f", "--force", "--mirror", "--prune", "-d", "--delete"])
                || rest.iter().any(|a| {
                    a.starts_with("--force-with-lease")
                        || (!a.starts_with('-') && (a.starts_with('+') || a.starts_with(':')))
                });
            write(force.then_some(Danger::RemoteRewrite))
        }
        "reset" => write(has(&["--hard", "--merge", "--keep"]).then_some(Danger::DropsWork)),
        "clean" => write(Some(Danger::DropsWork)),
        "restore" => {
            // Only unstaging keeps the files as they are.
            let only_staged = has(&["--staged", "-S"]) && !has(&["--worktree", "-W"]);
            write((!only_staged).then_some(Danger::DropsWork))
        }
        "checkout" | "switch" => write(
            (has(&["-f", "--force", "--discard-changes", "--"]) || word(0) == Some("."))
                .then_some(Danger::DropsWork),
        ),
        "update-ref" => write(has(&["-d"]).then_some(Danger::DeletesRefs)),
        "gc" | "prune" => write(
            rest.iter()
                .any(|a| a.starts_with("--prune"))
                .then_some(Danger::DeletesRefs),
        ),
        "filter-repo" => write(Some(Danger::RewritesHistory)),
        "rm" => write(Some(Danger::DropsWork)),
        _ => write(None),
    }
}

fn config(rest: &[String]) -> Access {
    let reads = [
        "--get",
        "--get-all",
        "--get-regexp",
        "--list",
        "-l",
        "--get-urlmatch",
        "--get-color",
        "--get-colorbool",
    ];
    if rest.iter().any(|a| reads.contains(&a.as_str()))
        || matches!(rest.first().map(String::as_str), Some("get" | "list"))
    {
        return Access::Read;
    }
    let keys: Vec<String> = rest
        .iter()
        .filter(|a| !a.starts_with('-'))
        .filter(|a| !matches!(a.as_str(), "set" | "unset"))
        .map(|a| a.to_ascii_lowercase())
        .collect();
    // `git config key` alone reads the value.
    if keys.len() == 1
        && !rest.iter().any(|a| a.starts_with("--unset"))
        && rest.first().map(String::as_str) != Some("unset")
    {
        return Access::Read;
    }
    if let Some(key) = keys.first()
        && (BAD_CONFIG.iter().any(|b| key.starts_with(b))
            || key.ends_with(".cmd")
            || key.ends_with(".command")
            || key.ends_with(".program")
            || key.ends_with(".helper"))
    {
        return forbidden(&format!(
            "Setting {key} is not available here: it can make git run other programs."
        ));
    }
    Access::Write { danger: None }
}

/// The command line as shown to the user: `git commit -m 'Fix it'`.
pub fn command_line(args: &[String]) -> String {
    let parts: Vec<&str> = args.iter().map(String::as_str).collect();
    crate::cli::command_line(&parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(line: &str) -> Access {
        let args: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        classify(&args)
    }

    fn is_read(line: &str) -> bool {
        c(line) == Access::Read
    }

    fn danger(line: &str) -> Option<Danger> {
        match c(line) {
            Access::Write { danger } => danger,
            other => panic!("{line}: {other:?}"),
        }
    }

    fn is_forbidden(line: &str) -> bool {
        matches!(c(line), Access::Forbidden(_))
    }

    #[test]
    fn reading_commands_run_without_asking() {
        for line in [
            "status",
            "log --oneline -n 5",
            "show HEAD --stat",
            "diff main...topic",
            "blame -L 1,5 src/a.rs",
            "branch",
            "branch -vv",
            "branch --merged main",
            "branch --list feature/*",
            "tag",
            "tag -l v1*",
            "stash list",
            "stash show -p stash@{0}",
            "worktree list",
            "remote -v",
            "remote show origin",
            "config --get user.name",
            "config user.email",
            "config get user.name",
            "reflog",
            "notes show HEAD",
            "symbolic-ref HEAD",
            "rev-parse --abbrev-ref HEAD",
        ] {
            assert!(is_read(line), "{line}: {:?}", c(line));
        }
    }

    #[test]
    fn changes_wait_for_approval_with_warnings_for_dangerous_ones() {
        for line in [
            "commit -m Fix",
            "branch topic",
            "branch -m old new",
            "tag v1.0",
            "stash push -m wip",
            "checkout topic",
            "switch -c topic",
            "push origin topic",
            "fetch --all",
            "merge topic",
            "rebase main",
            "config user.name Ana",
            "reset --soft HEAD~1",
            "restore --staged a.txt",
        ] {
            assert_eq!(danger(line), None, "{line}");
        }
        assert_eq!(
            danger("push --force origin main"),
            Some(Danger::RemoteRewrite)
        );
        assert_eq!(
            danger("push --force-with-lease origin main"),
            Some(Danger::RemoteRewrite)
        );
        assert_eq!(danger("push origin :old"), Some(Danger::RemoteRewrite));
        assert_eq!(danger("push origin +main"), Some(Danger::RemoteRewrite));
        assert_eq!(
            danger("push --delete origin old"),
            Some(Danger::RemoteRewrite)
        );
        assert_eq!(danger("reset --hard HEAD~2"), Some(Danger::DropsWork));
        assert_eq!(danger("clean -fd"), Some(Danger::DropsWork));
        assert_eq!(danger("checkout -- a.txt"), Some(Danger::DropsWork));
        assert_eq!(danger("restore a.txt"), Some(Danger::DropsWork));
        assert_eq!(danger("branch -D old"), Some(Danger::DeletesRefs));
        assert_eq!(danger("stash drop"), Some(Danger::DeletesRefs));
        assert_eq!(danger("tag -d v1"), Some(Danger::DeletesRefs));
        assert_eq!(
            danger("filter-repo --path a"),
            Some(Danger::RewritesHistory)
        );
    }

    #[test]
    fn programs_other_than_git_are_never_run() {
        for line in [
            "",
            "-c core.pager=sh status",
            "-C /tmp status",
            "difftool",
            "mergetool",
            "filter-branch",
            "help log",
            "submodule foreach rm -rf .",
            "bisect run make",
            "rebase -x make main",
            "rebase -i main",
            "rebase --exec=make main",
            "diff --ext-diff",
            "log --output=/tmp/x",
            "fetch --upload-pack=evil origin",
            "config alias.x !sh",
            "config core.sshCommand evil",
            "config core.hooksPath /tmp",
            "config --global credential.helper store",
            "config filter.lfs.smudge evil",
            "frobnicate",
            "remote set-url origin evil",
        ] {
            assert!(is_forbidden(line), "{line}: {:?}", c(line));
        }
    }
}
