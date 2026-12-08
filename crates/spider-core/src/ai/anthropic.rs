//! Anthropic's Messages API, called directly (there is no official Rust
//! SDK): streamed answers, tools, the model list, and the two ways to sign
//! in: an API key (`x-api-key`) or the official `ant` CLI's browser sign-in,
//! whose short-lived token is asked from `ant auth print-credentials`
//! before requests and sent as a bearer token.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::chat::{ChatEvent, ChatMessage, ChatRequest, ChatTurn, Part, Role, Stop, ToolCall};
use super::http::{agent, checked, join, require_model, stream_lines};
use super::{AiError, Provider};

pub const DEFAULT_URL: &str = "https://api.anthropic.com";
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
pub const KEYS_PAGE: &str = "https://platform.claude.com/settings/keys";
pub const CLI_INSTALL_PAGE: &str =
    "https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart";
pub const CLI_BREW_INSTALL: &str = "brew install anthropics/tap/ant";

const VERSION: &str = "2023-06-01";
const MAX_TOKENS: u32 = 16000;
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// How requests are signed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Auth {
    /// An API key from the Console.
    Key(String),
    /// The `ant` CLI's sign-in; `ant` is the program (empty: look for it).
    SignIn { ant: String },
}

/// How much the model thinks before answering (`output_config.effort`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Effort {
    Low,
    #[default]
    Medium,
    High,
}

impl Effort {
    fn as_str(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
        }
    }
}

/// Models before Claude 4.6 take neither adaptive thinking nor effort.
fn is_modern(model: &str) -> bool {
    let m = model.to_lowercase();
    !(m.starts_with("claude-3")
        || m.contains("-4-0")
        || m.contains("-4-1")
        || m.contains("-4-5")
        || m.starts_with("claude-sonnet-4-2")
        || m.starts_with("claude-opus-4-2"))
}

/// Models that take the server-side fallback when a safety classifier
/// declines.
fn takes_fallback(model: &str) -> bool {
    [
        "claude-opus-5-5",
        "claude-opus-5",
        "claude-sonnet-5-5",
        "claude-fable-5-1",
        "claude-fable-5-2",
    ]
    .contains(&model.trim())
}

// ----- Requests -----

fn content_block(p: &Part) -> Option<Value> {
    Some(match p {
        Part::Text(t) if t.is_empty() => return None,
        Part::Text(t) => json!({"type": "text", "text": t}),
        Part::ToolCall(c) => {
            let input = if c.input.is_object() {
                c.input.clone()
            } else {
                json!({})
            };
            json!({"type": "tool_use", "id": c.id, "name": c.name, "input": input})
        }
        Part::ToolResult {
            id,
            content,
            is_error,
        } => json!({
            "type": "tool_result",
            "tool_use_id": id,
            "content": content,
            "is_error": is_error,
        }),
        Part::Raw(v) => v.clone(),
    })
}

/// The request body. Tool results of a turn go out first in their user
/// message, all together; assistant turns go back as they came.
pub(crate) fn body(model: &str, effort: Effort, req: &ChatRequest) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| {
            let mut blocks: Vec<Value> = m.parts.iter().filter_map(content_block).collect();
            if m.role == Role::User {
                // Tool results must lead the user message.
                blocks.sort_by_key(|b| b["type"] != "tool_result");
            }
            json!({
                "role": match m.role { Role::User => "user", Role::Assistant => "assistant" },
                "content": blocks,
            })
        })
        .collect();
    let model = model.trim();
    let mut body = json!({
        "model": model,
        "max_tokens": MAX_TOKENS,
        "stream": true,
        "messages": messages,
    });
    if !req.system.trim().is_empty() {
        body["system"] = json!(req.system);
    }
    if is_modern(model) {
        body["thinking"] = json!({"type": "adaptive"});
        body["output_config"] = json!({"effort": effort.as_str()});
    }
    if takes_fallback(model) {
        body["fallbacks"] = json!("default");
    }
    if !req.tools.is_empty() {
        body["tools"] = Value::Array(
            req.tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.schema,
                    })
                })
                .collect(),
        );
    }
    body
}

fn credentials(auth: &Auth, force: bool) -> Result<(&'static str, String), AiError> {
    match auth {
        Auth::Key(k) if k.trim().is_empty() => Err(AiError::Missing("API key")),
        Auth::Key(k) => Ok(("x-api-key", k.trim().to_owned())),
        Auth::SignIn { ant } => Ok((
            "Authorization",
            format!("Bearer {}", cli::token(ant, force)?),
        )),
    }
}

