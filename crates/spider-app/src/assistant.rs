//! The AI assistant of a repository tab: the conversation (run on a thread
//! by `spider_core::agent`), the approval cards of the changes it asks for,
//! and the routine suggestions found in the background without any AI.
//!
//! Reading tools run on their own. A change waits on a card; "Run" queues
//! `Op::Ai(AiOp::Git)`, which takes a restore point first (every `Op::Ai`
//! does, see `timeline.rs`) and runs like any operation (live output,
//! Activity, toasts). Its output goes back to the model through a [`Slot`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use serde::{Deserialize, Serialize};
use spider_core::agent::classify::Danger;
use spider_core::agent::routines::{self, Suggestion};
use spider_core::agent::tools::{AppAction, Plan, Toolbox};
use spider_core::agent::{self, Agent, Event, Outcome, Pending};
use spider_core::ai::chat::Stop;
use spider_core::cli::Git;
use spider_core::secrets::{Allowlist, Scanner};
use spider_core::{Oid, short};

use crate::ai::Config;
use crate::tab::RepoTab;

// ----- Settings -----

/// Settings > AI > Routines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoutinePrefs {
    pub enabled: bool,
    pub worktrees: bool,
    pub merged_branches: bool,
    pub gone_branches: bool,
    pub review: bool,
    pub unpushed: bool,
    pub unpushed_days: u32,
    pub stashes: bool,
    pub stash_days: u32,
    pub stopped: bool,
    /// "Don't ask again": `repository\nkey`.
    pub dismissed: BTreeSet<String>,
    /// The head reviewed (or not to review) per `repository\nbranch`.
    pub reviewed: BTreeMap<String, String>,
}

impl Default for RoutinePrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            worktrees: true,
            merged_branches: true,
            gone_branches: true,
            review: true,
            unpushed: true,
            unpushed_days: 3,
            stashes: true,
            stash_days: 30,
            stopped: true,
            dismissed: BTreeSet::new(),
            reviewed: BTreeMap::new(),
        }
    }
}

impl RoutinePrefs {
    pub fn options(&self) -> routines::Options {
        routines::Options {
            worktrees: self.worktrees,
            merged_branches: self.merged_branches,
            gone_branches: self.gone_branches,
            review: self.review,
            unpushed_days: self.unpushed.then_some(self.unpushed_days.max(1)),
            stash_days: self.stashes.then_some(self.stash_days.max(1)),
            stopped: self.stopped,
        }
    }

    pub fn is_dismissed(&self, repo: &Path, key: &str) -> bool {
        self.dismissed.contains(&repo_key(repo, key))
    }

    /// Reviewed heads of `repo`'s branches.
    fn reviewed_in(&self, repo: &Path) -> HashMap<String, Oid> {
        let prefix = repo_key(repo, "");
        self.reviewed
            .iter()
            .filter_map(|(k, v)| {
                let branch = k.strip_prefix(&prefix)?;
                Some((branch.to_owned(), Oid::from_str(v).ok()?))
            })
            .collect()
    }
}

pub fn repo_key(repo: &Path, key: &str) -> String {
    format!("{}\n{key}", repo.display())
}

// ----- Commands -----

pub enum AssistantCmd {
    /// Show / hide the panel of the active tab (and focus its input).
    Toggle,
    Show,
    /// Open the panel and send this message.
    Ask(String),
    /// "Don't ask again" for a suggestion.
    Dismiss {
        repo: PathBuf,
        key: String,
    },
    /// The branch was reviewed at `head` (or the review was declined).
    Reviewed {
        repo: PathBuf,
        branch: String,
        head: Oid,
    },
    /// Dev step `assistant-card:ARGS` (and `assistant-run`): a change card,
    /// approved right away with `run`.
    DevCard {
        args: Vec<String>,
        run: bool,
    },
}

// ----- Slot -----

/// Where an approved command leaves its output for the model.
#[derive(Clone, Default)]
pub struct Slot(Arc<Mutex<Option<Result<String, String>>>>);

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Slot")
    }
}

