use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::routines::{self, Kind, Options};
use super::tools::{AppAction, Plan, Toolbox};
use super::*;
use crate::ai::chat::Part;
use crate::testutil::TestRepo;

/// A fake Ollama server: answers each request with `route(body)` as NDJSON
/// lines and keeps the request bodies.
fn serve(
    route: impl Fn(&Value) -> Vec<Value> + Send + 'static,
) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let mut len = 0;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = h.trim_end().split_once(':')
                    && k.eq_ignore_ascii_case("content-length")
                {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; len];
            let _ = reader.read_exact(&mut body);
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let lines = route(&body);
            log.lock().unwrap().push(body);
            let head = "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(head.as_bytes());
            for l in lines {
                let _ = stream.write_all(format!("{l}\n").as_bytes());
            }
        }
    });
    (base, seen)
}

fn calls(list: Value) -> Vec<Value> {
    vec![
        json!({"message": {"role": "assistant", "content": "", "tool_calls": list}, "done": false}),
        json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop"}),
    ]
}

fn say(text: &str) -> Vec<Value> {
    vec![
        json!({"message": {"role": "assistant", "content": text}, "done": false}),
        json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop"}),
    ]
}

fn provider(base: &str) -> Provider {
    Provider::Ollama {
        url: base.to_owned(),
        model: "qwen".into(),
    }
}