fn post(
    url: &str,
    auth: &Auth,
    model: &str,
    body: &Value,
    force: bool,
) -> Result<ureq::http::Response<ureq::Body>, AiError> {
    let (header, value) = credentials(auth, force)?;
    let mut req = agent(Some(Duration::from_secs(600)))
        .post(url)
        .header("anthropic-version", VERSION)
        .header("Accept", "text/event-stream")
        .header(header, &value);
    if takes_fallback(model) {
        req = req.header("anthropic-beta", FALLBACK_BETA);
    }
    checked(url, req.send_json(body))
}

/// A signed-in token can run out between our cache and the request: ask
/// `ant` for a fresh one once.
fn signed<T>(auth: &Auth, mut f: impl FnMut(bool) -> Result<T, AiError>) -> Result<T, AiError> {
    match f(false) {
        Err(AiError::Http { status: 401, .. }) if matches!(auth, Auth::SignIn { .. }) => {
            if let Auth::SignIn { ant } = auth {
                cli::forget_token(ant);
            }
            f(true).map_err(|e| match e {
                AiError::Http { status: 401, .. } => {
                    AiError::SignIn("the Anthropic sign-in was refused; sign in again".into())
                }
                e => e,
            })
        }
        r => r,
    }
}

fn parts(provider: &Provider) -> (&str, &Auth, &str, Effort) {
    match provider {
        Provider::Anthropic {
            url,
            auth,
            model,
            effort,
        } => (url, auth, model, *effort),
        _ => unreachable!("not an Anthropic provider"),
    }
}

/// A block being streamed.
struct Block {
    value: Value,
    /// `input_json_delta` pieces of a tool_use block.
    json: String,
}

pub(crate) fn chat(
    provider: &Provider,
    req: &ChatRequest,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(ChatEvent),
) -> Result<ChatTurn, AiError> {
    let (base, auth, model, effort) = parts(provider);
    require_model(model)?;
    let url = join(base, "v1/messages");
    let body = body(model, effort, req);
    let resp = signed(auth, |force| post(&url, auth, model, &body, force))?;
    let mut blocks: Vec<Block> = Vec::new();
    let mut stop = Stop::EndTurn;
    stream_lines(resp, cancel, |l| {
        let Some(data) = l.strip_prefix("data:") else {
            return Ok(false);
        };
        let v: Value =
            serde_json::from_str(data.trim()).map_err(|e| AiError::BadReply(e.to_string()))?;
        match v["type"].as_str().unwrap_or_default() {
            "content_block_start" => {
                let i = v["index"].as_u64().unwrap_or(blocks.len() as u64) as usize;
                while blocks.len() <= i {
                    blocks.push(Block {
                        value: Value::Null,
                        json: String::new(),
                    });
                }
                blocks[i].value = v["content_block"].clone();
            }
            "content_block_delta" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                let Some(b) = blocks.get_mut(i) else {
                    return Ok(false);
                };
                let d = &v["delta"];
                match d["type"].as_str().unwrap_or_default() {
                    "text_delta" => {
                        let t = d["text"].as_str().unwrap_or_default();
                        append(&mut b.value, "text", t);
                        if !t.is_empty() {
                            on_event(ChatEvent::Text(t));
                        }
                    }
                    "input_json_delta" => b
                        .json
                        .push_str(d["partial_json"].as_str().unwrap_or_default()),
                    "thinking_delta" => append(
                        &mut b.value,
                        "thinking",
                        d["thinking"].as_str().unwrap_or(""),
                    ),
                    "signature_delta" => append(
                        &mut b.value,
                        "signature",
                        d["signature"].as_str().unwrap_or(""),
                    ),
                    _ => {}
                }
            }
            "content_block_stop" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                if let Some(b) = blocks.get_mut(i)
                    && b.value["type"] == "tool_use"
                {
                    let call = tool_call(b);
                    on_event(ChatEvent::ToolCall(&call));
                }
            }
            "message_delta" => {
                if let Some(r) = v.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    stop = match r {
                        "end_turn" | "stop_sequence" => Stop::EndTurn,
                        "tool_use" => Stop::ToolUse,
                        "max_tokens" => Stop::MaxTokens,
                        "refusal" => Stop::Refusal(
                            v.pointer("/delta/stop_details/explanation")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                        ),
                        other => Stop::Other(other.to_owned()),
                    };
                }
            }
            "message_stop" => return Ok(true),
            "error" => {
                let msg = v
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("error");
                return Err(AiError::BadReply(msg.to_owned()));
            }
            _ => {}
        }
        Ok(false)
    })?;
    let parts = blocks
        .iter()
        .filter(|b| !b.value.is_null())
        .map(|b| match b.value["type"].as_str().unwrap_or_default() {
            "text" => Part::Text(b.value["text"].as_str().unwrap_or_default().to_owned()),
            "tool_use" => Part::ToolCall(tool_call(b)),
            _ => Part::Raw(b.value.clone()),
        })
        .collect();
    Ok(ChatTurn {
        message: ChatMessage {
            role: Role::Assistant,
            parts,
        },
        stop,
    })
}

