//! The assistant's tools: what the model sees ([`specs`]), what each call
//! becomes ([`plan`]) and running the calls that only read ([`Toolbox`]).

use std::path::{Component, Path};

use serde_json::{Value, json};

use super::classify::{self, Access, Danger};
use crate::ai::chat::{Tool, ToolCall};
use crate::cli::Git;

/// Most bytes of one tool result sent back to the model.
pub const MAX_OUTPUT: usize = 24 * 1024;

fn tool(name: &str, description: &str, schema: Value) -> Tool {
    Tool {
        name: name.into(),
        description: description.into(),
        schema,
    }
}

fn object(props: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": props,
        "required": required,
        "additionalProperties": false,
    })
}

/// The tools offered to models that can call them.
pub fn specs() -> Vec<Tool> {
    vec![
        tool(
            "git_status",
            "The current branch, its upstream and the changed, staged and untracked files.",
            object(json!({}), &[]),
        ),
        tool(
            "git_log",
            "Commits (hash, date, author, subject), newest first.",
            object(
                json!({
                    "rev": {"type": "string", "description": "Revision or range, e.g. main..topic. Default: HEAD."},
                    "path": {"type": "string", "description": "Only commits touching this path."},
                    "author": {"type": "string"},
                    "grep": {"type": "string", "description": "Only commits whose message matches."},
                    "since": {"type": "string", "description": "e.g. 2 weeks ago, 2026-01-01"},
                    "max": {"type": "integer", "description": "At most this many commits (default 30, up to 200)."}
                }),
                &[],
            ),
        ),
        tool(
            "git_show",
            "A commit's message, changed files and patch (optionally of one path).",
            object(
                json!({
                    "rev": {"type": "string"},
                    "path": {"type": "string"},
                    "stat_only": {"type": "boolean", "description": "Only the list of changed files."}
                }),
                &["rev"],
            ),
        ),
        tool(
            "git_diff",
            "A diff: local changes (default), staged changes, or between two revisions.",
            object(
                json!({
                    "from": {"type": "string"},
                    "to": {"type": "string"},
                    "staged": {"type": "boolean"},
                    "path": {"type": "string"},
                    "stat_only": {"type": "boolean"}
                }),
                &[],
            ),
        ),
        tool(
            "list_refs",
            "Branches (with upstream and ahead/behind), tags, stashes, worktrees or remotes.",
            object(
                json!({
                    "kind": {"type": "string", "enum": ["branches", "tags", "stashes", "worktrees", "remotes"]}
                }),
                &["kind"],
            ),
        ),
        tool(
            "git_blame",
            "Who last changed each line of a file (optionally a line range, at a revision).",
            object(
                json!({
                    "path": {"type": "string"},
                    "start": {"type": "integer"},
                    "end": {"type": "integer"},
                    "rev": {"type": "string"}
                }),
                &["path"],
            ),
        ),
        tool(
            "read_file",
            "Lines of a file in the working tree.",
            object(
                json!({
                    "path": {"type": "string"},
                    "start": {"type": "integer", "description": "First line (1-based)."},
                    "lines": {"type": "integer", "description": "How many lines (default 200, up to 1000)."}
                }),
                &["path"],
            ),
        ),
        tool(
            "search_history",
            "Commits whose message, changes or paths match a text.",
            object(
                json!({
                    "query": {"type": "string"},
                    "in": {"type": "string", "enum": ["message", "changes", "path"]},
                    "max": {"type": "integer"}
                }),
                &["query"],
            ),
        ),
        tool(
            "git",
            "Runs any standard git command in the repository (arguments without `git`, no shell). Reading commands run at once; commands that change something are shown to the user, who approves or declines each one (a restore point is taken first). Programs other than git, aliases and options that start programs are refused.",
            object(
                json!({
                    "args": {"type": "array", "items": {"type": "string"}, "minItems": 1},
                    "reason": {"type": "string", "description": "One sentence for the user: why this command."}
                }),
                &["args", "reason"],
            ),
        ),
        tool(
            "review_branch",
            "Opens Spider's AI code review of a branch against its base, in a window the user reads.",
            object(
                json!({
                    "branch": {"type": "string"},
                    "base": {"type": "string"}
                }),
                &["branch"],
            ),
        ),
        tool(
            "create_pull_request",
            "Opens the new pull request dialog for the current branch with this title and description; the user checks it and creates it.",
            object(
                json!({
                    "title": {"type": "string"},
                    "body": {"type": "string"}
                }),
                &["title", "body"],
            ),
        ),
    ]
}

/// Something only the app can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppAction {
    Review {
        branch: String,
        base: Option<String>,
    },
    PullRequest {
        title: String,
        body: String,
    },
}

