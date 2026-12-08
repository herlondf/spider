//! Reviewing a pull request (merge request on GitLab) inside Ferrum: its
//! description, reviewers and conversation, the changed files in the diff
//! viewer with comments on lines, reviews (comment / approve / request
//! changes), merging and closing, and the CI checks.
//!
//! Also the CI state of the requests in the list and of the current branch
//! (status bar). Requests to the service run on their own threads
//! (`hosted::Pending`); checks still running are asked again every
//! [`PENDING_EVERY`].

use std::collections::HashMap;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText};
use ferrum_core::forge::review::{
    self, Capabilities, ChangedFile, Check, CheckState, DraftComment, MergeMethod, PullDetail,
    RequestState, ReviewEvent, ReviewerState, Thread,
};
use ferrum_core::forge::{Credentials, HostedRepo, PullRequest};
use ferrum_core::model::FileDiff;

use crate::command::{Command, Commands};
use crate::hosted::{Pending, take_done};
use crate::icons;
use crate::settings::Settings;
use crate::tab::RepoTab;
use crate::ui::diff_view::{self, DiffAction, DiffMode};
use crate::ui::forge::parse_timestamp;
use crate::util::{now_secs, relative_time};

/// How often checks still running are asked again.
const PENDING_EVERY: Duration = Duration::from_secs(30);
/// How often finished checks of the current branch are asked again.
const DONE_EVERY: Duration = Duration::from_secs(300);
/// Requests in the list whose checks are loaded.
const LIST_CHECKS: usize = 30;

// ----- State -----

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum DetailTab {
    #[default]
    Conversation,
    Files,
    Checks,
}

/// The request being reviewed (`PrState::detail`).
pub struct PrDetailState {
    pub summary: PullRequest,
    pub detail: Option<PullDetail>,
    pub threads: Option<Vec<Thread>>,
    pub threads_error: Option<String>,
    pub files: Option<Vec<(ChangedFile, FileDiff)>>,
    pub files_error: Option<String>,
    pub checks: Option<Vec<Check>>,
    pub checks_error: Option<String>,
    pub error: Option<String>,
    pub tab: DetailTab,
    pub selected_file: usize,
    /// Inline comments waiting for the review to be sent.
    pub drafts: Vec<DraftComment>,
    creds: Option<Option<Credentials>>,
    loading: Option<Pending<Loaded>>,
    files_loading: Option<Pending<Vec<ChangedFile>>>,
    checks_loading: Option<Pending<Vec<Check>>>,
    checks_at: Option<Instant>,
    action: Option<(Act, Pending<String>)>,
    comment: String,
    review_body: String,
    draft_edit: Option<DraftComment>,
    replies: HashMap<String, String>,
    merge_confirm: Option<MergeMethod>,
    close_confirm: bool,
    md: egui_commonmark::CommonMarkCache,
}

struct Loaded {
    detail: PullDetail,
    threads: Result<Vec<Thread>, String>,
}

/// What a running action was, to clear its editor when it succeeds.
#[derive(Clone, PartialEq, Eq)]
enum Act {
    Comment,
    Reply(String),
    Resolve,
    Review,
    Merge,
    SetOpen,
    Rerun,
}

impl PrDetailState {
    fn new(pr: PullRequest) -> Self {
        Self {
            summary: pr,
            detail: None,
            threads: None,
            threads_error: None,
            files: None,
            files_error: None,
            checks: None,
            checks_error: None,
            error: None,
            tab: DetailTab::default(),
            selected_file: 0,
            drafts: Vec::new(),
            creds: None,
            loading: None,
            files_loading: None,
            checks_loading: None,
            checks_at: None,
            action: None,
            comment: String::new(),
            review_body: String::new(),
            draft_edit: None,
            replies: HashMap::new(),
            merge_confirm: None,
            close_confirm: false,
            md: Default::default(),
        }
    }

    pub fn number(&self) -> u64 {
        self.summary.number
    }

    pub fn busy(&self) -> bool {
        self.action.is_some()
    }

    pub fn loading(&self) -> bool {
        self.loading.is_some() || self.files_loading.is_some() || self.checks_loading.is_some()
    }
}

/// CI state of the requests in the list: number -> summary.
#[derive(Default)]
pub struct ListChecks {
    pub states: HashMap<u64, CheckState>,
    /// (number, head) of the requests the states are for.
    loaded_for: Vec<(u64, String)>,
    loading: Option<Pending<Vec<(u64, CheckState)>>>,
    at: Option<Instant>,
}

/// CI checks of the current branch's pushed commit.
#[derive(Default)]
pub struct HeadChecks {
    pub sha: String,
    pub checks: Vec<Check>,
    loading: Option<(String, Pending<Vec<Check>>)>,
    at: Option<Instant>,
}

/// Opens the review view of `pr`.
pub fn open(tab: &mut RepoTab, pr: &PullRequest) {
    tab.prs.detail = Some(Box::new(PrDetailState::new(pr.clone())));
}

// ----- Checks: look -----

pub fn state_icon(state: CheckState) -> &'static str {
    match state {
        CheckState::Success => icons::CHECK_CIRCLE,
        CheckState::Failure => icons::X_CIRCLE,
        CheckState::Pending => icons::CLOCK,
        CheckState::Skipped => icons::CIRCLE_DASHED,
    }
}

pub fn state_color(ui: &egui::Ui, state: CheckState) -> Color32 {
    match state {
        CheckState::Success => crate::util::added_color(ui),
        CheckState::Failure => crate::util::removed_color(ui),
        CheckState::Pending => Color32::from_rgb(0xd4, 0x9a, 0x1c),
        CheckState::Skipped => ui.visuals().weak_text_color(),
    }
}

pub fn state_name(state: CheckState) -> String {
    match state {
        CheckState::Success => t!("Checks passed"),
        CheckState::Failure => t!("Checks failed"),
        CheckState::Pending => t!("Checks running"),
        CheckState::Skipped => t!("Checks skipped"),
    }
}