fn append(v: &mut Value, key: &str, piece: &str) {
    let now = v[key].as_str().unwrap_or_default().to_owned();
    v[key] = Value::String(now + piece);
}

fn tool_call(b: &Block) -> ToolCall {
    let (input, invalid) = if b.json.trim().is_empty() {
        (
            b.value
                .get("input")
                .cloned()
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({})),
            None,
        )
    } else {
        match serde_json::from_str(&b.json) {
            Ok(v) => (v, None),
            Err(e) => (
                Value::String(b.json.clone()),
                Some(format!("input is not valid JSON: {e}")),
            ),
        }
    };
    ToolCall {
        id: b.value["id"].as_str().unwrap_or_default().to_owned(),
        name: b.value["name"].as_str().unwrap_or_default().to_owned(),
        input,
        invalid,
    }
}

/// A model and the name to show for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub name: String,
}

/// The models this account can use (`GET /v1/models`).
pub fn models(base: &str, auth: &Auth) -> Result<Vec<Model>, AiError> {
    let mut out = Vec::new();
    let mut after = String::new();
    loop {
        let mut url = join(base, "v1/models?limit=1000");
        if !after.is_empty() {
            url.push_str("&after_id=");
            url.push_str(&after);
        }
        let v = signed(auth, |force| {
            let (header, value) = credentials(auth, force)?;
            let mut resp = checked(
                &url,
                agent(Some(Duration::from_secs(15)))
                    .get(&url)
                    .header("anthropic-version", VERSION)
                    .header(header, &value)
                    .call(),
            )?;
            let text = resp
                .body_mut()
                .read_to_string()
                .map_err(|e| AiError::BadReply(e.to_string()))?;
            serde_json::from_str::<Value>(&text).map_err(|e| AiError::BadReply(e.to_string()))
        })?;
        let list = v["data"]
            .as_array()
            .ok_or_else(|| AiError::BadReply("no model list".into()))?;
        for m in list {
            let Some(id) = m["id"].as_str() else { continue };
            out.push(Model {
                id: id.to_owned(),
                name: m["display_name"].as_str().unwrap_or(id).to_owned(),
            });
        }
        match (v["has_more"].as_bool(), v["last_id"].as_str()) {
            (Some(true), Some(last)) if !last.is_empty() && last != after => {
                after = last.to_owned()
            }
            _ => break,
        }
    }
    Ok(out)
}

// ----- The `ant` CLI -----

/// The official Anthropic CLI: finding it, its sign-in and its tokens.
/// Spider never reads the CLI's credential files; it only runs the CLI.
pub mod cli {
    use super::*;

    /// Where the CLI is: `configured` when set, else the PATH or Go's bin
    /// folder (`go install` puts it there, often outside a desktop PATH).
    pub fn find(configured: &str) -> Option<PathBuf> {
        if !configured.trim().is_empty() {
            return super::super::command::find_program(configured.trim());
        }
        let candidates = std::env::var_os("GOBIN")
            .map(PathBuf::from)
            .into_iter()
            .chain(home().map(|h| h.join("go").join("bin")));
        super::super::command::find_program("ant")
            .filter(|p| !is_apache_ant(p))
            .or_else(|| {
                candidates
                    .map(|d| d.join(if cfg!(windows) { "ant.exe" } else { "ant" }))
                    .find(|p| p.is_file() && !is_apache_ant(p))
            })
    }

    fn home() -> Option<PathBuf> {
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
    }

    /// Where the official builds are published.
    pub const RELEASES: &str = "anthropics/anthropic-cli";