/// What a call becomes.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// Runs now (reads only); the result goes straight back.
    Read(Vec<String>),
    /// A file of the working tree.
    ReadFile {
        path: String,
        start: usize,
        lines: usize,
    },
    /// Waits for the user's approval.
    Write {
        args: Vec<String>,
        reason: String,
        danger: Option<Danger>,
    },
    App(AppAction),
    /// Answered with this error at once.
    Refuse(String),
}

fn text<'a>(input: &'a Value, key: &str) -> Option<&'a str> {
    input[key].as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn number(input: &Value, key: &str) -> Option<u64> {
    input[key].as_u64()
}

fn flag(input: &Value, key: &str) -> bool {
    input[key].as_bool().unwrap_or(false)
}

/// Revisions and paths must not look like options (`--output=…`).
fn safe(value: &str) -> Result<&str, String> {
    if value.starts_with('-') {
        Err(format!(
            "\"{value}\" looks like an option; give a revision or path."
        ))
    } else {
        Ok(value)
    }
}

/// A path inside the working tree, relative, without `..`.
fn safe_path(value: &str) -> Result<&str, String> {
    let p = Path::new(value);
    // `has_root` also catches `/etc/passwd` and `\\x` on Windows, which are
    // not absolute there (no drive) but still leave the repository.
    if p.is_absolute()
        || p.has_root()
        || value.starts_with(['/', '\\'])
        || p.components()
            .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
    {
        return Err(format!(
            "\"{value}\" is outside the repository; use a path relative to its root."
        ));
    }
    safe(value)
}

/// Turns a call into what to do. Calls with `invalid` input are refused.
pub fn plan(call: &ToolCall) -> Plan {
    if let Some(why) = &call.invalid {
        return Plan::Refuse(why.clone());
    }
    match plan_inner(call) {
        Ok(p) => p,
        Err(e) => Plan::Refuse(e),
    }
}

fn plan_inner(call: &ToolCall) -> Result<Plan, String> {
    let i = &call.input;
    let s = |v: &str| v.to_owned();
    Ok(match call.name.as_str() {
        "git_status" => Plan::Read(
            ["status", "--branch", "--short", "--untracked-files=normal"]
                .map(s)
                .to_vec(),
        ),
        "git_log" => {
            let max = number(i, "max").unwrap_or(30).clamp(1, 200);
            let mut a = vec![
                s("log"),
                format!("-n{max}"),
                s("--date=short"),
                s("--format=%h %ad %an%d %s"),
            ];
            if let Some(v) = text(i, "author") {
                a.push(format!("--author={v}"));
            }
            if let Some(v) = text(i, "grep") {
                a.push(format!("--grep={v}"));
                a.push(s("-i"));
            }
            if let Some(v) = text(i, "since") {
                a.push(format!("--since={v}"));
            }
            a.push(s(safe(text(i, "rev").unwrap_or("HEAD"))?));
            if let Some(p) = text(i, "path") {
                a.extend([s("--"), s(safe_path(p)?)]);
            }
            Plan::Read(a)
        }
        "git_show" => {
            let rev = safe(text(i, "rev").ok_or("rev is required")?)?;
            let mut a = vec![s("show"), s("--format=fuller"), s("--stat")];
            if !flag(i, "stat_only") {
                a.push(s("--patch"));
            }
            a.push(s(rev));
            if let Some(p) = text(i, "path") {
                a.extend([s("--"), s(safe_path(p)?)]);
            }
            Plan::Read(a)
        }
        "git_diff" => {
            let mut a = vec![s("diff")];
            if flag(i, "stat_only") {
                a.push(s("--stat"));
            }
            if flag(i, "staged") {
                a.push(s("--cached"));
            }
            if let Some(f) = text(i, "from") {
                a.push(s(safe(f)?));
            }
            if let Some(t) = text(i, "to") {
                a.push(s(safe(t)?));
            }
            if let Some(p) = text(i, "path") {
                a.extend([s("--"), s(safe_path(p)?)]);
            }
            Plan::Read(a)
        }
        "list_refs" => Plan::Read(match text(i, "kind").unwrap_or("branches") {
            "branches" => ["branch", "-a", "-vv"].map(s).to_vec(),
            "tags" => [
                "tag",
                "-l",
                "--sort=-creatordate",
                "--format=%(refname:short) %(creatordate:short) %(subject)",
            ]
            .map(s)
            .to_vec(),
            "stashes" => ["stash", "list", "--date=short"].map(s).to_vec(),
            "worktrees" => ["worktree", "list"].map(s).to_vec(),
            "remotes" => ["remote", "-v"].map(s).to_vec(),
            other => return Err(format!("Unknown kind {other}.")),
        }),
        "git_blame" => {
            let path = safe_path(text(i, "path").ok_or("path is required")?)?;
            let mut a = vec![s("blame"), s("--date=short")];
            if let Some(start) = number(i, "start") {
                let end = number(i, "end").unwrap_or(start + 40).max(start);
                a.push(format!("-L{start},{end}"));
            }
            if let Some(rev) = text(i, "rev") {
                a.push(s(safe(rev)?));
            }
            a.extend([s("--"), s(path)]);
            Plan::Read(a)
        }
        "read_file" => Plan::ReadFile {
            path: safe_path(text(i, "path").ok_or("path is required")?)?.to_owned(),
            start: number(i, "start").unwrap_or(1).max(1) as usize,
            lines: number(i, "lines").unwrap_or(200).clamp(1, 1000) as usize,
        },
        "search_history" => {
            let q = text(i, "query").ok_or("query is required")?;
            let max = number(i, "max").unwrap_or(30).clamp(1, 200);
            let mut a = vec![
                s("log"),
                s("--all"),
                format!("-n{max}"),
                s("--date=short"),
                s("--format=%h %ad %an %s"),
            ];
            match text(i, "in").unwrap_or("message") {
                "changes" => a.push(format!("-S{q}")),
                "path" => a.extend([s("--"), format!("*{}*", safe_path(q)?)]),
                _ => a.extend([format!("--grep={q}"), s("-i")]),
            }
            Plan::Read(a)
        }
        "git" => {
            let args: Vec<String> = i["args"]
                .as_array()
                .ok_or("args must be a list of strings")?
                .iter()
                .map(|v| v.as_str().map(str::to_owned).ok_or("args must be strings"))
                .collect::<Result<_, _>>()?;
            let args: Vec<String> = match args.first().map(String::as_str) {
                Some("git") => args[1..].to_vec(),
                _ => args,
            };
            match classify::classify(&args) {
                Access::Read => Plan::Read(args),
                Access::Write { danger } => Plan::Write {
                    args,
                    reason: text(i, "reason").unwrap_or_default().to_owned(),
                    danger,
                },
                Access::Forbidden(why) => return Err(why),
            }
        }
        "review_branch" => Plan::App(AppAction::Review {
            branch: safe(text(i, "branch").ok_or("branch is required")?)?.to_owned(),
            base: text(i, "base").map(safe).transpose()?.map(str::to_owned),
        }),
        "create_pull_request" => Plan::App(AppAction::PullRequest {
            title: text(i, "title").ok_or("title is required")?.to_owned(),
            body: i["body"].as_str().unwrap_or_default().to_owned(),
        }),
        other => return Err(format!("Unknown tool {other}.")),
    })
}