fn tool_messages(body: &Value) -> Vec<String> {
    body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "tool")
        .map(|m| m["content"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn reads_run_at_once_and_changes_wait_for_the_user() {
    let t = TestRepo::new();
    t.commit("a.txt", "one\n", "First");
    t.write("b.txt", "new\n");
    let (base, seen) = serve(|body| {
        let tools = tool_messages(body);
        if tools.is_empty() {
            calls(json!([
                {"function": {"name": "git_status", "arguments": {}}},
                {"function": {"name": "git", "arguments": {"args": ["add", "b.txt"], "reason": "Stage the new file"}}},
                {"function": {"name": "git", "arguments": {"args": ["difftool"], "reason": "x"}}},
            ]))
        } else {
            say("Staged b.txt.")
        }
    });
    let mut agent = Agent::new("You help with git.");
    agent.say("Stage the new file");
    let toolbox = Toolbox::new(t.git.clone());
    let mut ran = Vec::new();
    let mut text = String::new();
    let out = run(
        &mut agent,
        &provider(&base),
        &toolbox,
        &AtomicBool::new(false),
        &mut |e| match e {
            Event::Text(s) => text.push_str(s),
            Event::ToolRan {
                call,
                output,
                is_error,
            } => ran.push((call.name.clone(), output.to_owned(), is_error)),
            Event::Turn => {}
        },
    )
    .unwrap();

    // The status ran; difftool was refused; `git add` waits.
    assert_eq!(ran.len(), 2);
    assert_eq!(ran[0].0, "git_status");
    assert!(ran[0].1.contains("?? b.txt"), "{}", ran[0].1);
    assert!(!ran[0].2);
    assert!(ran[1].2, "difftool is refused");
    let Outcome::Waiting(pending) = out else {
        panic!("{out:?}")
    };
    assert_eq!(pending.len(), 1);
    assert_eq!(
        pending[0].plan,
        Plan::Write {
            args: vec!["add".into(), "b.txt".into()],
            reason: "Stage the new file".into(),
            danger: None,
        }
    );
    assert!(agent.waiting());
    assert!(!agent.ready());
    assert_eq!(seen.lock().unwrap().len(), 1);

    // The app ran it after the user approved: every result goes back in
    // one message, in the order of the calls.
    assert!(agent.resolve(&pending[0].call_id, "(no output)", false));
    let results = &agent.messages.last().unwrap().parts;
    assert_eq!(results.len(), 3);
    assert!(results.iter().all(|p| matches!(p, Part::ToolResult { .. })));
    assert!(agent.ready());

    let out = run(
        &mut agent,
        &provider(&base),
        &toolbox,
        &AtomicBool::new(false),
        &mut |e| {
            if let Event::Text(s) = e {
                text.push_str(s)
            }
        },
    )
    .unwrap();
    assert_eq!(out, Outcome::Done(chat::Stop::EndTurn));
    assert_eq!(text, "Staged b.txt.");
    let second = seen.lock().unwrap()[1].clone();
    let tools = tool_messages(&second);
    assert_eq!(tools.len(), 3);
    assert!(tools[0].contains("?? b.txt"));
    assert_eq!(tools[1], "(no output)");
    assert!(tools[2].contains("starts other programs"), "{}", tools[2]);
}

#[test]
fn declined_and_cancelled_calls_still_get_an_answer() {
    let mut agent = Agent::new("s");
    agent.say("hi");
    agent.messages.push(ChatMessage {
        role: Role::Assistant,
        parts: vec![
            Part::ToolCall(ToolCall {
                id: "a".into(),
                name: "git".into(),
                input: json!({}),
                invalid: None,
            }),
            Part::ToolCall(ToolCall {
                id: "b".into(),
                name: "git".into(),
                input: json!({}),
                invalid: None,
            }),
        ],
    });
    agent.calls = vec![("a".into(), None), ("b".into(), None)];
    assert!(!agent.resolve("a", "The user declined to run this command.", true));
    assert!(agent.waiting());
    agent.cancel_waiting();
    assert!(!agent.waiting());
    let Part::ToolResult { id, is_error, .. } = &agent.messages.last().unwrap().parts[1] else {
        panic!()
    };
    assert_eq!((id.as_str(), *is_error), ("b", true));
}

#[test]
fn tools_plan_safe_commands_only() {
    let call = |name: &str, input: Value| ToolCall {
        id: "1".into(),
        name: name.into(),
        input,
        invalid: None,
    };
    assert!(matches!(
        tools::plan(&call("git_show", json!({"rev": "--output=/tmp/x"}))),
        Plan::Refuse(_)
    ));
    assert!(matches!(
        tools::plan(&call("read_file", json!({"path": "../secret"}))),
        Plan::Refuse(_)
    ));
    assert!(matches!(
        tools::plan(&call("read_file", json!({"path": "/etc/passwd"}))),
        Plan::Refuse(_)
    ));
    assert!(matches!(
        tools::plan(&call("read_file", json!({"path": "\\\\server\\share"}))),
        Plan::Refuse(_)
    ));
    assert_eq!(
        tools::plan(&call(
            "git",
            json!({"args": ["git", "log", "-1"], "reason": "r"})
        )),
        Plan::Read(vec!["log".into(), "-1".into()])
    );
    assert_eq!(
        tools::plan(&call("review_branch", json!({"branch": "topic"}))),
        Plan::App(AppAction::Review {
            branch: "topic".into(),
            base: None
        })
    );
    let mut bad = call("git_status", json!({}));
    bad.invalid = Some("unknown tool".into());
    assert_eq!(tools::plan(&bad), Plan::Refuse("unknown tool".into()));
}

#[test]
fn read_file_stays_in_the_repository_and_numbers_lines() {
    let t = TestRepo::new();
    t.commit("src/a.txt", "one\ntwo\nthree\n", "First");
    let tb = Toolbox::new(t.git.clone());
    let (out, err) = tb.read(&Plan::ReadFile {
        path: "src/a.txt".into(),
        start: 2,
        lines: 1,
    });
    assert!(!err);
    assert!(out.contains("    2  two"), "{out}");
    assert!(out.contains("[3 lines in all]"));
    let (out, err) = tb.read(&Plan::ReadFile {
        path: "missing.txt".into(),
        start: 1,
        lines: 5,
    });
    assert!(err, "{out}");
}

#[test]
fn outputs_are_masked_and_capped() {
    let t = TestRepo::new();
    let mut tb = Toolbox::new(t.git.clone());
    tb.redact = Box::new(|s| s.replace("hunter2", "[secret]"));
    tb.max_output = 16;
    let (out, err) = tb.finish(Ok("password hunter2 and a lot more text".into()));
    assert!(!err);
    assert!(out.starts_with("password [secret"), "{out}");
    assert!(out.contains("[output cut"));
}

// ----- Routines -----

const NOW_LATER: i64 = 60 * 24 * 60 * 60;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn detect(t: &TestRepo, opts: &Options, at: i64) -> Vec<Kind> {
    routines::detect(&t.repo(), opts, &|_| None, at)
        .unwrap()
        .into_iter()
        .map(|s| s.kind)
        .collect()
}

#[test]
fn routines_find_merged_branches_worktrees_and_a_branch_to_review() {
    let t = TestRepo::new();
    t.commit("a.txt", "1\n", "First");
    t.git.run(&["branch", "done"]).unwrap();
    t.git.run(&["checkout", "-q", "-b", "topic"]).unwrap();
    t.commit("b.txt", "1\n", "Topic work");
    let wt = tempfile::tempdir().unwrap();
    let wt_path = wt.path().join("old");
    t.git
        .run(&[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt",
            wt_path.to_str().unwrap(),
            "main",
        ])
        .unwrap();

    let kinds = detect(&t, &Options::default(), now());
    assert!(kinds.contains(&Kind::MergedBranches {
        base: "main".into(),
        branches: vec!["done".into(), "wt".into()],
    }));
    assert!(kinds.iter().any(|k| matches!(
        k,
        Kind::Worktree { branch: Some(b), missing: false, .. } if b == "wt"
    )));
    let review = kinds
        .iter()
        .find_map(|k| match k {
            Kind::Review {
                branch,
                commits,
                head,
                ..
            } => Some((branch.clone(), *commits, *head)),
            _ => None,
        })
        .expect("review suggested");
    assert_eq!((review.0.as_str(), review.1), ("topic", 1));

    // Reviewed at this head: not asked again.
    let head = review.2;
    let again = routines::detect(
        &t.repo(),
        &Options::default(),
        &|b| (b == "topic").then_some(head),
        now(),
    )
    .unwrap();
    assert!(!again.iter().any(|s| matches!(s.kind, Kind::Review { .. })));

    // A worktree whose folder is gone.
    drop(wt);
    let kinds = detect(&t, &Options::default(), now());
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, Kind::Worktree { missing: true, .. }))
    );
}