    /// The end of the release file name for this computer, as in
    /// `ant_2.17.0_windows_amd64.zip`; `None` when there is no build.
    pub fn asset_suffix(os: &str, arch: &str) -> Option<String> {
        let os = match os {
            "windows" => "windows",
            "macos" => "macos",
            "linux" => "linux",
            _ => return None,
        };
        let arch = match arch {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            "x86" => "386",
            _ => return None,
        };
        let ext = if os == "linux" { "tar.gz" } else { "zip" };
        Some(format!("_{os}_{arch}.{ext}"))
    }

    /// Downloads the latest official `ant` into `dir`, checks it against
    /// the release's checksums and returns the program's path. No Go or
    /// package manager needed.
    pub fn install(dir: &std::path::Path) -> Result<PathBuf, String> {
        use crate::self_update::{Progress, checksum_for, download_checked, fetch_text};
        let release = crate::update::latest_release(RELEASES).map_err(|e| e.to_string())?;
        let suffix = asset_suffix(std::env::consts::OS, std::env::consts::ARCH)
            .ok_or("Anthropic publishes no ant for this computer")?;
        let find = |end: &str| {
            release
                .assets
                .iter()
                .find(|a| a.name.starts_with("ant_") && a.name.ends_with(end))
        };
        let asset = find(&suffix).ok_or_else(|| format!("the release has no ant{suffix}"))?;
        let sums = find("_checksums.txt").ok_or("the release has no checksums")?;
        let list = fetch_text(&sums.url).map_err(|e| e.to_string())?;
        let want = checksum_for(&list, &asset.name)
            .ok_or_else(|| format!("the checksums do not list {}", asset.name))?;
        let target = dir.join(format!("ant-{}", release.version));
        let _ = std::fs::remove_dir_all(&target);
        std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        let archive = target.join(&asset.name);
        download_checked(asset, &want, &archive, &Progress::default())
            .map_err(|e| e.to_string())?;
        // tar reads .tar.gz everywhere and .zip on Windows 10+ and macOS.
        let mut tar = Command::new("tar");
        crate::cli::no_window(&mut tar);
        let ok = tar
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&target)
            .status()
            .is_ok_and(|s| s.success());
        let _ = std::fs::remove_file(&archive);
        let exe = target.join(if cfg!(windows) { "ant.exe" } else { "ant" });
        if !ok || !exe.is_file() {
            return Err("could not unpack ant".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755));
        }
        Ok(exe)
    }

    /// A command for `ant` that opens no console window on Windows.
    fn quiet(p: &std::path::Path) -> Command {
        let mut c = Command::new(p);
        crate::cli::no_window(&mut c);
        c
    }

    /// Apache Ant, the Java build tool, has the same name.
    fn is_apache_ant(p: &std::path::Path) -> bool {
        quiet(p)
            .arg("-version")
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|o| {
                let text = String::from_utf8_lossy(&o.stdout) + String::from_utf8_lossy(&o.stderr);
                text.contains("Apache Ant")
            })
    }

    fn program(configured: &str) -> Result<PathBuf, AiError> {
        find(configured)
            .ok_or_else(|| AiError::SignIn("the Anthropic CLI (ant) is not installed".into()))
    }

    /// Retries while the program file is still busy ("Text file busy"), as
    /// right after it was written, e.g. by an install.
    fn busy_retry<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
        for _ in 0..40 {
            match f() {
                Err(e) if e.raw_os_error() == Some(26) && cfg!(unix) => {
                    std::thread::sleep(Duration::from_millis(25))
                }
                r => return r,
            }
        }
        f()
    }

    fn run(configured: &str, args: &[&str]) -> Result<std::process::Output, AiError> {
        let p = program(configured)?;
        busy_retry(|| quiet(&p).args(args).stdin(Stdio::null()).output()).map_err(|e| {
            AiError::Start {
                program: p.display().to_string(),
                detail: e.to_string(),
            }
        })
    }

    /// Tokens live for a while; ask again after this, or on a 401.
    const TOKEN_TTL: Duration = Duration::from_secs(5 * 60);
    /// Tokens by CLI (the configured program), with when they were read.
    static TOKENS: Mutex<Vec<(String, String, Instant)>> = Mutex::new(Vec::new());

    pub(crate) fn forget_token(configured: &str) {
        TOKENS.lock().unwrap().retain(|(who, ..)| who != configured);
    }

    /// A short-lived access token (`ant auth print-credentials
    /// --access-token`, which renews it when needed).
    pub fn token(configured: &str, force: bool) -> Result<String, AiError> {
        if !force
            && let Some((_, t, _)) = TOKENS
                .lock()
                .unwrap()
                .iter()
                .find(|(who, _, at)| who == configured && at.elapsed() < TOKEN_TTL)
        {
            return Ok(t.clone());
        }
        let out = run(configured, &["auth", "print-credentials", "--access-token"])?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if !out.status.success() || text.is_empty() || text.contains(char::is_whitespace) {
            let err = String::from_utf8_lossy(&out.stderr);
            forget_token(configured);
            return Err(AiError::SignIn(if err.trim().is_empty() {
                "not signed in to Anthropic".into()
            } else {
                err.trim().chars().take(300).collect()
            }));
        }
        let mut tokens = TOKENS.lock().unwrap();
        tokens.retain(|(who, ..)| who != configured);
        tokens.push((configured.to_owned(), text.clone(), Instant::now()));
        Ok(text)
    }

    /// What `ant auth status` says.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Status {
        NotInstalled,
        SignedOut,
        /// Signed in; the lines of its Credentials block, for display.
        SignedIn(Vec<String>),
    }

    /// Reads the Credentials block of `ant auth status`: signed in when it
    /// has an `(active)` row.
    pub fn status(configured: &str) -> Status {
        if find(configured).is_none() {
            return Status::NotInstalled;
        }
        let Ok(out) = run(configured, &["auth", "status"]) else {
            return Status::NotInstalled;
        };
        parse_status(&String::from_utf8_lossy(&out.stdout))
    }

    pub(crate) fn parse_status(text: &str) -> Status {
        let mut lines = text
            .lines()
            .skip_while(|l| !l.trim_start().starts_with("Credentials"));
        lines.next();
        let block: Vec<String> = lines
            .take_while(|l| l.starts_with(char::is_whitespace) && !l.trim().is_empty())
            .map(|l| l.trim().to_owned())
            .collect();
        if block.iter().any(|l| l.starts_with("(active)")) {
            Status::SignedIn(block)
        } else {
            Status::SignedOut
        }
    }

    /// Runs the browser sign-in: `ant auth login --no-browser
    /// --callback-port PORT`, handing the URL it prints to `open_url` (the
    /// browser comes back to that port, so nothing is pasted). Returns once
    /// the CLI finishes, or [`AiError::Cancelled`].
    pub fn login(
        configured: &str,
        cancel: &AtomicBool,
        open_url: &mut dyn FnMut(&str),
    ) -> Result<(), AiError> {
        let p = program(configured)?;
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .unwrap_or(8765);
        let mut child = busy_retry(|| {
            quiet(&p)
                .args(["auth", "login", "--no-browser", "--callback-port"])
                .arg(port.to_string())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
        })
        .map_err(|e| AiError::Start {
            program: p.display().to_string(),
            detail: e.to_string(),
        })?;
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        for pipe in [
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let tx = tx.clone();
            std::thread::spawn(move || {
                use std::io::BufRead;
                for line in std::io::BufReader::new(pipe).lines().map_while(Result::ok) {
                    let _ = tx.send(line);
                }
            });
        }
        drop(tx);
        let mut opened = false;
        let mut log = String::new();
        loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AiError::Cancelled);
            }
            while let Ok(line) = rx.try_recv() {
                if !opened && let Some(url) = first_url(&line) {
                    opened = true;
                    open_url(url);
                }
                log.push_str(&line);
                log.push('\n');
            }
            if let Ok(Some(status)) = child.try_wait() {
                while let Ok(line) = rx.recv_timeout(Duration::from_millis(50)) {
                    log.push_str(&line);
                    log.push('\n');
                }
                forget_token(configured);
                return if status.success() {
                    Ok(())
                } else {
                    Err(AiError::SignIn(
                        log.lines()
                            .rev()
                            .find(|l| !l.trim().is_empty())
                            .unwrap_or("sign-in failed")
                            .trim()
                            .to_owned(),
                    ))
                };
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub(crate) fn first_url(line: &str) -> Option<&str> {
        let start = line.find("https://")?;
        let rest = &line[start..];
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '>' | ')'))
            .unwrap_or(rest.len());
        Some(&rest[..end])
    }

    /// `ant auth logout`.
    pub fn logout(configured: &str) -> Result<(), AiError> {
        forget_token(configured);
        let out = run(configured, &["auth", "logout"])?;
        if out.status.success() {
            Ok(())
        } else {
            Err(AiError::SignIn(
                String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            ))
        }
    }
}