/// "3 passed, 1 failed, 2 running".
pub fn counts(checks: &[Check]) -> String {
    let n = |s: CheckState| checks.iter().filter(|c| c.state == s).count();
    let mut parts = Vec::new();
    for (state, label) in [
        (CheckState::Failure, t!("{} failed", n(CheckState::Failure))),
        (
            CheckState::Pending,
            t!("{} running", n(CheckState::Pending)),
        ),
        (CheckState::Success, t!("{} passed", n(CheckState::Success))),
        (
            CheckState::Skipped,
            t!("{} skipped", n(CheckState::Skipped)),
        ),
    ] {
        if n(state) > 0 {
            parts.push(label);
        }
    }
    parts.join(", ")
}

/// How long a check ran (or has been running).
fn duration(c: &Check, now: i64) -> Option<String> {
    let start = parse_timestamp(&c.started_at)?;
    let end = parse_timestamp(&c.completed_at).unwrap_or(now);
    let secs = (end - start).max(0);
    Some(if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{}h {}m", secs / 3600, secs % 3600 / 60)
    })
}

fn icon_label(ui: &mut egui::Ui, state: CheckState) -> egui::Response {
    let text = RichText::new(state_icon(state)).color(state_color(ui, state));
    ui.add(egui::Label::new(text).sense(egui::Sense::click()))
}

/// Dev and test runs never talk to real services by themselves.
fn automatic_requests() -> bool {
    !(cfg!(test)
        || std::env::var_os("FERRUM_SCREENSHOT").is_some()
        || std::env::var_os("FERRUM_NO_UPDATE_CHECK").is_some())
}

// ----- Checks of the list and of the current branch -----

/// Loads the CI state of the listed requests, and again while some run.
pub fn list_checks_tick(ctx: &egui::Context, tab: &mut RepoTab, settings: &Settings) {
    let (Some(hosted), Some(list)) = (tab.hosted.clone(), tab.prs.list.as_ref()) else {
        return;
    };
    if !review::capabilities(hosted.kind).checks {
        return;
    }
    let st = &mut tab.prs.checks;
    if let Some(r) = take_done(&mut st.loading) {
        st.states = r.unwrap_or_default().into_iter().collect();
        st.at = Some(Instant::now());
    }
    let wanted: Vec<(u64, String)> = list
        .iter()
        .filter(|p| !p.head_sha.is_empty())
        .take(LIST_CHECKS)
        .map(|p| (p.number, p.head_sha.clone()))
        .collect();
    if wanted.is_empty() || st.loading.is_some() {
        return;
    }
    let running = st.states.values().any(|s| *s == CheckState::Pending);
    let due =
        st.loaded_for != wanted || (running && st.at.is_none_or(|t| t.elapsed() >= PENDING_EVERY));
    if running {
        ctx.request_repaint_after(PENDING_EVERY);
    }
    if !due {
        return;
    }
    st.loaded_for = wanted.clone();
    st.at = Some(Instant::now());
    let Some(creds) = crate::hosted::credentials(settings, &hosted) else {
        return;
    };
    st.loading = Some(Pending::spawn(ctx, move || {
        Ok(wanted
            .iter()
            .filter_map(|(n, sha)| {
                let list = review::checks(&hosted, &creds, sha).ok()?;
                Some((*n, review::summarize(&list)?))
            })
            .collect())
    }));
}

/// The commit whose checks the status bar shows: the upstream of the
/// current branch (what was pushed).
fn pushed_head(tab: &RepoTab) -> Option<String> {
    let upstream = tab.current_branch()?.upstream.clone()?;
    tab.branches
        .iter()
        .find(|b| b.kind == ferrum_core::BranchKind::Remote && b.name == upstream)?
        .target
        .map(|id| id.to_string())
}

/// Keeps the checks of the current branch up to date (called every frame
/// for the active tab).
pub fn head_tick(ctx: &egui::Context, tab: &mut RepoTab, settings: &Settings) {
    let head = &mut tab.prs.head;
    if let Some((sha, pending)) = &head.loading
        && let Some(r) = pending.poll()
    {
        head.sha = sha.clone();
        head.checks = r.unwrap_or_default();
        head.loading = None;
        head.at = Some(Instant::now());
    }
    if !automatic_requests() {
        return;
    }
    let Some(hosted) = tab.hosted.clone() else {
        tab.prs.head = HeadChecks::default();
        return;
    };
    let Some(sha) = pushed_head(tab) else {
        tab.prs.head = HeadChecks::default();
        return;
    };
    let head = &mut tab.prs.head;
    if head.loading.is_some() {
        return;
    }
    let running = head.checks.iter().any(|c| c.state == CheckState::Pending);
    let every = if running { PENDING_EVERY } else { DONE_EVERY };
    let due = head.sha != sha || head.at.is_none_or(|t| t.elapsed() >= every);
    if !due {
        ctx.request_repaint_after(every);
        return;
    }
    if head.sha != sha {
        head.checks.clear();
        head.sha = sha.clone();
    }
    head.at = Some(Instant::now());
    let Some(creds) = crate::hosted::credentials(settings, &hosted) else {
        return;
    };
    let fetch = sha.clone();
    head.loading = Some((
        sha,
        Pending::spawn(ctx, move || {
            review::checks(&hosted, &creds, &fetch).map_err(|e| e.to_string())
        }),
    ));
}

/// The CI state of the current branch in the status bar; a click opens the
/// commit on the service, where its checks are listed.
pub fn head_badge(ui: &mut egui::Ui, tab: &RepoTab, cmds: &mut Commands) {
    let head = &tab.prs.head;
    let Some(state) = review::summarize(&head.checks) else {
        return;
    };
    let Some(hosted) = &tab.hosted else { return };
    let text = RichText::new(state_icon(state))
        .color(state_color(ui, state))
        .size(12.0);
    let mut tip = format!("{}: {}", state_name(state), counts(&head.checks));
    for c in head.checks.iter().take(12) {
        tip.push_str(&format!("\n{} {}", state_icon(c.state), c.name));
    }
    if ui
        .add(egui::Button::new(text).frame_when_inactive(false).small())
        .on_hover_text(tip)
        .clicked()
    {
        cmds.push(Command::OpenUrl(hosted.commit_url(&head.sha)));
    }
}

