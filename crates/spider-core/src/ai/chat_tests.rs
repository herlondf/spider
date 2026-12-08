use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::anthropic::{self, Auth, Effort};
use super::chat::*;
use super::*;

/// One request the fake server got.
#[derive(Debug, Clone)]
struct Seen {
    path: String,
    headers: Vec<(String, String)>,
    body: Value,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

struct Server {
    base: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

/// Answers each request with `route(seen)` -> (status, content type, chunks).
fn serve(route: impl Fn(&Seen) -> (u16, &'static str, Vec<String>) + Send + 'static) -> Server {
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
            let path = line
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_owned();
            let mut headers = Vec::new();
            let mut len = 0;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = h.trim_end().split_once(':') {
                    if k.eq_ignore_ascii_case("content-length") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    headers.push((k.to_owned(), v.trim().to_owned()));
                }
            }
            let mut body = vec![0; len];
            let _ = reader.read_exact(&mut body);
            let req = Seen {
                path,
                headers,
                body: serde_json::from_slice(&body).unwrap_or(Value::Null),
            };
            let (status, kind, chunks) = route(&req);
            log.lock().unwrap().push(req);
            let head =
                format!("HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            for c in chunks {
                let _ = stream.write_all(c.as_bytes());
                let _ = stream.flush();
            }
        }
    });
    Server { base, seen }
}

fn sse(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .map(|e| format!("event: {}\ndata: {}\n\n", e["type"].as_str().unwrap(), e))
        .collect()
}

/// A turn with thinking, text and a tool call, streamed in pieces.
fn anthropic_turn() -> Vec<String> {
    sse(&[
        json!({"type": "message_start", "message": {"id": "msg_1"}}),
        json!({"type": "content_block_start", "index": 0,
               "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
        json!({"type": "content_block_delta", "index": 0,
               "delta": {"type": "signature_delta", "signature": "sig-1"}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "content_block_start", "index": 1,
               "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 1,
               "delta": {"type": "text_delta", "text": "Let me "}}),
        json!({"type": "content_block_delta", "index": 1,
               "delta": {"type": "text_delta", "text": "look."}}),
        json!({"type": "content_block_stop", "index": 1}),
        json!({"type": "ping"}),
        json!({"type": "content_block_start", "index": 2,
               "content_block": {"type": "tool_use", "id": "toolu_1", "name": "git_log", "input": {}}}),
        json!({"type": "content_block_delta", "index": 2,
               "delta": {"type": "input_json_delta", "partial_json": "{\"max\": "}}),
        json!({"type": "content_block_delta", "index": 2,
               "delta": {"type": "input_json_delta", "partial_json": "5}"}}),
        json!({"type": "content_block_stop", "index": 2}),
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}}),
        json!({"type": "message_stop"}),
    ])
}

fn log_tool() -> Tool {
    Tool {
        name: "git_log".into(),
        description: "Recent commits".into(),
        schema: json!({
            "type": "object",
            "properties": {"max": {"type": "integer"}},
            "required": ["max"],
            "additionalProperties": false,
        }),
    }
}

fn anthropic(base: &str, auth: Auth, model: &str) -> Provider {
    Provider::Anthropic {
        url: base.to_owned(),
        auth,
        model: model.to_owned(),
        effort: Effort::High,
    }
}

fn run(p: &Provider, req: &ChatRequest) -> (Result<ChatTurn, AiError>, Vec<String>) {
    let mut events = Vec::new();
    let r = chat(p, req, &AtomicBool::new(false), &mut |e| {
        events.push(match e {
            ChatEvent::Text(t) => format!("text:{t}"),
            ChatEvent::ToolCall(c) => format!("call:{}:{}", c.name, c.input),
        })
    });
    (r, events)
}