#[test]
fn routines_find_gone_upstreams_unpushed_work_and_old_stashes() {
    let remote = tempfile::tempdir().unwrap();
    crate::cli::Git::new(remote.path())
        .run(&["init", "-q", "--bare", "-b", "main"])
        .unwrap();
    let t = TestRepo::new();
    t.commit("a.txt", "1\n", "First");
    let url = remote.path().to_str().unwrap();
    t.git.run(&["remote", "add", "origin", url]).unwrap();
    t.git.run(&["push", "-q", "-u", "origin", "main"]).unwrap();
    t.git.run(&["branch", "gone"]).unwrap();
    t.git.run(&["push", "-q", "-u", "origin", "gone"]).unwrap();
    t.git
        .run(&["push", "-q", "origin", "--delete", "gone"])
        .unwrap();
    t.commit("a.txt", "2\n", "Not pushed");
    t.write("a.txt", "3\n");
    t.git.run(&["stash", "push", "-q", "-m", "wip"]).unwrap();

    let opts = Options {
        review: false,
        ..Options::default()
    };
    // Today: nothing is old yet.
    let kinds = detect(&t, &opts, now());
    assert!(kinds.contains(&Kind::GoneBranches(vec!["gone".into()])));
    assert!(
        !kinds
            .iter()
            .any(|k| matches!(k, Kind::Unpushed { .. } | Kind::OldStashes { .. }))
    );

    // Two months later.
    let kinds = detect(&t, &opts, now() + NOW_LATER);
    assert!(kinds.iter().any(|k| matches!(
        k,
        Kind::Unpushed { branch, commits: 1, days } if branch == "main" && *days >= 59
    )));
    assert!(kinds.iter().any(|k| matches!(
        k,
        Kind::OldStashes { stashes, .. } if stashes.len() == 1
    )));

    // Turned off.
    let off = Options {
        worktrees: false,
        merged_branches: false,
        gone_branches: false,
        review: false,
        unpushed_days: None,
        stash_days: None,
        stopped: false,
    };
    assert!(detect(&t, &off, now() + NOW_LATER).is_empty());
}