// ----- The review view -----

/// Starts loading the request, its threads and (after) files and checks.
fn load(ctx: &egui::Context, st: &mut PrDetailState, hosted: &HostedRepo) {
    let Some(Some(creds)) = st.creds.clone() else {
        st.error = Some(t!("Log in to {} to review.", hosted.kind.name()));
        return;
    };
    st.error = None;
    let (h, n) = (hosted.clone(), st.number());
    st.loading = Some(Pending::spawn(ctx, move || {
        let detail = review::pull_detail(&h, &creds, n).map_err(|e| e.to_string())?;
        let threads = review::threads(&h, &creds, &detail).map_err(|e| e.to_string());
        Ok(Loaded { detail, threads })
    }));
}

fn load_files(ctx: &egui::Context, st: &mut PrDetailState, hosted: &HostedRepo) {
    let (Some(Some(creds)), Some(detail)) = (st.creds.clone(), st.detail.clone()) else {
        return;
    };
    if !review::capabilities(hosted.kind).files {
        return;
    }
    let h = hosted.clone();
    st.files_loading = Some(Pending::spawn(ctx, move || {
        review::changed_files(&h, &creds, &detail).map_err(|e| e.to_string())
    }));
}

fn load_checks(ctx: &egui::Context, st: &mut PrDetailState, hosted: &HostedRepo) {
    let Some(Some(creds)) = st.creds.clone() else {
        return;
    };
    let sha = st
        .detail
        .as_ref()
        .map_or(st.summary.head_sha.clone(), |d| d.head_sha.clone());
    let h = hosted.clone();
    st.checks_at = Some(Instant::now());
    st.checks_loading = Some(Pending::spawn(ctx, move || {
        review::checks(&h, &creds, &sha).map_err(|e| e.to_string())
    }));
}

/// Runs an action on the service; its result becomes a toast.
fn act(
    ctx: &egui::Context,
    st: &mut PrDetailState,
    hosted: &HostedRepo,
    kind: Act,
    work: impl FnOnce(&HostedRepo, &Credentials) -> Result<String, String> + Send + 'static,
) {
    let Some(Some(creds)) = st.creds.clone() else {
        return;
    };
    let h = hosted.clone();
    st.action = Some((kind, Pending::spawn(ctx, move || work(&h, &creds))));
}

/// Polls the requests; returns a message for a toast (error or not).
fn poll(
    ctx: &egui::Context,
    st: &mut PrDetailState,
    hosted: &HostedRepo,
) -> Option<(bool, String)> {
    if let Some(r) = take_done(&mut st.loading) {
        match r {
            Ok(l) => {
                let first = st.detail.is_none();
                st.detail = Some(l.detail);
                match l.threads {
                    Ok(t) => {
                        st.threads = Some(t);
                        st.threads_error = None;
                    }
                    Err(e) => st.threads_error = Some(e),
                }
                if first || st.files.is_none() {
                    load_files(ctx, st, hosted);
                }
                load_checks(ctx, st, hosted);
            }
            Err(e) => st.error = Some(e),
        }
    }
    if let Some(r) = take_done(&mut st.files_loading) {
        match r {
            Ok(files) => {
                st.files = Some(
                    files
                        .into_iter()
                        .map(|f| {
                            let d = f.diff();
                            (f, d)
                        })
                        .collect(),
                );
                st.files_error = None;
                st.selected_file = st
                    .selected_file
                    .min(st.files.as_ref().map_or(0, |f| f.len().saturating_sub(1)));
            }
            Err(e) => st.files_error = Some(e),
        }
    }
    if let Some(r) = take_done(&mut st.checks_loading) {
        match r {
            Ok(c) => {
                st.checks = Some(c);
                st.checks_error = None;
            }
            Err(e) => st.checks_error = Some(e),
        }
    }
    // Checks still running: ask again.
    let running = st
        .checks
        .as_ref()
        .is_some_and(|c| c.iter().any(|c| c.state == CheckState::Pending));
    if running && st.checks_loading.is_none() {
        if st.checks_at.is_none_or(|t| t.elapsed() >= PENDING_EVERY) {
            load_checks(ctx, st, hosted);
        } else {
            ctx.request_repaint_after(PENDING_EVERY);
        }
    }
    let done = st.action.as_ref().and_then(|(_, p)| p.poll());
    let (kind, _) = st.action.take_if(|_| done.is_some())?;
    match done? {
        Ok(msg) => {
            match &kind {
                Act::Comment => st.comment.clear(),
                Act::Reply(id) => {
                    st.replies.remove(id);
                }
                Act::Review => {
                    st.review_body.clear();
                    st.drafts.clear();
                }
                Act::Merge => st.merge_confirm = None,
                Act::SetOpen => st.close_confirm = false,
                Act::Resolve | Act::Rerun => {}
            }
            if kind == Act::Rerun {
                load_checks(ctx, st, hosted);
            } else {
                load(ctx, st, hosted);
            }
            Some((false, msg))
        }
        Err(e) => Some((true, e)),
    }
}