#[test]
fn anthropic_streams_text_thinking_and_tool_calls() {
    let s = serve(|_| (200, "text/event-stream", anthropic_turn()));
    let p = anthropic(&s.base, Auth::Key("sk-test".into()), "claude-opus-5-5");
    let req = ChatRequest {
        system: "Be brief.".into(),
        messages: vec![ChatMessage::user("What changed?")],
        tools: vec![log_tool()],
    };
    let (turn, events) = run(&p, &req);
    let turn = turn.unwrap();
    assert_eq!(turn.stop, Stop::ToolUse);
    assert_eq!(
        events,
        ["text:Let me ", "text:look.", "call:git_log:{\"max\":5}"]
    );
    assert_eq!(turn.message.text(), "Let me look.");
    let call = turn.message.tool_calls().next().unwrap();
    assert_eq!(
        (call.id.as_str(), &call.input),
        ("toolu_1", &json!({"max": 5}))
    );
    assert_eq!(call.invalid, None);
    assert_eq!(
        turn.message.parts[0],
        Part::Raw(json!({"type": "thinking", "thinking": "", "signature": "sig-1"}))
    );

    let seen = s.seen.lock().unwrap()[0].clone();
    assert_eq!(seen.path, "/v1/messages");
    assert_eq!(seen.header("x-api-key"), Some("sk-test"));
    assert_eq!(seen.header("anthropic-version"), Some("2023-06-01"));
    assert_eq!(
        seen.header("anthropic-beta"),
        Some("server-side-fallback-2026-07-01")
    );
    let b = &seen.body;
    assert_eq!(b["model"], "claude-opus-5-5");
    assert_eq!(b["system"], "Be brief.");
    assert_eq!(b["stream"], true);
    assert_eq!(b["thinking"], json!({"type": "adaptive"}));
    assert_eq!(b["output_config"], json!({"effort": "high"}));
    assert_eq!(b["fallbacks"], "default");
    assert_eq!(b["tools"][0]["input_schema"]["required"], json!(["max"]));
    assert!(b.get("temperature").is_none() && b.get("top_p").is_none());
}

#[test]
fn anthropic_history_goes_back_unchanged_with_results_first() {
    let s = serve(|_| (200, "text/event-stream", anthropic_turn()));
    let p = anthropic(&s.base, Auth::Key("k".into()), "claude-opus-5-5");
    let mut req = ChatRequest {
        system: String::new(),
        messages: vec![ChatMessage::user("What changed?")],
        tools: vec![log_tool()],
    };
    let turn = run(&p, &req).0.unwrap();
    req.messages.push(turn.message);
    req.messages.push(ChatMessage {
        role: Role::User,
        parts: vec![
            Part::Text("and then?".into()),
            Part::ToolResult {
                id: "toolu_1".into(),
                content: "abc123 Fix".into(),
                is_error: false,
            },
        ],
    });
    run(&p, &req).0.unwrap();
    let body = s.seen.lock().unwrap()[1].body.clone();
    assert!(body.get("system").is_none());
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(
        msgs[1]["content"],
        json!([
            {"type": "thinking", "thinking": "", "signature": "sig-1"},
            {"type": "text", "text": "Let me look."},
            {"type": "tool_use", "id": "toolu_1", "name": "git_log", "input": {"max": 5}},
        ])
    );
    assert_eq!(msgs[2]["content"][0]["type"], "tool_result");
    assert_eq!(msgs[2]["content"][0]["tool_use_id"], "toolu_1");
    assert_eq!(
        msgs[2]["content"][1],
        json!({"type": "text", "text": "and then?"})
    );
}

#[test]
fn anthropic_refusals_errors_and_older_models() {
    let s = serve(|r| {
        if r.body["model"] == "bad" {
            return (
                400,
                "application/json",
                vec![
                    json!({"type": "error", "error": {"type": "invalid_request_error", "message": "no such model"}})
                        .to_string(),
                ],
            );
        }
        (
            200,
            "text/event-stream",
            sse(&[
                json!({"type": "message_start", "message": {}}),
                json!({"type": "message_delta", "delta": {"stop_reason": "refusal",
                       "stop_details": {"type": "refusal", "category": "cyber", "explanation": "Not this."}}}),
                json!({"type": "message_stop"}),
            ]),
        )
    });
    let prompt = Prompt::new("", "hi");
    let cancel = AtomicBool::new(false);
    let p = anthropic(&s.base, Auth::Key("k".into()), "claude-haiku-4-5");
    assert_eq!(
        complete(&p, &prompt, &cancel, &mut |_| {}),
        Err(AiError::Refused("Not this.".into()))
    );
    let body = s.seen.lock().unwrap()[0].body.clone();
    assert!(body.get("thinking").is_none() && body.get("output_config").is_none());
    assert!(body.get("fallbacks").is_none());
    assert!(s.seen.lock().unwrap()[0].header("anthropic-beta").is_none());

    let p = anthropic(&s.base, Auth::Key("k".into()), "bad");
    assert_eq!(
        complete(&p, &prompt, &cancel, &mut |_| {}),
        Err(AiError::Http {
            status: 400,
            detail: "no such model".into()
        })
    );
    let p = anthropic(&s.base, Auth::Key(" ".into()), "claude-opus-5-5");
    assert_eq!(
        complete(&p, &prompt, &cancel, &mut |_| {}),
        Err(AiError::Missing("API key"))
    );
    assert_eq!(
        p.destination(),
        Destination::Local {
            host: "127.0.0.1".into()
        }
    );
    let cloud = anthropic(anthropic::DEFAULT_URL, Auth::Key("k".into()), "m");
    assert_eq!(
        cloud.destination(),
        Destination::Remote {
            name: "Anthropic".into()
        }
    );
}

