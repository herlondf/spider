//! What the views ask the app to do. Views push commands; the app runs them
//! after drawing, which keeps borrowing simple.

use std::path::PathBuf;

use spider_core::cli::Git;
use spider_core::forge::{self, HostedRepo, NewPullRequest};
use spider_core::ops::{self, MergeMode, PatchTarget, PullMode, PushOptions, ResetMode, Side};
use spider_core::rebase::Step;
use spider_core::sync;
use spider_core::{FileChange, Identity, Oid, RepoState, StashInfo};

use crate::jobs::{JobOutput, JobResult, Refresh};
use crate::tab::View;
use crate::ui::dialogs::Dialog;
use crate::util::state_name;

pub enum Command {
    /// Run a git operation on the active repository.
    Run(Op),
    Undo,
    Refresh,
    OpenRepo(PathBuf),
    /// Open a repository (submodule, worktree) in a tab right after the active one.
    OpenBeside(PathBuf),
    /// Ask for a folder and open it.
    OpenRepoDialog,
    CloseTab(usize),
    SelectTab(usize),
    Dialog(Dialog),
    SetView(View),
    /// Select a commit in the history (switching to the history view).
    SelectCommit(Oid),
    /// Show a commit that is not in the history list (e.g. a stash).
    ShowCommit(Oid),
    /// Open the file history / blame view for a path.
    FileHistory(String),
    Blame(String),
    /// Open the file timeline (the file at each of its commits).
    FileTimeline(String),
    /// Open the conflict resolver for a path.
    ResolveConflict(String),
    /// Start planning an interactive rebase of the commits after `base` (`None` = root).
    PlanRebase(Option<Oid>),
    LoadPullRequests,
    CreatePullRequest(NewPullRequest),
    VerifyAccount {
        kind: spider_core::forge::ForgeKind,
        host: String,
        token: spider_core::forge::Credentials,
    },
    Clone {
        url: String,
        parent: PathBuf,
        name: String,
    },
    Init(PathBuf),
    Error(String),
    Copy(String),
    OpenUrl(String),
    ShowSettings,
    /// The first-run setup assistant (Help > Setup wizard…), at a step.
    SetupWizard(usize),
    ShowPalette,
    /// Open or close the Activity window.
    ShowActivity,
    /// Stop the running operation (of the active tab, or the app-wide one).
    CancelJob,
    FocusSearch,
    /// Open something in another program (editor, terminal, diff tool...).
    External(crate::external::Launch),
    /// Write `user.name` / `user.email` to the global git config.
    SetGlobalIdentity(spider_core::config::GlobalIdentity),
    /// Change history options or graph filters (see `ui::history_options`).
    History(crate::ui::history_options::HistoryFn),
    /// Change remembered fetch/pull/push options (see `sync.rs`).
    Sync(crate::sync::SyncFn),
    /// Tabs, workspaces, the Repository Manager (see `repos.rs`).
    Repos(crate::repos::RepoCmd),
    /// Development aid from `SPIDER_START` (see `startup_commands` in app.rs).
    DevStep(DevStep),
    /// A custom command picked in a menu or the palette (see `custom_commands.rs`).
    Custom(crate::custom_commands::Invocation),
    /// Hosted services: reviews, notifications, SSH hosts (see `hosted.rs`).
    Hosted(crate::hosted::HostedCmd),
    /// Timeline, secrets warning and learning mode (see `safety.rs`).
    Safety(crate::safety::SafetyCmd),
    /// Explain, split into commits, AI settings (see `ai.rs`).
    Ai(crate::ai::AiCmd),
    /// The AI assistant panel (see `assistant.rs`).
    Assistant(crate::assistant::AssistantCmd),
    /// The built-in terminal of the active tab (see `terminal`).
    Terminal(crate::terminal::TerminalCmd),
    /// Google sign-in and settings sync (see `cloud.rs`).
    Cloud(crate::cloud::CloudCmd),
}