/// The review view, in place of the list.
pub fn show(ui: &mut egui::Ui, tab: &mut RepoTab, settings: &Settings, cmds: &mut Commands) {
    let ctx = ui.ctx().clone();
    let Some(hosted) = tab.hosted.clone() else {
        tab.prs.detail = None;
        return;
    };
    let remote = crate::hosted::hosted_remote_name(tab).unwrap_or_else(|| "origin".into());
    let Some(st) = tab.prs.detail.as_deref_mut() else {
        return;
    };
    if st.creds.is_none() {
        st.creds = Some(crate::hosted::credentials(settings, &hosted));
        load(&ctx, st, &hosted);
    }
    let note = poll(&ctx, st, &hosted);
    let source = st.summary.source_branch.clone();
    match note {
        Some((true, e)) => tab.error(e),
        Some((false, m)) => tab.info(m),
        None => {}
    }
    let checkout = crate::ui::forge::checkout_command(tab, &remote, &source);
    let Some(st) = tab.prs.detail.as_deref_mut() else {
        return;
    };
    let caps = review::capabilities(hosted.kind);
    let mut back = false;

    header(ui, st, &hosted, caps, checkout, cmds, &mut back);
    if back {
        tab.prs.detail = None;
        return;
    }
    confirmations(ui, st, &hosted, caps);
    ui.separator();

    if let Some(err) = st.error.clone() {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.colored_label(ui.visuals().error_fg_color, format!("⚠ {err}"));
            if !caps.detail {
                ui.weak(t!(
                    "Reviewing {} requests in Ferrum is not supported yet.",
                    hosted.kind.name()
                ));
            }
            ui.horizontal(|ui| {
                ui.add_space(((ui.available_width() - 220.0) / 2.0).max(0.0));
                if caps.detail && ui.button(t!("Try again")).clicked() {
                    load(&ctx, st, &hosted);
                }
                if ui.button(t!("Open in browser")).clicked() {
                    cmds.push(Command::OpenUrl(st.summary.url.clone()));
                }
            });
        });
        return;
    }
    if st.detail.is_none() {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.spinner();
            ui.weak(t!("Loading…"));
        });
        return;
    }

    tabs_bar(ui, st, caps);
    ui.separator();
    match st.tab {
        DetailTab::Conversation => conversation(ui, st, &hosted, caps, cmds),
        DetailTab::Files => files_tab(ui, st, &hosted, caps, cmds),
        DetailTab::Checks => checks_tab(ui, st, &hosted, caps, cmds),
    }
}

fn header(
    ui: &mut egui::Ui,
    st: &mut PrDetailState,
    hosted: &HostedRepo,
    caps: Capabilities,
    checkout: Option<Command>,
    cmds: &mut Commands,
    back: &mut bool,
) {
    let ctx = ui.ctx().clone();
    let noun = hosted.kind.request_name();
    ui.horizontal(|ui| {
        if ui
            .button(icons::text(icons::ARROW_LEFT, t!("All {}s", noun)))
            .clicked()
        {
            *back = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let url = st
                .detail
                .as_ref()
                .map_or(st.summary.url.clone(), |d| d.url.clone());
            if ui
                .button(icons::text(icons::ARROW_SQUARE_OUT, t!("Open in browser")))
                .clicked()
            {
                cmds.push(Command::OpenUrl(url));
            }
            let label = t!("Check out {}", st.summary.source_branch);
            if ui
                .add_enabled(checkout.is_some(), egui::Button::new(label))
                .on_disabled_hover_text(t!("Fetch first, or the branch lives in a fork"))
                .clicked()
                && let Some(c) = checkout
            {
                cmds.push(c);
            }
            let busy = st.loading() || st.busy();
            if ui
                .add_enabled(!busy, egui::Button::new(t!("⟳ Refresh")))
                .clicked()
            {
                load(&ctx, st, hosted);
            }
            if busy {
                ui.spinner();
            }
            let open = st.detail.as_ref().map(|d| d.state);
            if caps.merge && open == Some(RequestState::Open) {
                if ui
                    .add_enabled(
                        !st.busy(),
                        egui::Button::new(icons::text(icons::GIT_MERGE, t!("Merge…"))),
                    )
                    .clicked()
                {
                    st.close_confirm = false;
                    st.merge_confirm = st
                        .detail
                        .as_ref()
                        .and_then(|d| d.merge_methods.first().copied())
                        .or(Some(MergeMethod::Merge));
                }
                if ui
                    .add_enabled(!st.busy(), egui::Button::new(t!("Close…")))
                    .clicked()
                {
                    st.merge_confirm = None;
                    st.close_confirm = true;
                }
            } else if caps.reopen
                && open == Some(RequestState::Closed)
                && ui
                    .add_enabled(!st.busy(), egui::Button::new(t!("Reopen")))
                    .clicked()
            {
                let n = st.number();
                act(&ctx, st, hosted, Act::SetOpen, move |h, c| {
                    review::set_open(h, c, n, true)
                        .map(|_| t!("Reopened #{}", n))
                        .map_err(|e| e.to_string())
                });
            }
        });
    });

    let d = st.detail.as_ref();
    let title = d.map_or(st.summary.title.as_str(), |d| d.title.as_str());
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("#{}", st.summary.number))
                .monospace()
                .size(18.0)
                .weak(),
        );
        ui.label(RichText::new(title).size(18.0).strong());
    });
    ui.horizontal_wrapped(|ui| {
        if let Some(d) = d {
            let (text, color) = match d.state {
                RequestState::Open => (t!("Open"), crate::util::added_color(ui)),
                RequestState::Merged => (t!("Merged"), Color32::from_rgb(0x8b, 0x5c, 0xf6)),
                RequestState::Closed => (t!("Closed"), crate::util::removed_color(ui)),
            };
            badge(ui, &text, color);
            if d.draft {
                badge(ui, &t!("Draft"), ui.visuals().weak_text_color());
            }
        }
        let s = &st.summary;
        ui.label(
            RichText::new(t!(
                "{} wants to merge {} into {}",
                s.author,
                s.source_branch,
                s.target_branch
            ))
            .weak(),
        );
        if let Some(t) = d.and_then(|d| parse_timestamp(&d.updated_at)) {
            ui.weak(format!(
                "· {}",
                t!("updated {}", relative_time(t, now_secs()))
            ));
        }
        if let Some(checks) = &st.checks
            && let Some(state) = review::summarize(checks)
        {
            let resp = icon_label(ui, state).on_hover_text(format!(
                "{}: {}",
                state_name(state),
                counts(checks)
            ));
            if resp.clicked() {
                st.tab = DetailTab::Checks;
            }
        }
    });
}

fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, color))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(color).size(11.0));
        });
}

/// The merge and close confirmations, under the header.
fn confirmations(
    ui: &mut egui::Ui,
    st: &mut PrDetailState,
    hosted: &HostedRepo,
    caps: Capabilities,
) {
    let ctx = ui.ctx().clone();
    let Some(detail) = st.detail.clone() else {
        return;
    };
    if let Some(mut method) = st.merge_confirm {
        crate::theme::card(ui).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(t!("Merge #{} into {}", detail.number, detail.target_branch));
                egui::ComboBox::from_id_salt("pr-merge-method")
                    .selected_text(method_name(method))
                    .show_ui(ui, |ui| {
                        for m in &detail.merge_methods {
                            ui.selectable_value(&mut method, *m, method_name(*m));
                        }
                    });
                st.merge_confirm = Some(method);
                if detail.mergeable == Some(false) {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        t!("⚠ The service says it cannot be merged (conflicts or rules)."),
                    );
                }
                if let Some(state) = st.checks.as_deref().and_then(review::summarize)
                    && state != CheckState::Success
                    && state != CheckState::Skipped
                {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("⚠ {}", state_name(state)),
                    );
                }
                if ui
                    .add_enabled(!st.busy(), crate::theme::primary(t!("Merge")))
                    .clicked()
                {
                    act(&ctx, st, hosted, Act::Merge, move |h, c| {
                        review::merge(h, c, &detail, method)
                            .map(|_| t!("Merged #{}", detail.number))
                            .map_err(|e| e.to_string())
                    });
                    return;
                }
                if ui.add(crate::theme::secondary(t!("Cancel"))).clicked() {
                    st.merge_confirm = None;
                }
            });
        });
    } else if st.close_confirm {
        crate::theme::card(ui).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(if caps.reopen {
                    t!("Close #{} without merging?", detail.number)
                } else {
                    t!("Decline #{}? It cannot be reopened.", detail.number)
                });
                let n = detail.number;
                if ui
                    .add_enabled(!st.busy(), crate::theme::danger(t!("Close")))
                    .clicked()
                {
                    act(&ctx, st, hosted, Act::SetOpen, move |h, c| {
                        review::set_open(h, c, n, false)
                            .map(|_| t!("Closed #{}", n))
                            .map_err(|e| e.to_string())
                    });
                    return;
                }
                if ui.add(crate::theme::secondary(t!("Cancel"))).clicked() {
                    st.close_confirm = false;
                }
            });
        });
    }
}

fn method_name(m: MergeMethod) -> String {
    match m {
        MergeMethod::Merge => t!("Create a merge commit"),
        MergeMethod::Squash => t!("Squash and merge"),
        MergeMethod::Rebase => t!("Rebase and merge"),
    }
}

fn tabs_bar(ui: &mut egui::Ui, st: &mut PrDetailState, caps: Capabilities) {
    ui.horizontal(|ui| {
        let threads = st.threads.as_ref().map_or(0, Vec::len);
        let conv = icons::text(icons::CHAT_TEXT, t!("Conversation ({})", threads));
        ui.selectable_value(&mut st.tab, DetailTab::Conversation, conv);
        if caps.files {
            let files = match &st.files {
                Some(f) => t!("Files changed ({})", f.len()),
                None => t!("Files changed"),
            };
            ui.selectable_value(
                &mut st.tab,
                DetailTab::Files,
                icons::text(icons::FILES, files),
            );
        }
        let checks = match &st.checks {
            Some(c) => t!("Checks ({})", c.len()),
            None => t!("Checks"),
        };
        let icon = st
            .checks
            .as_deref()
            .and_then(review::summarize)
            .map_or(icons::CHECK_CIRCLE, state_icon);
        ui.selectable_value(&mut st.tab, DetailTab::Checks, icons::text(icon, checks));
        if !st.drafts.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let n = st.drafts.len();
                if ui
                    .link(t!("{} pending comments: finish the review", n))
                    .clicked()
                {
                    st.tab = DetailTab::Conversation;
                }
            });
        }
    });
}

fn markdown(ui: &mut egui::Ui, cache: &mut egui_commonmark::CommonMarkCache, text: &str) {
    egui_commonmark::CommonMarkViewer::new()
        .max_image_width(Some(ui.available_width().max(100.0) as usize))
        .show(ui, cache, text);
}

fn reviewer_icon(ui: &egui::Ui, s: ReviewerState) -> (&'static str, Color32, String) {
    match s {
        ReviewerState::Approved => (
            icons::CHECK_CIRCLE,
            crate::util::added_color(ui),
            t!("Approved"),
        ),
        ReviewerState::ChangesRequested => (
            icons::X_CIRCLE,
            crate::util::removed_color(ui),
            t!("Changes requested"),
        ),
        ReviewerState::Commented => (icons::CHAT_TEXT, ui.visuals().text_color(), t!("Commented")),
        ReviewerState::Pending => (
            icons::CLOCK,
            ui.visuals().weak_text_color(),
            t!("Review requested"),
        ),
        ReviewerState::Dismissed => (
            icons::PROHIBIT,
            ui.visuals().weak_text_color(),
            t!("Dismissed"),
        ),
    }
}