#[test]
fn anthropic_lists_models_across_pages() {
    let s = serve(|r| {
        let page = if r.path.contains("after_id=b") {
            json!({"data": [{"id": "c", "display_name": "Claude C"}], "has_more": false, "last_id": "c"})
        } else {
            json!({"data": [{"id": "a", "display_name": "Claude A"}, {"id": "b"}], "has_more": true, "last_id": "b"})
        };
        (200, "application/json", vec![page.to_string()])
    });
    let list = anthropic::models(&s.base, &Auth::Key("k".into())).unwrap();
    let names: Vec<_> = list
        .iter()
        .map(|m| (m.id.as_str(), m.name.as_str()))
        .collect();
    assert_eq!(names, [("a", "Claude A"), ("b", "b"), ("c", "Claude C")]);
    let p = anthropic(&s.base, Auth::Key("k".into()), "a");
    assert_eq!(
        test(&p),
        Ok(Check::Models(vec!["a".into(), "b".into(), "c".into()]))
    );
}

/// A fake `ant` that prints the token in `dir/token` and logs its arguments.
#[cfg(unix)]
fn fake_ant(dir: &std::path::Path) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("ant");
    let script = format!(
        r#"#!/bin/sh
echo "$@" >> "{d}/calls"
case "$1 $2" in
  "auth print-credentials") cat "{d}/token" ;;
  "auth status") cat "{d}/status" ;;
  "auth login") echo "Open this link: https://platform.claude.com/oauth/authorize?x=1 to sign in"; sleep 0.2 ;;
  "auth logout") ;;
esac
"#,
        d = dir.display()
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.display().to_string()
}

#[cfg(unix)]
#[test]
fn signed_in_requests_use_the_cli_token_and_renew_it_once() {
    let dir = tempfile::tempdir().unwrap();
    let ant = fake_ant(dir.path());
    std::fs::write(dir.path().join("token"), "tok-1\n").unwrap();
    let s = serve(|r| match r.header("authorization") {
        Some("Bearer tok-2") | Some("Bearer tok-1") if r.path.starts_with("/v1/models") => (
            200,
            "application/json",
            vec![json!({"data": [{"id": "claude-opus-5-5"}], "has_more": false}).to_string()],
        ),
        _ => (
            401,
            "application/json",
            vec![json!({"error": {"message": "expired"}}).to_string()],
        ),
    });
    let auth = Auth::SignIn { ant: ant.clone() };
    let first = anthropic::models(&s.base, &auth).unwrap();
    assert_eq!(first[0].id, "claude-opus-5-5");
    assert_eq!(s.seen.lock().unwrap()[0].header("x-api-key"), None);

    // A message request is refused: one fresh token, then a clear error.
    std::fs::write(dir.path().join("token"), "tok-3\n").unwrap();
    let p = anthropic(&s.base, auth, "claude-opus-5-5");
    let r = complete(
        &p,
        &Prompt::new("", "hi"),
        &AtomicBool::new(false),
        &mut |_| {},
    );
    assert!(matches!(r, Err(AiError::SignIn(_))), "{r:?}");
    let seen = s.seen.lock().unwrap();
    let last: Vec<_> = seen[seen.len() - 2..]
        .iter()
        .map(|r| r.header("authorization").unwrap().to_owned())
        .collect();
    assert_eq!(last, ["Bearer tok-1", "Bearer tok-3"]);

    // Not signed in: no token.
    std::fs::write(dir.path().join("token"), "").unwrap();
    assert!(matches!(
        anthropic::cli::token(&ant, true),
        Err(AiError::SignIn(_))
    ));
}

