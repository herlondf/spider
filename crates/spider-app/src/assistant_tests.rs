//! UI tests of the AI assistant panel with a fake local model (a tiny
//! Ollama server on 127.0.0.1): changes wait on a card, run only after
//! approval and their output goes back to the model; declining answers the
//! model with an error; routine suggestions show and can be dismissed.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};

use crate::app::SpiderApp;
use crate::assistant::AssistantCmd;
use crate::command::Command;
use crate::commit_prefs::AiProvider;
use crate::ui_tests::{frames, git, harness, repo, settle};

type Log = Arc<Mutex<Vec<Value>>>;

/// A fake Ollama: the first chat asks to create the branch `feature`; once
/// a tool result came back it answers with text.
fn ollama() -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let log: Log = Arc::default();
    let seen = log.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            let mut len = 0;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; len];
            let _ = reader.read_exact(&mut body);
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            seen.lock().unwrap().push(body.clone());
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n"
            );
            let answered = body["messages"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|m| m["role"] == "tool");
            let message = if answered {
                json!({"role": "assistant", "content": "All set."})
            } else {
                json!({"role": "assistant", "content": "", "tool_calls": [
                    {"function": {"name": "git", "arguments": {
                        "args": ["branch", "feature"],
                        "reason": "Start the feature on its own branch"
                    }}}
                ]})
            };
            let _ = writeln!(stream, "{}", json!({"message": message, "done": false}));
            let _ = writeln!(
                stream,
                "{}",
                json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop"})
            );
        }
    });
    (base, log)
}

fn run(h: &mut Harness<'_, SpiderApp>, cmd: Command) {
    let ctx = h.ctx.clone();
    h.state_mut().handle(cmd, &ctx);
    frames(h);
}

fn wait(h: &mut Harness<'_, SpiderApp>, cond: impl Fn(&Harness<'_, SpiderApp>) -> bool) {
    for _ in 0..500 {
        h.step();
        if cond(h) {
            frames(h);
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out");
}

fn has(h: &Harness<'_, SpiderApp>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn use_ollama(h: &mut Harness<'_, SpiderApp>, base: &str) {
    let ai = &mut h.state_mut().settings.ai;
    ai.enabled = true;
    ai.provider = AiProvider::Ollama;
    ai.ollama_url = base.into();
    ai.ollama_model = "tiny-model".into();
    ai.routines.enabled = false;
    frames(h);
}

/// The tool results the model received in its last request.
fn tool_results(log: &Log) -> Vec<String> {
    log.lock().unwrap().last().unwrap()["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "tool")
        .map(|m| m["content"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn a_change_waits_for_approval_and_its_output_goes_back() {
    let (base, log) = ollama();
    let dir = repo();
    let mut h = harness(dir.path());
    frames(&mut h);
    use_ollama(&mut h, &base);
    run(
        &mut h,
        Command::Assistant(AssistantCmd::Ask("Start a feature branch".into())),
    );
    wait(&mut h, |h| has(h, "Run this command?"));
    assert!(has(&h, "git branch feature"));
    assert!(has(&h, "Start the feature on its own branch"));
    assert!(has(&h, "A restore point is taken first."));
    // The first message carries the repository's context.
    let first = log.lock().unwrap()[0].clone();
    let user = first["messages"][1]["content"].as_str().unwrap().to_owned();
    assert!(user.contains("Current branch: main"), "{user}");
    assert!(first["tools"].as_array().is_some_and(|t| !t.is_empty()));
    // Nothing ran yet.
    assert!(!git(dir.path(), &["branch", "--list", "feature"]).contains("feature"));
    assert_eq!(h.state().tabs[0].assistant.badge, 1);

    let op = h.state_mut().tabs[0].assistant.approve(0).unwrap();
    run(&mut h, Command::Run(op));
    settle(&mut h);
    wait(&mut h, |h| has(h, "All set."));
    assert!(git(dir.path(), &["branch", "--list", "feature"]).contains("feature"));
    assert_eq!(log.lock().unwrap().len(), 2);
    let results = tool_results(&log);
    assert_eq!(results.len(), 1);
    assert!(!results[0].contains("declined"), "{results:?}");
    assert!(has(&h, "Done"));
}

#[test]
fn declining_tells_the_model_and_runs_nothing() {
    let (base, log) = ollama();
    let dir = repo();
    let mut h = harness(dir.path());
    frames(&mut h);
    use_ollama(&mut h, &base);
    run(
        &mut h,
        Command::Assistant(AssistantCmd::Ask("Start a feature branch".into())),
    );
    wait(&mut h, |h| has(h, "Run this command?"));
    h.get_by_label("Decline").click();
    frames(&mut h);
    wait(&mut h, |h| has(h, "All set."));
    assert!(has(&h, "Declined"));
    assert!(!git(dir.path(), &["branch", "--list", "feature"]).contains("feature"));
    let results = tool_results(&log);
    assert_eq!(results.len(), 1);
    assert!(
        results[0].contains("The user declined to run this command."),
        "{results:?}"
    );
}

#[test]
fn routine_suggestions_show_and_can_be_dismissed() {
    let dir = repo();
    git(dir.path(), &["branch", "old-work"]);
    let mut h = harness(dir.path());
    frames(&mut h);
    let review_off = &mut h.state_mut().settings.ai.routines;
    review_off.review = false;
    run(&mut h, Command::Assistant(AssistantCmd::Show));
    wait(&mut h, |h| has(h, "already merged into main"));
    assert!(has(&h, "old-work"));
    assert_eq!(h.state().tabs[0].assistant.badge, 1);

    // "Run…" asks for approval with the exact command first.
    h.get_by_label_contains("Run…").click();
    frames(&mut h);
    assert!(has(&h, "git branch -d old-work"));
    assert!(has(&h, "Run this command?"));

    h.get_by_label("Don't ask again").click();
    frames(&mut h);
    // Only the approval card (which quotes it) is left.
    assert!(!has(&h, "Don't ask again"));
    let dismissed = &h.state().settings.ai.routines.dismissed;
    assert_eq!(dismissed.len(), 1);
    assert!(
        dismissed
            .iter()
            .next()
            .unwrap()
            .ends_with("merged:old-work")
    );
}

#[test]
fn a_change_card_shows_git_once_and_what_it_does() {
    let mut a = crate::assistant::TabAssistant::default();
    a.propose(vec!["log".into(), "--oneline".into()], "why".into());
    let card = a.cards.last().unwrap();
    assert_eq!(card.command(), "git log --oneline");
    assert_eq!(
        card.what_it_does().as_deref(),
        Some("Shows the commit history.")
    );
}