fn conversation(
    ui: &mut egui::Ui,
    st: &mut PrDetailState,
    hosted: &HostedRepo,
    caps: Capabilities,
    cmds: &mut Commands,
) {
    let ctx = ui.ctx().clone();
    let Some(detail) = st.detail.clone() else {
        return;
    };
    let open = detail.state == RequestState::Open;
    egui::ScrollArea::vertical()
        .id_salt("pr-conversation")
        .auto_shrink(false)
        .show(ui, |ui| {
            // Description, labels and reviewers.
            crate::theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if detail.body.trim().is_empty() {
                    ui.weak(t!("No description."));
                } else {
                    markdown(ui, &mut st.md, &detail.body);
                }
            });
            if !detail.labels.is_empty() || !detail.reviewers.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for l in &detail.labels {
                        badge(ui, l, crate::theme::accent(ui));
                    }
                    if !detail.reviewers.is_empty() {
                        ui.weak(t!("Reviewers:"));
                    }
                    for r in &detail.reviewers {
                        let (icon, color, what) = reviewer_icon(ui, r.state);
                        ui.label(icons::tinted(icon, color, &r.name))
                            .on_hover_text(what);
                    }
                });
            }
            ui.add_space(8.0);

            if let Some(e) = &st.threads_error {
                ui.colored_label(ui.visuals().error_fg_color, format!("⚠ {e}"));
            }
            let threads = st.threads.clone().unwrap_or_default();
            if threads.is_empty() && st.threads_error.is_none() {
                ui.weak(t!("No comments yet."));
            }
            for t in &threads {
                thread_card(ui, st, hosted, caps, t, open, cmds);
            }

            // New comment and review.
            ui.add_space(12.0);
            if caps.comment {
                ui.label(theme_strong(t!("Add a comment")));
                ui.add(
                    egui::TextEdit::multiline(&mut st.comment)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text(t!("Write a comment (Markdown)")),
                );
                let n = detail.number;
                let body = st.comment.trim().to_owned();
                if ui
                    .add_enabled(
                        !st.busy() && !body.is_empty(),
                        egui::Button::new(icons::text(icons::CHAT_TEXT, t!("Comment"))),
                    )
                    .clicked()
                {
                    act(&ctx, st, hosted, Act::Comment, move |h, c| {
                        review::add_comment(h, c, n, &body)
                            .map(|_| t!("Commented on #{}", n))
                            .map_err(|e| e.to_string())
                    });
                }
            }
            if open && (caps.approve || caps.comment) {
                ui.add_space(12.0);
                review_box(ui, st, hosted, caps, &detail);
            }
        });
}

fn theme_strong(text: String) -> RichText {
    crate::theme::strong(text)
}

fn thread_card(
    ui: &mut egui::Ui,
    st: &mut PrDetailState,
    hosted: &HostedRepo,
    caps: Capabilities,
    t: &Thread,
    open: bool,
    cmds: &mut Commands,
) {
    let ctx = ui.ctx().clone();
    let now = now_secs();
    let mut body = |ui: &mut egui::Ui, st: &mut PrDetailState| {
        for (i, c) in t.comments.iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(&c.author).strong());
                if let Some(ts) = parse_timestamp(&c.created_at) {
                    ui.weak(relative_time(ts, now));
                }
                if i == 0
                    && let Some(v) = t.verdict
                {
                    let (icon, color, what) = reviewer_icon(ui, v);
                    ui.label(icons::tinted(icon, color, what));
                }
                if !c.url.is_empty()
                    && ui
                        .small_button(icons::ARROW_SQUARE_OUT)
                        .on_hover_text(t!("Open in browser"))
                        .clicked()
                {
                    cmds.push(Command::OpenUrl(c.url.clone()));
                }
            });
            ui.push_id(("pr-comment", &t.id, i), |ui| {
                if !c.body.trim().is_empty() {
                    markdown(ui, &mut st.md, &c.body);
                }
            });
        }
        // Reply and resolve.
        ui.horizontal(|ui| {
            if let Some(resolved) = t.resolved
                && caps.resolve
            {
                let label = if resolved {
                    t!("Unresolve")
                } else {
                    t!("Resolve conversation")
                };
                if ui
                    .add_enabled(!st.busy(), egui::Button::new(label).small())
                    .clicked()
                {
                    let (thread, n) = (t.clone(), st.number());
                    act(&ctx, st, hosted, Act::Resolve, move |h, c| {
                        review::set_resolved(h, c, n, &thread, !resolved)
                            .map(|_| {
                                if resolved {
                                    t!("Conversation reopened")
                                } else {
                                    t!("Conversation resolved")
                                }
                            })
                            .map_err(|e| e.to_string())
                    });
                }
            }
            if t.reply_to.is_some()
                && caps.reply
                && !st.replies.contains_key(&t.id)
                && ui.small_button(t!("Reply…")).clicked()
            {
                st.replies.insert(t.id.clone(), String::new());
            }
        });
        if let Some(text) = st.replies.get_mut(&t.id) {
            ui.add(
                egui::TextEdit::multiline(text)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text(t!("Write a reply")),
            );
            let reply = text.trim().to_owned();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !st.busy() && !reply.is_empty(),
                        egui::Button::new(t!("Reply")),
                    )
                    .clicked()
                {
                    let (thread, n) = (t.clone(), st.number());
                    act(&ctx, st, hosted, Act::Reply(t.id.clone()), move |h, c| {
                        review::reply(h, c, n, &thread, &reply)
                            .map(|_| t!("Replied on #{}", n))
                            .map_err(|e| e.to_string())
                    });
                }
                if ui.button(t!("Cancel")).clicked() {
                    st.replies.remove(&t.id);
                }
            });
        }
    };
    let _ = open;
    crate::theme::card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let Some(path) = &t.path else {
            body(ui, st);
            return;
        };
        let place = match t.line {
            Some(l) => format!("{path}:{l}"),
            None => path.clone(),
        };
        let mut title = icons::text(icons::FILE_CODE, &place);
        if t.outdated {
            title = format!("{title}  ·  {}", t!("outdated"));
        }
        if t.resolved == Some(true) {
            title = format!("{title}  ·  {}", t!("resolved"));
        }
        egui::CollapsingHeader::new(title)
            .id_salt(("pr-thread", &t.id))
            .default_open(t.resolved != Some(true) && !t.outdated)
            .show(ui, |ui| body(ui, st));
    });
    ui.add_space(4.0);
}