impl Slot {
    pub fn set(&self, r: Result<String, String>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
    }

    pub fn take(&self) -> Option<Result<String, String>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

// ----- Conversation -----

/// One entry of the conversation as shown.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    User {
        text: String,
        attachments: Vec<String>,
    },
    Assistant(String),
    /// A tool that ran: what (`detail`), its output and whether it failed.
    Tool {
        name: String,
        detail: String,
        output: String,
        is_error: bool,
    },
    Notice(String),
    Error(String),
}

/// What the user attaches to a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attachment {
    Commit(Oid),
    LocalChanges,
}

impl Attachment {
    pub fn label(&self) -> String {
        match self {
            Attachment::Commit(id) => t!("Commit {}", short(*id)),
            Attachment::LocalChanges => t!("Local changes"),
        }
    }

    fn content(&self, git: &Git) -> String {
        let out = match self {
            Attachment::Commit(id) => git.run(&[
                "show",
                "--format=fuller",
                "--stat",
                "--patch",
                &id.to_string(),
            ]),
            Attachment::LocalChanges => git.run(&["diff", "HEAD", "--stat", "--patch"]),
        };
        out.unwrap_or_else(|e| e.to_string())
    }
}

/// A change the assistant (or a routine) wants to make.
#[derive(Debug, Clone)]
pub struct Card {
    /// The model's call it answers; `None` for a routine's suggestion.
    pub call_id: Option<String>,
    pub args: Vec<String>,
    pub reason: String,
    pub danger: Option<Danger>,
    pub state: CardState,
}

#[derive(Debug, Clone)]
pub enum CardState {
    Waiting,
    Running(Slot),
    Done { ok: bool },
    Declined,
}

impl Card {
    /// The full command line (`command_line` already starts with `git`).
    pub fn command(&self) -> String {
        spider_core::agent::classify::command_line(&self.args)
    }

    /// What the git subcommand does, in a few words, independent of what
    /// the model said.
    pub fn what_it_does(&self) -> Option<String> {
        let sub = self.args.iter().find(|a| !a.starts_with('-'))?;
        Some(match sub.as_str() {
            "add" => t!("Stages files for the next commit."),
            "am" | "apply" => t!("Applies a patch to the files."),
            "branch" => t!("Lists, creates, renames or deletes branches."),
            "checkout" | "switch" => t!("Switches to another branch or commit."),
            "cherry-pick" => t!("Copies commits onto the current branch."),
            "clean" => t!("Deletes untracked files."),
            "commit" => t!("Records the staged changes as a new commit."),
            "fetch" => t!("Downloads new commits from a remote without changing your branches."),
            "gc" | "prune" => t!("Cleans up and packs the repository's storage."),
            "log" => t!("Shows the commit history."),
            "merge" => t!("Joins another branch into the current one."),
            "mv" => t!("Moves or renames a file."),
            "pull" => t!("Downloads and joins the remote's changes into the current branch."),
            "push" => t!("Sends your commits to the remote."),
            "rebase" => t!("Replays commits on top of another base (rewrites them)."),
            "remote" => t!("Lists or changes the remotes."),
            "reset" => t!("Moves the current branch to another commit."),
            "restore" => t!("Restores files from a commit or from the index."),
            "revert" => t!("Makes a new commit that undoes an earlier one."),
            "rm" => t!("Removes files from the repository."),
            "stash" => t!("Puts local changes aside, or brings them back."),
            "tag" => t!("Lists, creates or deletes tags."),
            "worktree" => t!("Lists, adds or removes working folders of the repository."),
            _ => return None,
        })
    }

    pub fn waiting(&self) -> bool {
        matches!(self.state, CardState::Waiting)
    }
}

#[derive(Default)]
struct Shared {
    agent: Agent,
    items: Vec<Item>,
    running: bool,
    /// Calls the last run left waiting, for the UI to turn into cards.
    pending: Vec<Pending>,
}