#[cfg(unix)]
#[test]
fn cli_sign_in_opens_the_printed_link_and_reads_status() {
    use anthropic::cli::{self, Status};
    let dir = tempfile::tempdir().unwrap();
    let ant = fake_ant(dir.path());
    let mut opened = Vec::new();
    cli::login(&ant, &AtomicBool::new(false), &mut |u| {
        opened.push(u.to_owned())
    })
    .unwrap();
    assert_eq!(opened, ["https://platform.claude.com/oauth/authorize?x=1"]);
    let calls = std::fs::read_to_string(dir.path().join("calls")).unwrap();
    assert!(
        calls.contains("auth login --no-browser --callback-port "),
        "{calls}"
    );

    std::fs::write(
        dir.path().join("status"),
        "Config: /x\nCredentials\n  (active) * Profile (user_oauth) default\n    expires 2026-12-01\n\nEnvironment\n  (active) x\n",
    )
    .unwrap();
    assert!(matches!(cli::status(&ant), Status::SignedIn(l) if l[0].starts_with("(active)")));
    std::fs::write(
        dir.path().join("status"),
        "Credentials\n  (profile \"default\" not configured)\n\nEnvironment\n  (active) * x\n",
    )
    .unwrap();
    assert_eq!(cli::status(&ant), Status::SignedOut);
    assert_eq!(
        cli::status(&dir.path().join("nope").display().to_string()),
        Status::NotInstalled
    );
    cli::logout(&ant).unwrap();
}

#[test]
fn openai_function_calls_stream_in_pieces() {
    let s = serve(|_| {
        let chunks = [
            json!({"choices": [{"delta": {"content": "Checking"}}]}),
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_a", "function": {"name": "git_log", "arguments": "{\"ma"}}]}}]}),
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": "x\": 3}"}}]}}]}),
            json!({"choices": [{"delta": {"tool_calls": [{"index": 1, "id": "call_b", "function": {"name": "git_log", "arguments": "{\"max\": \"x\"}"}}]}}]}),
            json!({"choices": [{"delta": {"tool_calls": [{"index": 2, "id": "call_c", "function": {"name": "rm_rf", "arguments": "{}"}}]}, "finish_reason": "tool_calls"}]}),
        ];
        let mut out: Vec<String> = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
        out.push("data: [DONE]\n\n".into());
        (200, "text/event-stream", out)
    });
    let p = Provider::OpenAi {
        url: format!("{}/v1", s.base),
        key: "sk-o".into(),
        model: "gpt-x".into(),
    };
    let mut req = ChatRequest {
        system: "sys".into(),
        messages: vec![ChatMessage::user("go")],
        tools: vec![log_tool()],
    };
    let (turn, events) = run(&p, &req);
    let turn = turn.unwrap();
    assert_eq!(turn.stop, Stop::ToolUse);
    assert_eq!(events[0], "text:Checking");
    let calls: Vec<_> = turn.message.tool_calls().cloned().collect();
    assert_eq!(calls[0].input, json!({"max": 3}));
    assert_eq!(calls[0].invalid, None);
    assert_eq!(
        calls[1].invalid.as_deref(),
        Some("input.max must be integer")
    );
    assert_eq!(calls[2].invalid.as_deref(), Some("unknown tool rm_rf"));

    req.messages.push(turn.message);
    req.messages.push(ChatMessage {
        role: Role::User,
        parts: vec![
            Part::ToolResult {
                id: "call_a".into(),
                content: "log".into(),
                is_error: false,
            },
            Part::ToolResult {
                id: "call_b".into(),
                content: "bad input".into(),
                is_error: true,
            },
        ],
    });
    run(&p, &req).0.unwrap();
    let seen = s.seen.lock().unwrap();
    assert_eq!(seen[0].header("authorization"), Some("Bearer sk-o"));
    assert_eq!(seen[0].body["tools"][0]["function"]["name"], "git_log");
    let msgs = seen[1].body["messages"].as_array().unwrap().clone();
    assert_eq!(msgs[0]["role"], "system");
    assert_eq!(
        msgs[2]["tool_calls"][0]["function"]["arguments"],
        "{\"max\":3}"
    );
    assert_eq!(
        msgs[3],
        json!({"role": "tool", "tool_call_id": "call_a", "content": "log"})
    );
    assert_eq!(msgs[4]["content"], "Error: bad input");
}

#[test]
fn ollama_tool_calls() {
    let s = serve(|_| {
        let lines = [
            json!({"message": {"role": "assistant", "content": "",
                   "tool_calls": [{"function": {"name": "git_log", "arguments": {"max": 2}}}]}, "done": false}),
            json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop"}),
        ];
        (
            200,
            "application/x-ndjson",
            lines.iter().map(|l| format!("{l}\n")).collect(),
        )
    });
    let p = Provider::Ollama {
        url: s.base.clone(),
        model: "qwen".into(),
    };
    let mut req = ChatRequest {
        system: String::new(),
        messages: vec![ChatMessage::user("go")],
        tools: vec![log_tool()],
    };
    let turn = run(&p, &req).0.unwrap();
    assert_eq!(turn.stop, Stop::ToolUse);
    let id = turn.message.tool_calls().next().unwrap().id.clone();
    req.messages.push(turn.message);
    req.messages.push(ChatMessage {
        role: Role::User,
        parts: vec![Part::ToolResult {
            id,
            content: "ok".into(),
            is_error: false,
        }],
    });
    run(&p, &req).0.unwrap();
    let body = s.seen.lock().unwrap()[1].body.clone();
    assert_eq!(body["tools"][0]["type"], "function");
    assert_eq!(
        body["messages"][2],
        json!({"role": "tool", "tool_name": "git_log", "content": "ok"})
    );
}