/// Runs the reading calls of one repository.
pub struct Toolbox {
    pub git: Git,
    /// Masks secrets in what goes back to the model.
    pub redact: Box<dyn Fn(&str) -> String + Send>,
    pub max_output: usize,
}

impl Toolbox {
    pub fn new(git: Git) -> Self {
        Self {
            git,
            redact: Box::new(str::to_owned),
            max_output: MAX_OUTPUT,
        }
    }

    /// The output of a read (`is_error` when it failed).
    pub fn read(&self, plan: &Plan) -> (String, bool) {
        let result = match plan {
            Plan::Read(args) => {
                let parts: Vec<&str> = args.iter().map(String::as_str).collect();
                self.git.run(&parts).map_err(|e| e.to_string())
            }
            Plan::ReadFile { path, start, lines } => self.read_file(path, *start, *lines),
            _ => Err("not a reading call".into()),
        };
        self.finish(result)
    }

    /// Caps and masks a result.
    pub fn finish(&self, result: Result<String, String>) -> (String, bool) {
        let (text, is_error) = match result {
            Ok(t) if t.trim().is_empty() => ("(no output)".to_owned(), false),
            Ok(t) => (t, false),
            Err(e) => (e, true),
        };
        let (capped, cut) = crate::ai::cap(&(self.redact)(&text), self.max_output);
        let text = if cut {
            format!("{capped}\n[output cut at {} KB]", self.max_output / 1024)
        } else {
            capped
        };
        (text, is_error)
    }

    fn read_file(&self, path: &str, start: usize, lines: usize) -> Result<String, String> {
        let root = self.git.dir();
        let full = root.join(path);
        let real = full.canonicalize().map_err(|e| format!("{path}: {e}"))?;
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        if !real.starts_with(&root) {
            return Err(format!("{path} is outside the repository."));
        }
        let bytes = std::fs::read(&real).map_err(|e| format!("{path}: {e}"))?;
        if bytes.iter().take(8000).any(|&b| b == 0) {
            return Err(format!("{path} is a binary file."));
        }
        let text = String::from_utf8_lossy(&bytes);
        let total = text.lines().count();
        let mut out: String = text
            .lines()
            .enumerate()
            .skip(start - 1)
            .take(lines)
            .map(|(n, l)| format!("{:>5}  {l}\n", n + 1))
            .collect();
        if start - 1 + lines < total {
            out.push_str(&format!("[{total} lines in all]\n"));
        }
        Ok(out)
    }
}