pub enum DevStep {
    Search(String),
    Select(spider_core::DiffSource, String),
    Diff(String),
    Theme(crate::settings::ThemeChoice),
    Density(crate::theme::Density),
    /// Open the command palette with a query.
    Palette(String),
    /// Open Settings at a section, e.g. "appearance".
    SettingsSection(String),
    /// `sidebar:open:KEY`, `sidebar:pin:REF`, `sidebar:filter:TEXT`, `sidebar:focus`.
    Sidebar(String),
    /// A `local:` step for the local changes view.
    Changes(String),
    /// Open a menu of the main menu bar (`menu:N`).
    Menu(usize),
    /// `toast:success|info|error`: a sample toast (see `toasts::dev_step`).
    Toast(String),
    /// `update:appimage|windows|mac|script|flatpak`: the update window.
    Update(String),
}

/// Collects commands while the UI is drawn.
#[derive(Default)]
pub struct Commands(Vec<Command>);

impl Commands {
    pub fn push(&mut self, c: Command) {
        self.0.push(c);
    }

    pub fn run(&mut self, op: Op) {
        self.0.push(Command::Run(op));
    }

    pub fn take(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.0)
    }
}

/// A git operation. Runs on a background thread with only the repository path.
#[derive(Debug, Clone)]
pub enum Op {
    Stage(Vec<String>),
    StageAll,
    Unstage(Vec<String>),
    UnstageAll,
    Discard(Vec<FileChange>),
    ApplyPatch {
        patch: String,
        target: PatchTarget,
        reverse: bool,
        label: &'static str,
    },
    Commit {
        message: String,
        amend: bool,
        signoff: bool,
        /// Skip the pre-commit and commit-msg hooks.
        no_verify: bool,
        /// Receives the output of hooks while the commit runs.
        log: crate::ui::commit_box::HookLog,
    },
    /// Stop tracking files, keeping them on disk.
    Untrack(Vec<String>),
    /// Unstage files in the amend view (back to the parent of HEAD).
    UnstageAmend(Vec<String>),
    /// Replace a file with its content at a revision.
    ResetFileTo {
        path: String,
        rev: String,
    },
    Fetch {
        remote: Option<String>,
    },
    Pull(PullMode),
    Push(PushOptions),
    FetchWith(spider_core::sync::FetchOptions),
    PullWith(spider_core::sync::PullOptions),
    /// Branches (possibly renamed) and tags to one remote.
    PushRefs(spider_core::sync::PushRequest),
    /// Fast-forward (branch, target) pairs without checking them out.
    FastForward(Vec<(String, String)>),
    EditRemote {
        old: String,
        new: String,
        url: String,
    },
    /// `git ls-remote` a remote name or URL, with a timeout.
    TestRemote(String),
    PushTag {
        remote: String,
        tag: String,
    },
    DeleteRemoteRef {
        remote: String,
        name: String,
    },
    Checkout(String),
    CheckoutRemote {
        remote_branch: String,
        local: String,
    },
    CheckoutDetached(String),
    CreateBranch {
        name: String,
        start: String,
        checkout: bool,
    },
    RenameBranch {
        old: String,
        new: String,
    },
    DeleteBranch {
        name: String,
        force: bool,
    },
    MoveBranch {
        name: String,
        target: String,
    },
    SetUpstream {
        branch: String,
        upstream: String,
    },
    UnsetUpstream(String),
    Merge {
        rev: String,
        mode: MergeMode,
    },
    Rebase {
        onto: String,
    },
    InteractiveRebase {
        base: Option<Oid>,
        steps: Vec<Step>,
    },
    Reset {
        rev: String,
        mode: ResetMode,
    },
    CreateTag {
        name: String,
        rev: String,
        message: Option<String>,
    },
    DeleteTag(String),
    StashPush {
        message: String,
        untracked: bool,
        staged_only: bool,
    },
    StashApply {
        stash: StashInfo,
        pop: bool,
    },
    StashDrop(StashInfo),
    Continue(RepoState),
    Abort(RepoState),
    Skip(RepoState),
    ResolveWith {
        path: String,
        side: Side,
    },
    SaveResolution {
        path: String,
        content: String,
    },
    AddRemote {
        name: String,
        url: String,
    },
    RemoveRemote(String),
    Lfs(&'static str),
    SubmoduleUpdate,
    WorktreeAdd {
        path: String,
        rev: String,
        new_branch: Option<String>,
    },
    WorktreeRemove {
        path: String,
        force: bool,
    },
    SetIdentity(Identity),
    /// Git LFS and submodule operations (see `repo_parts.rs`).
    Part(crate::repo_parts::PartOp),
    /// Opens a pull/merge request. An `Op` (not a plain job) so it can be
    /// queued behind the `Push` of its branch.
    CreatePullRequest {
        hosted: HostedRepo,
        token: spider_core::forge::Credentials,
        pr: NewPullRequest,
    },
    /// Branch, tag and stash operations of `ui::ref_dialogs`.
    Refs(crate::ref_ops::RefOp),
    /// Merge, rebase, cherry-pick and conflict operations with options (see `flow.rs`).
    Flow(crate::flow::FlowOp),
    /// Git-flow init, start and finish (see `ui::gitflow`).
    GitFlow(crate::ui::gitflow::GitFlowOp),
    /// Bisect start, marks and reset (see `ui::bisect`).
    Bisect(crate::ui::bisect::BisectOp),
    /// Creating and applying patches (see `ui::patches`).
    Patch(crate::ui::patches::PatchOp),
    /// Repository settings and fixes (see `repos.rs`).
    Repo(crate::repos::RepoOp),
    /// Several operations in a row (used by undo).
    Sequence(String, Vec<Op>),
    /// A custom command's script or program (see `custom_commands.rs`).
    Custom(crate::custom_commands::Run),
    /// Restore, delete and prune restore points (see `timeline.rs`).
    Timeline(crate::timeline::TimelineOp),
    /// A commit or push run only if no secret is found (see `safety.rs`).
    SecretCheck(crate::safety::SecretCheck),
    /// Stacked branches, absorb and moving hunks (see `stack_ops.rs`).
    Stack(crate::stack_ops::StackOp),
    /// Split into commits (see `ai.rs`).
    Ai(crate::ai::AiOp),
    /// Cleanup assistant and sparse checkout (see `cleanup_ops.rs`).
    Cleanup(crate::cleanup_ops::CleanupOp),
    /// Running a hook by hand (see `ui::hooks`).
    Hook(crate::ui::hooks::HookOp),
    /// Pushing and fetching branch intents (see `ui::intent`).
    Intent(crate::ui::intent::IntentOp),
}

impl Op {
    pub fn label(&self) -> String {
        match self {
            Op::Stage(p) => t!("Stage {}", files(p.len())),
            Op::StageAll => t!("Stage all changes"),
            Op::Unstage(p) => t!("Unstage {}", files(p.len())),
            Op::UnstageAll => t!("Unstage all changes"),
            Op::Discard(f) => t!("Discard changes in {}", files(f.len())),
            // Labels come from the views; translated here if the table has them.
            Op::ApplyPatch { label, .. } => match *label {
                "Stage selection" => t!("Stage selection"),
                "Unstage selection" => t!("Unstage selection"),
                "Discard selection" => t!("Discard selection"),
                other => other.to_owned(),
            },
            Op::Commit { amend: true, .. } => t!("Amend commit"),
            Op::Commit { .. } => t!("Commit"),
            Op::Untrack(p) => t!("Stop tracking {}", files(p.len())),
            Op::UnstageAmend(p) => t!("Unstage {}", files(p.len())),
            Op::ResetFileTo { path, rev } => t!("Reset {} to {}", path, short(rev)),
            Op::Fetch { remote: Some(r) } => t!("Fetch {}", r),
            Op::Fetch { remote: None } => t!("Fetch all remotes"),
            Op::Pull(_) => t!("Pull"),
            Op::FetchWith(o) => match o.remotes.as_slice() {
                [] => t!("Fetch all remotes"),
                [r] => t!("Fetch {}", r),
                list => t!("Fetch {}", list.join(", ")),
            },
            Op::PullWith(o) => match (&o.remote, &o.branch) {
                (Some(r), Some(b)) => t!("Pull {}/{}", r, b),
                _ => t!("Pull"),
            },
            Op::PushRefs(r) => {
                let mut what: Vec<String> = r.branches.iter().map(|b| b.0.clone()).collect();
                what.extend(r.tags.iter().cloned());
                if r.all_tags {
                    what.push(t!("all tags"));
                }
                t!("Push {} to {}", what.join(", "), r.remote)
            }
            Op::FastForward(pairs) => match pairs.as_slice() {
                [(b, to)] => t!("Fast-forward {} to {}", b, short(to)),
                list => t!("Fast-forward {} branches", list.len()),
            },
            Op::EditRemote { old, .. } => t!("Edit remote {}", old),
            Op::TestRemote(r) => t!("Test connection to {}", r),
            Op::Push(o) => t!("Push {} to {}", o.branch, o.remote),
            Op::PushTag { tag, remote } => t!("Push tag {} to {}", tag, remote),
            Op::DeleteRemoteRef { remote, name } => t!("Delete {} from {}", name, remote),
            Op::Checkout(b) => t!("Check out {}", b),
            Op::CheckoutRemote { local, .. } => t!("Check out {}", local),
            Op::CheckoutDetached(r) => t!("Check out {}", short(r)),
            Op::CreateBranch { name, .. } => t!("Create branch {}", name),
            Op::RenameBranch { old, new } => t!("Rename {} to {}", old, new),
            Op::DeleteBranch { name, .. } => t!("Delete branch {}", name),
            Op::MoveBranch { name, .. } => t!("Move branch {}", name),
            Op::SetUpstream { branch, upstream } => t!("Track {} from {}", upstream, branch),
            Op::UnsetUpstream(b) => t!("Stop tracking for {}", b),
            Op::Merge { rev, .. } => t!("Merge {}", short(rev)),
            Op::Rebase { onto } => t!("Rebase onto {}", short(onto)),
            Op::InteractiveRebase { steps, .. } => {
                t!("Interactive rebase of {}", commits(steps.len()))
            }
            Op::Reset { rev, .. } => t!("Reset to {}", short(rev)),
            Op::CreateTag { name, .. } => t!("Create tag {}", name),
            Op::DeleteTag(n) => t!("Delete tag {}", n),
            Op::StashPush { .. } => t!("Stash changes"),
            Op::StashApply { stash, pop: true } => t!("Pop {}", stash.refname()),
            Op::StashApply { stash, .. } => t!("Apply {}", stash.refname()),
            Op::StashDrop(s) => t!("Drop {}", s.refname()),
            Op::Continue(s) => t!("Continue {}", state_name(*s)),
            Op::Abort(s) => t!("Abort {}", state_name(*s)),
            Op::Skip(s) => t!("Skip commit in {}", state_name(*s)),
            Op::ResolveWith { path, side } => {
                if *side == Side::Ours {
                    t!("Resolve {} with ours", path)
                } else {
                    t!("Resolve {} with theirs", path)
                }
            }
            Op::SaveResolution { path, .. } => t!("Resolve {}", path),
            Op::AddRemote { name, .. } => t!("Add remote {}", name),
            Op::RemoveRemote(n) => t!("Remove remote {}", n),
            Op::Lfs(a) => format!("Git LFS {a}"),
            Op::SubmoduleUpdate => t!("Update submodules"),
            Op::WorktreeAdd { path, .. } => t!("Add worktree {}", path),
            Op::WorktreeRemove { path, .. } => t!("Remove worktree {}", path),
            Op::SetIdentity(_) => t!("Set repository identity"),
            Op::Part(p) => p.label(),
            Op::CreatePullRequest { hosted, .. } => {
                t!("Create {}", hosted.kind.request_name())
            }
            Op::Refs(r) => r.label(),
            Op::Flow(f) => f.label(),
            Op::GitFlow(f) => f.label(),
            Op::Bisect(b) => b.label(),
            Op::Patch(p) => p.label(),
            Op::Repo(r) => r.label(),
            Op::Sequence(label, _) => label.clone(),
            Op::Custom(r) => r.label.clone(),
            Op::Timeline(t) => t.label(),
            Op::SecretCheck(c) => c.op.label(),
            Op::Stack(s) => s.label(),
            Op::Ai(a) => a.label(),
            Op::Cleanup(c) => c.label(),
            Op::Hook(h) => h.label(),
            Op::Intent(i) => i.label(),
        }
    }