#[test]
fn command_tools_chat_in_text_only() {
    let p = Provider::Command {
        command: "cat".into(),
    };
    assert!(!p.supports_tools());
    assert!(anthropic(anthropic::DEFAULT_URL, Auth::Key("k".into()), "m").supports_tools());
    if cfg!(windows) {
        return;
    }
    let req = ChatRequest {
        system: "Rules".into(),
        messages: vec![
            ChatMessage::user("one"),
            ChatMessage {
                role: Role::Assistant,
                parts: vec![Part::Text("two".into())],
            },
            ChatMessage::user("three"),
        ],
        tools: vec![log_tool()],
    };
    let turn = run(&p, &req).0.unwrap();
    assert_eq!(
        turn.message.text(),
        "Rules\n\nUser: one\n\nAssistant: two\n\nUser: three"
    );
}

#[test]
fn schemas_are_checked() {
    let schema = json!({
        "type": "object",
        "properties": {
            "branch": {"type": "string"},
            "mode": {"enum": ["soft", "hard"]},
            "paths": {"type": "array", "items": {"type": "string"}},
        },
        "required": ["branch"],
    });
    assert_eq!(
        validate(&schema, &json!({"branch": "main"}), "input"),
        Ok(())
    );
    assert_eq!(
        validate(&schema, &json!({}), "input"),
        Err("input.branch is required".into())
    );
    assert_eq!(
        validate(&schema, &json!({"branch": "x", "mode": "mixed"}), "input"),
        Err("input.mode must be one of [\"soft\",\"hard\"]".into())
    );
    assert_eq!(
        validate(&schema, &json!({"branch": "x", "paths": ["a", 1]}), "input"),
        Err("input.paths[1] must be string".into())
    );
    assert_eq!(
        validate(&schema, &json!({"branch": "x", "extra": 1}), "input"),
        Ok(())
    );
    assert_eq!(
        validate(&json!({"type": "object"}), &json!([1]), "input"),
        Err("input must be object".into())
    );
}

#[test]
fn openai_model_lists_keep_chat_models() {
    for id in [
        "gpt-4.1",
        "gpt-5-mini",
        "o3",
        "o4-mini",
        "chatgpt-4o-latest",
    ] {
        assert!(is_openai_chat_model(id), "{id}");
    }
    for id in [
        "text-embedding-3-large",
        "gpt-4o-realtime-preview",
        "gpt-4o-mini-tts",
        "whisper-1",
        "dall-e-3",
        "gpt-image-1",
        "omni-moderation-latest",
        "gpt-3.5-turbo-instruct",
    ] {
        assert!(!is_openai_chat_model(id), "{id}");
    }
}

#[test]
fn finds_links_in_cli_output() {
    use anthropic::cli::first_url;
    assert_eq!(
        first_url("Visit https://a.b/c?d=1 then"),
        Some("https://a.b/c?d=1")
    );
    assert_eq!(first_url("(https://a.b/x)"), Some("https://a.b/x"));
    assert_eq!(first_url("no link"), None);
}

#[test]
fn ant_release_file_for_each_computer() {
    use super::anthropic::cli::asset_suffix;
    assert_eq!(
        asset_suffix("windows", "x86_64").as_deref(),
        Some("_windows_amd64.zip")
    );
    assert_eq!(
        asset_suffix("macos", "aarch64").as_deref(),
        Some("_macos_arm64.zip")
    );
    assert_eq!(
        asset_suffix("linux", "x86_64").as_deref(),
        Some("_linux_amd64.tar.gz")
    );
    assert_eq!(asset_suffix("freebsd", "x86_64"), None);
}

/// Downloads the real `ant` (network): `cargo test -- --ignored installs_ant`.
#[test]
#[ignore]
fn installs_ant() {
    let dir = tempfile::tempdir().unwrap();
    let exe = super::anthropic::cli::install(dir.path()).unwrap();
    let out = std::process::Command::new(&exe)
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}