fn review_box(
    ui: &mut egui::Ui,
    st: &mut PrDetailState,
    hosted: &HostedRepo,
    caps: Capabilities,
    detail: &PullDetail,
) {
    let ctx = ui.ctx().clone();
    crate::theme::card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(theme_strong(t!("Finish your review")));
        if !st.drafts.is_empty() {
            ui.weak(t!("Comments on lines sent with the review:"));
            let mut remove = None;
            for (i, d) in st.drafts.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui
                        .small_button(icons::X)
                        .on_hover_text(t!("Remove"))
                        .clicked()
                    {
                        remove = Some(i);
                    }
                    let first = d.body.lines().next().unwrap_or_default();
                    ui.label(format!("{}:{}  {first}", d.path, d.line));
                });
            }
            if let Some(i) = remove {
                st.drafts.remove(i);
            }
        }
        ui.add(
            egui::TextEdit::multiline(&mut st.review_body)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text(t!("Review summary (optional)")),
        );
        let body = st.review_body.trim().to_owned();
        let has_content = !body.is_empty() || !st.drafts.is_empty();
        let mut send = None;
        ui.horizontal(|ui| {
            if caps.comment
                && ui
                    .add_enabled(
                        !st.busy() && has_content,
                        egui::Button::new(icons::text(icons::CHAT_TEXT, t!("Comment"))),
                    )
                    .on_hover_text(t!("Send the comments without a verdict"))
                    .clicked()
            {
                send = Some(ReviewEvent::Comment);
            }
            if caps.approve
                && ui
                    .add_enabled(
                        !st.busy(),
                        egui::Button::new(icons::tinted(
                            icons::CHECK_CIRCLE,
                            crate::util::added_color(ui),
                            t!("Approve"),
                        )),
                    )
                    .clicked()
            {
                send = Some(ReviewEvent::Approve);
            }
            if caps.request_changes
                && ui
                    .add_enabled(
                        !st.busy() && has_content,
                        egui::Button::new(icons::tinted(
                            icons::X_CIRCLE,
                            crate::util::removed_color(ui),
                            t!("Request changes"),
                        )),
                    )
                    .on_disabled_hover_text(t!("Say what to change in the summary or on lines"))
                    .clicked()
            {
                send = Some(ReviewEvent::RequestChanges);
            }
        });
        if let Some(event) = send {
            let (detail, drafts) = (detail.clone(), st.drafts.clone());
            act(&ctx, st, hosted, Act::Review, move |h, c| {
                review::submit_review(h, c, &detail, event, &body, &drafts)
                    .map(|_| match event {
                        ReviewEvent::Approve => t!("Approved #{}", detail.number),
                        ReviewEvent::RequestChanges => {
                            t!("Requested changes on #{}", detail.number)
                        }
                        ReviewEvent::Comment => t!("Review sent on #{}", detail.number),
                    })
                    .map_err(|e| e.to_string())
            });
        }
    });
}

fn files_tab(
    ui: &mut egui::Ui,
    st: &mut PrDetailState,
    hosted: &HostedRepo,
    caps: Capabilities,
    cmds: &mut Commands,
) {
    let ctx = ui.ctx().clone();
    if let Some(e) = st.files_error.clone() {
        ui.colored_label(ui.visuals().error_fg_color, format!("⚠ {e}"));
        if ui.button(t!("Try again")).clicked() {
            load_files(&ctx, st, hosted);
        }
        return;
    }
    let Some(files) = st.files.as_ref() else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak(t!("Loading the changed files…"));
        });
        return;
    };
    if files.is_empty() {
        ui.weak(t!("No changed files."));
        return;
    }
    let threads = st.threads.clone().unwrap_or_default();
    let mut select = None;
    egui::Panel::left("pr-files")
        .resizable(true)
        .default_size(280.0)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("pr-files-list")
                .auto_shrink(false)
                .show(ui, |ui| {
                    for (i, (f, _)) in files.iter().enumerate() {
                        let notes = threads
                            .iter()
                            .filter(|t| t.path.as_deref() == Some(f.path.as_str()))
                            .count()
                            + st.drafts.iter().filter(|d| d.path == f.path).count();
                        let name = f.path.rsplit('/').next().unwrap_or(&f.path);
                        let mut text = format!("{}  {name}", f.kind.letter());
                        if notes > 0 {
                            text.push_str(&format!("  {} {notes}", icons::CHAT_TEXT));
                        }
                        let resp = ui
                            .selectable_label(st.selected_file == i, text)
                            .on_hover_text(format!(
                                "{}\n+{} −{}",
                                f.path, f.additions, f.deletions
                            ));
                        if resp.clicked() {
                            select = Some(i);
                        }
                    }
                });
        });
    if let Some(i) = select {
        st.selected_file = i;
        st.draft_edit = None;
    }
    let Some((file, diff)) = st
        .files
        .as_ref()
        .and_then(|f| f.get(st.selected_file))
        .cloned()
    else {
        return;
    };
    let open = st
        .detail
        .as_ref()
        .is_some_and(|d| d.state == RequestState::Open);

    // Threads on this file, and the comment being written.
    let here: Vec<&Thread> = threads
        .iter()
        .filter(|t| t.path.as_deref() == Some(file.path.as_str()))
        .collect();
    if !here.is_empty() {
        egui::CollapsingHeader::new(t!("{} conversations on this file", here.len()))
            .id_salt(("pr-file-threads", &file.path))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("pr-file-threads-scroll")
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for t in &here {
                            thread_card(ui, st, hosted, caps, t, open, cmds);
                        }
                    });
            });
    }
    if let Some(d) = &mut st.draft_edit {
        crate::theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let side = if d.old_side { t!("old") } else { t!("new") };
            ui.label(t!("Comment on {} line {} ({})", d.path, d.line, side));
            ui.add(
                egui::TextEdit::multiline(&mut d.body)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text(t!("Write a comment (Markdown)")),
            );
        });
        let ready = !d.body.trim().is_empty();
        let mut done = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(ready, crate::theme::primary(t!("Add to review")))
                .clicked()
            {
                done = Some(true);
            }
            if ui.add(crate::theme::secondary(t!("Cancel"))).clicked() {
                done = Some(false);
            }
        });
        match done {
            Some(true) => {
                if let Some(mut d) = st.draft_edit.take() {
                    d.body = d.body.trim().to_owned();
                    st.drafts.push(d);
                }
            }
            Some(false) => st.draft_edit = None,
            None => {}
        }
    }

    let id = format!("pr-diff-{}", st.number());
    if caps.inline && open {
        let mut marks: Vec<(bool, u32)> = here
            .iter()
            .filter_map(|t| Some((t.old_side, t.line?)))
            .collect();
        marks.extend(
            st.drafts
                .iter()
                .filter(|d| d.path == file.path)
                .map(|d| (d.old_side, d.line)),
        );
        diff_view::offer_comment(&ctx, &id, marks);
    }
    if file.patch.trim().is_empty() && diff.hunks.is_empty() {
        ui.weak(t!(
            "No diff to show (binary or too large). Open it in the browser."
        ));
        return;
    }
    let action = diff_view::show(ui, &id, &diff, DiffMode::ReadOnly, false, None);
    if let Some(DiffAction::Comment { line, old_side }) = action {
        st.draft_edit = Some(DraftComment {
            path: file.path.clone(),
            line,
            old_side,
            body: String::new(),
        });
    }
}