    pub fn refresh(&self) -> Refresh {
        match self {
            Op::Stage(_)
            | Op::StageAll
            | Op::Unstage(_)
            | Op::UnstageAll
            | Op::Discard(_)
            | Op::Untrack(_)
            | Op::UnstageAmend(_)
            | Op::ResetFileTo { .. }
            | Op::ApplyPatch { .. }
            | Op::ResolveWith { .. }
            | Op::SaveResolution { .. } => Refresh::Status,
            Op::SetIdentity(_) => Refresh::Status,
            // Status, so "done" is reported.
            Op::TestRemote(_) => Refresh::Status,
            Op::Flow(f) if f.status_only() => Refresh::Status,
            Op::CreatePullRequest { .. } => Refresh::None,
            Op::Part(p) => p.refresh(),
            Op::Patch(p) => p.refresh(),
            Op::Repo(_) => Refresh::Status,
            Op::Custom(r) => r.refresh(),
            Op::SecretCheck(c) => c.op.refresh(),
            Op::Stack(s) => s.refresh(),
            Op::Ai(a) => a.refresh(),
            Op::Cleanup(c) => c.refresh(),
            // A hook may change files.
            Op::Hook(_) => Refresh::Status,
            _ => Refresh::All,
        }
    }

    /// Runs the operation as a job, passing back results the app uses.
    pub fn execute(&self, git: &Git, progress: &dyn Fn(&str)) -> JobResult {
        match self {
            Op::CreatePullRequest { hosted, token, pr } => {
                forge::create_pull_request(hosted, token, pr).map(JobOutput::PullRequestCreated)
            }
            Op::Part(p) => return p.execute(git, progress),
            Op::Patch(p) => return p.execute(git),
            Op::SecretCheck(c) => return c.execute(git, progress),
            Op::Stack(s) => return s.execute(git, progress),
            Op::Ai(a) => return a.execute(git, progress),
            Op::Cleanup(c) => return c.execute(git, progress),
            _ => self.run(git, progress).map(|()| JobOutput::Done),
        }
        .map_err(|e| e.to_string())
    }