/// The conversation of a tab.
pub struct Session {
    shared: Arc<Mutex<Shared>>,
    cancel: Arc<AtomicBool>,
    repo: PathBuf,
    /// Whether the first message (with the repository's context) was sent.
    started: bool,
}

fn lock(m: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The instructions of the assistant.
pub fn system_prompt(repo: &str) -> String {
    format!(
        "You are the assistant built into Spider, a Git client, working in the repository \"{repo}\". \
Answer in {lang}, briefly, in Markdown.\n\
Use the reading tools freely to look at the repository before answering. \
To change anything, use the `git` tool with a one-sentence reason: the user sees the exact command, approves or declines it, \
and Spider takes a restore point first. Ask for one change at a time and explain what it does. \
Never suggest programs other than git. If the user declines a command, do not retry it; ask what they prefer. \
Prefer safe forms (`branch -d` over `-D`, `push --force-with-lease` over `--force`).",
        lang = crate::ai::language()
    )
}

impl Session {
    pub fn new(repo: &Path) -> Self {
        let name = repo
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self {
            shared: Arc::new(Mutex::new(Shared {
                agent: Agent::new(system_prompt(&name)),
                ..Default::default()
            })),
            cancel: Arc::new(AtomicBool::new(false)),
            repo: repo.to_path_buf(),
            started: false,
        }
    }

    pub fn items(&self) -> Vec<Item> {
        lock(&self.shared).items.clone()
    }

    pub fn running(&self) -> bool {
        lock(&self.shared).running
    }

    pub fn is_empty(&self) -> bool {
        lock(&self.shared).items.is_empty()
    }

    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn push_item(&self, item: Item) {
        lock(&self.shared).items.push(item);
    }

    fn take_pending(&self) -> Vec<Pending> {
        std::mem::take(&mut lock(&self.shared).pending)
    }

    /// Answers a call that waited (the user ran or declined it).
    pub fn resolve(&self, id: &str, output: String, is_error: bool) {
        lock(&self.shared).agent.resolve(id, output, is_error);
    }

    /// Whether the model has results to read and nothing else waits.
    fn ready(&self) -> bool {
        let s = lock(&self.shared);
        !s.running && s.agent.ready()
    }

    /// Sends the user's message (with the repository's context the first
    /// time) and runs the model. Calls still waiting are declined.
    pub fn send(
        &mut self,
        ctx: &egui::Context,
        cfg: &Config,
        text: String,
        context: Option<String>,
        attachments: Vec<Attachment>,
    ) {
        {
            let mut s = lock(&self.shared);
            s.agent.cancel_waiting();
            s.items.push(Item::User {
                text: text.clone(),
                attachments: attachments.iter().map(Attachment::label).collect(),
            });
        }
        let context = if self.started { None } else { context };
        self.started = true;
        self.start(ctx, cfg, Some((text, context, attachments)));
    }

    /// Runs the model on a thread (after the message, when there is one).
    fn start(
        &mut self,
        ctx: &egui::Context,
        cfg: &Config,
        message: Option<(String, Option<String>, Vec<Attachment>)>,
    ) {
        self.cancel = Arc::new(AtomicBool::new(false));
        let (shared, cancel, ctx, cfg) = (
            self.shared.clone(),
            self.cancel.clone(),
            ctx.clone(),
            cfg.clone(),
        );
        let git = Git::new(&self.repo);
        let mut agent = {
            let mut s = lock(&shared);
            s.running = true;
            std::mem::take(&mut s.agent)
        };
        std::thread::spawn(move || {
            let (scanner, _) = Scanner::new(&cfg.secrets, Allowlist::default());
            let mask = move |text: &str| spider_core::ai::redact::redact(&scanner, "", text).text;
            if let Some((text, context, attachments)) = message {
                let mut full = String::new();
                if let Some(c) = context {
                    full.push_str(&c);
                    full.push_str("\n\n");
                }
                full.push_str(&text);
                for a in &attachments {
                    let body = spider_core::ai::cap(&a.content(&git), cfg.max).0;
                    full.push_str(&format!(
                        "\n\n<attachment name=\"{}\">\n{body}\n</attachment>",
                        a.label()
                    ));
                }
                agent.say(mask(&full));
            }
            let mut toolbox = Toolbox::new(git);
            toolbox.redact = Box::new(mask);
            let result = if cfg.enabled {
                let mut fresh = true;
                agent::run(&mut agent, &cfg.provider, &toolbox, &cancel, &mut |e| {
                    let mut s = lock(&shared);
                    match e {
                        Event::Turn => fresh = true,
                        Event::Text(t) => {
                            match s.items.last_mut() {
                                Some(Item::Assistant(a)) if !fresh => a.push_str(t),
                                _ => s.items.push(Item::Assistant(t.to_owned())),
                            }
                            fresh = false;
                        }
                        Event::ToolRan {
                            call,
                            output,
                            is_error,
                        } => {
                            s.items.push(Item::Tool {
                                name: call.name.clone(),
                                detail: call_detail(&call.name, &call.input),
                                output: output.to_owned(),
                                is_error,
                            });
                            fresh = true;
                        }
                    }
                    ctx.request_repaint();
                })
            } else {
                Err(spider_core::ai::AiError::Missing("AI"))
            };
            let mut s = lock(&shared);
            s.agent = agent;
            s.running = false;
            match result {
                Ok(Outcome::Waiting(p)) => s.pending = p,
                Ok(Outcome::Done(stop)) => match stop {
                    Stop::EndTurn | Stop::ToolUse => {}
                    Stop::MaxTokens => s
                        .items
                        .push(Item::Notice(t!("The answer was cut at the output limit."))),
                    Stop::Refusal(why) => s.items.push(Item::Error(match why {
                        Some(w) if !w.is_empty() => t!("The model declined to answer: {}", w),
                        _ => t!("The model declined to answer this request."),
                    })),
                    Stop::Other(why) => s.items.push(Item::Notice(why)),
                },
                Err(spider_core::ai::AiError::Cancelled) => {
                    s.items.push(Item::Notice(t!("Stopped.")))
                }
                Err(spider_core::ai::AiError::Missing("AI")) => s
                    .items
                    .push(Item::Error(t!("AI is off. Turn it on in Settings > AI."))),
                Err(e) => s.items.push(Item::Error(crate::ai::error_text(&e))),
            }
            ctx.request_repaint();
        });
    }
}

/// A short description of a call for the conversation: `git log -n5`.
pub fn call_detail(name: &str, input: &serde_json::Value) -> String {
    let call = spider_core::ai::chat::ToolCall {
        id: String::new(),
        name: name.to_owned(),
        input: input.clone(),
        invalid: None,
    };
    match spider_core::agent::tools::plan(&call) {
        Plan::Read(args) | Plan::Write { args, .. } => {
            format!("git {}", spider_core::agent::classify::command_line(&args))
        }
        Plan::ReadFile { path, start, lines } => {
            t!("{} (lines {}–{})", path, start, start + lines - 1)
        }
        _ => name.to_owned(),
    }
}

// ----- Routines -----

/// The suggestions of a tab, refreshed in the background.
#[derive(Default)]
pub struct Routines {
    found: Arc<Mutex<Option<Vec<Suggestion>>>>,
    busy: Arc<AtomicBool>,
    fingerprint: Option<u64>,
    at: Option<Instant>,
    /// The last result, kept while a new one is computed.
    pub list: Vec<Suggestion>,
}

const RECHECK: Duration = Duration::from_secs(300);

impl Routines {
    /// Starts a check when the repository changed or a while has passed.
    pub fn tick(&mut self, tab: &RepoTab, prefs: &RoutinePrefs, ctx: &egui::Context) {
        if let Some(list) = self.found.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.list = list;
        }
        if !prefs.enabled {
            self.list.clear();
            return;
        }
        let fp = fingerprint(tab, prefs);
        let stale = self.at.is_none_or(|t| t.elapsed() > RECHECK);
        if (Some(fp) == self.fingerprint && !stale) || self.busy.load(Ordering::Relaxed) {
            return;
        }
        self.fingerprint = Some(fp);
        self.at = Some(Instant::now());
        self.busy.store(true, Ordering::Relaxed);
        let (found, busy, ctx) = (self.found.clone(), self.busy.clone(), ctx.clone());
        let path = tab.path().to_path_buf();
        let opts = prefs.options();
        let reviewed = prefs.reviewed_in(&path);
        std::thread::spawn(move || {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let list = spider_core::Repo::open(&path)
                .and_then(|repo| routines::detect(&repo, &opts, &|b| reviewed.get(b).copied(), now))
                .unwrap_or_default();
            *found.lock().unwrap_or_else(|e| e.into_inner()) = Some(list);
            busy.store(false, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }

    /// Checks again at the next tick.
    pub fn invalidate(&mut self) {
        self.fingerprint = None;
    }
}

fn fingerprint(tab: &RepoTab, prefs: &RoutinePrefs) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tab.head_oid.hash(&mut h);
    tab.head.hash(&mut h);
    for b in &tab.branches {
        (&b.name, b.target, &b.missing_upstream, b.ahead_behind).hash(&mut h);
    }
    tab.stashes.len().hash(&mut h);
    for w in &tab.worktrees {
        (&w.path, &w.branch).hash(&mut h);
    }
    format!("{:?}", tab.state).hash(&mut h);
    format!("{:?}", prefs.options()).hash(&mut h);
    prefs.reviewed.len().hash(&mut h);
    h.finish()
}

// ----- The tab's assistant -----

/// The assistant panel of a tab.
#[derive(Default)]
pub struct TabAssistant {
    pub open: bool,
    pub session: Option<Session>,
    pub cards: Vec<Card>,
    pub routines: Routines,
    pub input: String,
    pub attachments: Vec<Attachment>,
    pub focus_input: bool,
    /// Suggestions shown plus cards waiting, for the badge.
    pub badge: usize,
    pub cache: egui_commonmark::CommonMarkCache,
}

impl TabAssistant {
    pub fn session(&mut self, repo: &Path) -> &mut Session {
        self.session.get_or_insert_with(|| Session::new(repo))
    }

    pub fn new_conversation(&mut self) {
        if let Some(s) = &self.session {
            s.stop();
        }
        self.session = None;
        self.cards.retain(|c| c.call_id.is_none() && !c.waiting());
        self.attachments.clear();
    }

    /// Sends what is in the input box.
    pub fn send(&mut self, ctx: &egui::Context, cfg: &Config, repo: &Path, context: String) {
        let text = std::mem::take(&mut self.input);
        if text.trim().is_empty() {
            return;
        }
        let attachments = std::mem::take(&mut self.attachments);
        for c in self
            .cards
            .iter_mut()
            .filter(|c| c.call_id.is_some() && c.waiting())
        {
            c.state = CardState::Declined;
        }
        self.session(repo)
            .send(ctx, cfg, text, Some(context), attachments);
    }

    /// Every frame for the active tab: turns waiting calls into cards,
    /// hands finished commands back to the model and goes on when it can.
    /// Returns what the model asked the app to open.
    pub fn tick(&mut self, ctx: &egui::Context, cfg: &Config) -> Vec<AppAction> {
        let mut out = Vec::new();
        let Some(session) = &mut self.session else {
            return out;
        };
        for p in session.take_pending() {
            match p.plan {
                Plan::Write {
                    args,
                    reason,
                    danger,
                } => self.cards.push(Card {
                    call_id: Some(p.call_id),
                    args,
                    reason,
                    danger,
                    state: CardState::Waiting,
                }),
                Plan::App(action) => {
                    let said = match &action {
                        AppAction::Review { branch, .. } => format!(
                            "Opened Spider's AI review of {branch} in a window for the user."
                        ),
                        AppAction::PullRequest { .. } => "Opened the new pull request dialog with this title and description; the user checks it and creates it.".to_owned(),
                    };
                    session.push_item(Item::Tool {
                        name: p.tool,
                        detail: match &action {
                            AppAction::Review { branch, .. } => t!("AI review of {}", branch),
                            AppAction::PullRequest { title, .. } => {
                                t!("New pull request: {}", title)
                            }
                        },
                        output: String::new(),
                        is_error: false,
                    });
                    session.resolve(&p.call_id, said, false);
                    out.push(action);
                }
                _ => session.resolve(&p.call_id, "Not available.".into(), true),
            }
        }
        for card in &mut self.cards {
            let CardState::Running(slot) = &card.state else {
                continue;
            };
            let Some(result) = slot.take() else { continue };
            let (output, ok) = match result {
                Ok(o) if o.trim().is_empty() => ("(no output)".to_owned(), true),
                Ok(o) => (o, true),
                Err(e) => (e, false),
            };
            let (output, _) = spider_core::ai::cap(&output, spider_core::agent::tools::MAX_OUTPUT);
            card.state = CardState::Done { ok };
            self.routines.invalidate();
            session.push_item(Item::Tool {
                name: "git".into(),
                detail: card.command(),
                output: output.clone(),
                is_error: !ok,
            });
            if let Some(id) = &card.call_id {
                session.resolve(id, output, !ok);
            }
        }
        if session.ready() {
            session.start(ctx, cfg, None);
        }
        out
    }

    /// The user declined the card `i`.
    pub fn decline(&mut self, i: usize) {
        let Some(card) = self.cards.get_mut(i) else {
            return;
        };
        card.state = CardState::Declined;
        if let (Some(id), Some(s)) = (&card.call_id, &self.session) {
            s.resolve(id, "The user declined to run this command.".into(), true);
        }
    }

    /// The user approved the card `i`: the operation to queue.
    pub fn approve(&mut self, i: usize) -> Option<crate::command::Op> {
        let card = self.cards.get_mut(i)?;
        if !card.waiting() {
            return None;
        }
        let slot = Slot::default();
        card.state = CardState::Running(slot.clone());
        Some(crate::command::Op::Ai(crate::ai::AiOp::Git {
            args: card.args.clone(),
            slot,
        }))
    }

    /// A card for a routine's change.
    pub fn propose(&mut self, args: Vec<String>, reason: String) {
        if self.cards.iter().any(|c| c.args == args && c.waiting()) {
            return;
        }
        let danger = match spider_core::agent::classify::classify(&args) {
            spider_core::agent::classify::Access::Write { danger } => danger,
            _ => None,
        };
        self.cards.push(Card {
            call_id: None,
            args,
            reason,
            danger,
            state: CardState::Waiting,
        });
    }

    pub fn waiting_cards(&self) -> usize {
        self.cards.iter().filter(|c| c.waiting()).count()
    }
}

/// The repository's context sent with the first message.
pub fn context(tab: &RepoTab) -> String {
    let branch = tab.head.clone().unwrap_or_else(|| "(detached HEAD)".into());
    let mut lines = vec![
        format!("Repository: {}", tab.name),
        format!("Current branch: {branch}"),
    ];
    if let Some(b) = tab
        .branches
        .iter()
        .find(|b| b.is_head && b.kind == spider_core::BranchKind::Local)
    {
        match (&b.upstream, b.ahead_behind) {
            (Some(up), Some((a, be))) => {
                lines.push(format!("Upstream: {up} ({a} ahead, {be} behind)"))
            }
            (Some(up), None) => lines.push(format!("Upstream: {up}")),
            _ => lines.push("Upstream: none".into()),
        }
    }
    if tab.state != spider_core::RepoState::Clean {
        lines.push(format!("In progress: {:?}", tab.state));
    }
    let s = &tab.status;
    lines.push(format!(
        "Local changes: {} staged, {} unstaged, {} conflicted",
        s.staged.len(),
        s.unstaged.len(),
        s.conflicted.len()
    ));
    format!("<context>\n{}\n</context>", lines.join("\n"))
}