fn checks_tab(
    ui: &mut egui::Ui,
    st: &mut PrDetailState,
    hosted: &HostedRepo,
    caps: Capabilities,
    cmds: &mut Commands,
) {
    let ctx = ui.ctx().clone();
    let checks = st.checks.clone();
    ui.horizontal(|ui| {
        if let Some(list) = &checks {
            match review::summarize(list) {
                Some(state) => {
                    icon_label(ui, state);
                    ui.label(format!("{}: {}", state_name(state), counts(list)));
                }
                None => {
                    ui.weak(t!("No checks reported for the latest commit."));
                }
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(
                    st.checks_loading.is_none(),
                    egui::Button::new(t!("⟳ Refresh")),
                )
                .clicked()
            {
                load_checks(&ctx, st, hosted);
            }
            let failed_runs = checks.as_ref().is_some_and(|l| {
                l.iter()
                    .any(|c| c.state == CheckState::Failure && c.run.is_some())
            });
            if caps.rerun
                && failed_runs
                && ui
                    .add_enabled(
                        !st.busy(),
                        egui::Button::new(icons::text(
                            icons::ARROWS_CLOCKWISE,
                            t!("Re-run failed"),
                        )),
                    )
                    .clicked()
                && let Some(list) = checks.clone()
            {
                act(&ctx, st, hosted, Act::Rerun, move |h, c| {
                    review::rerun_failed(h, c, &list)
                        .map(|n| t!("Restarted {} failed runs", n))
                        .map_err(|e| e.to_string())
                });
            }
            if st.checks_loading.is_some() {
                ui.spinner();
            }
        });
    });
    ui.separator();
    if let Some(e) = &st.checks_error {
        ui.colored_label(ui.visuals().error_fg_color, format!("⚠ {e}"));
    }
    let Some(mut list) = checks else {
        ui.spinner();
        return;
    };
    // Failures first, then what runs, then the rest.
    list.sort_by(|a, b| b.state.cmp(&a.state).then_with(|| a.name.cmp(&b.name)));
    let now = now_secs();
    egui::ScrollArea::vertical()
        .id_salt("pr-checks")
        .auto_shrink(false)
        .show(ui, |ui| {
            egui::Grid::new("pr-checks-grid")
                .num_columns(4)
                .spacing([12.0, 6.0])
                .striped(true)
                .show(ui, |ui| {
                    for c in &list {
                        icon_label(ui, c.state).on_hover_text(state_name(c.state));
                        ui.label(RichText::new(&c.name).strong());
                        ui.horizontal(|ui| {
                            if !c.description.is_empty() {
                                ui.weak(&c.description);
                            }
                            if let Some(d) = duration(c, now) {
                                ui.weak(format!("· {d}"));
                            }
                        });
                        if c.url.is_empty() {
                            ui.label("");
                        } else if ui
                            .link(icons::text(icons::ARROW_SQUARE_OUT, t!("Details")))
                            .on_hover_text(&c.url)
                            .clicked()
                        {
                            cmds.push(Command::OpenUrl(c.url.clone()));
                        }
                        ui.end_row();
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(state: CheckState, started: &str, done: &str) -> Check {
        Check {
            name: "ci".into(),
            state,
            description: String::new(),
            url: String::new(),
            started_at: started.into(),
            completed_at: done.into(),
            run: None,
        }
    }

    #[test]
    fn durations_and_counts() {
        let c = check(
            CheckState::Success,
            "2026-01-01T10:00:00Z",
            "2026-01-01T10:02:05Z",
        );
        assert_eq!(duration(&c, 0).as_deref(), Some("2m 5s"));
        let running = check(CheckState::Pending, "2026-01-01T10:00:00Z", "");
        let now = parse_timestamp("2026-01-01T11:30:00Z").unwrap();
        assert_eq!(duration(&running, now).as_deref(), Some("1h 30m"));
        assert_eq!(duration(&check(CheckState::Skipped, "", ""), now), None);
        let list = [
            check(CheckState::Success, "", ""),
            check(CheckState::Failure, "", ""),
            check(CheckState::Success, "", ""),
        ];
        assert_eq!(counts(&list), "1 failed, 2 passed");
    }
}