    pub fn run(&self, git: &Git, progress: &dyn Fn(&str)) -> spider_core::Result<()> {
        let p = |l: &str| progress(l);
        match self {
            Op::Stage(paths) => ops::stage(git, paths),
            Op::StageAll => ops::stage_all(git),
            Op::Unstage(paths) => ops::unstage(git, paths),
            Op::UnstageAll => ops::unstage_all(git),
            Op::Discard(files) => ops::discard(git, files),
            Op::ApplyPatch {
                patch,
                target,
                reverse,
                ..
            } => ops::apply_patch(git, patch, *target, *reverse),
            Op::Commit {
                message,
                amend,
                signoff,
                no_verify,
                log,
            } => {
                let opts = spider_core::local::CommitOptions {
                    amend: *amend,
                    signoff: *signoff,
                    no_verify: *no_verify,
                };
                spider_core::local::commit(git, message, opts, |line| {
                    if let Ok(mut l) = log.lock() {
                        l.push(line.to_owned());
                    }
                    p(line);
                })
            }
            Op::Untrack(paths) => spider_core::local::untrack(git, paths),
            Op::UnstageAmend(paths) => spider_core::local::unstage_from_amend(git, paths),
            Op::ResetFileTo { path, rev } => spider_core::local::reset_file_to(git, rev, path),
            Op::Fetch { remote } => ops::fetch(git, remote.as_deref(), p),
            Op::Pull(mode) => ops::pull(git, *mode, p),
            Op::Push(opts) => ops::push(git, opts, p),
            Op::FetchWith(o) => sync::fetch(git, o, p),
            Op::PullWith(o) => sync::pull(git, o, p),
            Op::PushRefs(r) => sync::push(git, r, p),
            Op::FastForward(pairs) => sync::fast_forward_many(git, pairs),
            Op::EditRemote { old, new, url } => sync::edit_remote(git, old, new, url),
            Op::TestRemote(r) => {
                sync::test_connection(git, r, std::time::Duration::from_secs(30)).map(drop)
            }
            Op::PushTag { remote, tag } => ops::push_tag(git, remote, tag, p),
            Op::DeleteRemoteRef { remote, name } => ops::delete_remote_ref(git, remote, name, p),
            Op::Checkout(b) => ops::checkout(git, b),
            Op::CheckoutRemote {
                remote_branch,
                local,
            } => ops::checkout_remote(git, remote_branch, local),
            Op::CheckoutDetached(r) => ops::checkout_detached(git, r),
            Op::CreateBranch {
                name,
                start,
                checkout,
            } => ops::create_branch(git, name, start, *checkout),
            Op::RenameBranch { old, new } => ops::rename_branch(git, old, new),
            Op::DeleteBranch { name, force } => ops::delete_branch(git, name, *force),
            Op::MoveBranch { name, target } => ops::move_branch(git, name, target),
            Op::SetUpstream { branch, upstream } => ops::set_upstream(git, branch, upstream),
            Op::UnsetUpstream(b) => ops::unset_upstream(git, b),
            Op::Merge { rev, mode } => ops::merge(git, rev, *mode),
            Op::Rebase { onto } => ops::rebase(git, onto),
            Op::InteractiveRebase { base, steps } => spider_core::rebase::run(git, *base, steps),
            Op::Reset { rev, mode } => ops::reset(git, rev, *mode),
            Op::CreateTag { name, rev, message } => {
                ops::create_tag(git, name, rev, message.as_deref())
            }
            Op::DeleteTag(n) => ops::delete_tag(git, n),
            Op::StashPush {
                message,
                untracked,
                staged_only,
            } => ops::stash_push(git, message, *untracked, *staged_only),
            Op::StashApply { stash, pop } => ops::stash_apply(git, stash, *pop),
            Op::StashDrop(s) => ops::stash_drop(git, s),
            Op::Continue(s) => ops::continue_operation(git, *s),
            Op::Abort(s) => ops::abort_operation(git, *s),
            Op::Skip(s) => ops::skip_operation(git, *s),
            Op::ResolveWith { path, side } => ops::resolve_with(git, path, *side),
            Op::SaveResolution { path, content } => ops::save_resolution(git, path, content),
            Op::AddRemote { name, url } => ops::add_remote(git, name, url),
            Op::RemoveRemote(n) => ops::remove_remote(git, n),
            Op::Lfs(action) => ops::lfs(git, action, p),
            Op::SubmoduleUpdate => ops::submodule_update(git, p),
            Op::WorktreeAdd {
                path,
                rev,
                new_branch,
            } => ops::worktree_add(git, path, rev, new_branch.as_deref()),
            Op::WorktreeRemove { path, force } => ops::worktree_remove(git, path, *force),
            Op::SetIdentity(id) => ops::set_identity(git, id),
            Op::Part(p) => p.run(git, progress),
            Op::CreatePullRequest { hosted, token, pr } => {
                forge::create_pull_request(hosted, token, pr).map(|_| ())
            }
            Op::Refs(r) => r.run(git, progress),
            Op::Flow(f) => f.run(git, progress),
            Op::GitFlow(f) => f.run(git),
            Op::Bisect(b) => b.run(git),
            Op::Patch(p) => p.run(git),
            Op::Repo(r) => r.run(git),
            Op::Sequence(_, list) => list.iter().try_for_each(|op| op.run(git, progress)),
            Op::Custom(r) => r.run(git, progress),
            Op::Timeline(t) => t.run(git),
            Op::SecretCheck(c) => c.op.run(git, progress),
            Op::Stack(s) => s.run(git, progress),
            Op::Ai(a) => a.run(git, progress),
            Op::Cleanup(c) => c.run(git, progress),
            Op::Hook(h) => h.run(git, progress),
            Op::Intent(i) => i.run(git, progress),
        }
    }
}

fn files(n: usize) -> String {
    if n == 1 {
        t!("1 file")
    } else {
        t!("{} files", n)
    }
}

fn commits(n: usize) -> String {
    if n == 1 {
        t!("1 commit")
    } else {
        t!("{} commits", n)
    }
}

/// Shortens full hashes; leaves branch names alone.
fn short(rev: &str) -> &str {
    if rev.len() == 40 && rev.chars().all(|c| c.is_ascii_hexdigit()) {
        &rev[..7]
    } else {
        rev
    }
}
