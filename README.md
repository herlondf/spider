# Spider

A fast, cross-platform Git client written in Rust, inspired by Fork and GitKraken.

![icon](packaging/linux/spider.png)

## Features

- **Setup assistant** on the first run (and in Help > Setup wizard… or the
  palette): language, theme and density applied as you pick them, Google sign-in
  to bring synced settings, git name and email, SSH keys, hosted accounts (the
  GitHub CLI login is detected), AI provider and the folder with your projects,
  then a summary with the main shortcuts. Every step can be skipped; "Finish
  later" opens it again at the same step on the next start. Settings that
  existed before (also those carried over from Ferrum) do not open it, a toast
  says where it is.
- **Look**: Spider's own dark, light and high-contrast themes (or follow the
  system), with a magenta accent (or the system accent color), rounded
  corners, accent-colored main buttons in dialogs, and Compact / Comfortable
  density (Settings > Appearance). Inter for the interface, JetBrains Mono for
  code and Phosphor icons, all embedded (see `crates/spider-app/assets/fonts`).
- **Account & Sync** (Settings > Account & Sync, File > Account & Sync…):
  sign in with Google and the same preferences, shortcuts, custom commands, AI
  settings, profiles, hosted accounts and repository list (names, colors,
  groups, issue links, workspaces) follow you to every computer. They live in
  a hidden folder of your own Google Drive (no Spider server); tokens and API
  keys are encrypted with a sync password only you know (Argon2id +
  XChaCha20-Poly1305), or not synced at all. Repositories from other computers
  that are not cloned here are listed in the Repository Manager with a Clone
  button. Self-built copies need a Google OAuth client: see
  [docs/google-sync.md](docs/google-sync.md).
- **Main menu bar**: File, Edit, View, Repository, Window and Help, with every
  item's shortcut (from Settings > Shortcuts). F10 opens the first menu,
  Alt + the underlined letter opens a menu, Left / Right switch menus. It can be
  hidden in Settings > Appearance > Window.
- **Repository Manager** (start screen, and Ctrl+T in a new tab): large Open /
  Clone / New actions, a search field with the focus (arrows and Enter open the
  match), repository cards (color, name, a dot for uncommitted changes, current
  branch, last commit time; recently opened first), a friendly empty state and
  a "drop the folder" area while a folder is dragged over the window; known
  repositories in groups, rename (F2), remove from the list (Delete), open
  (Enter or double-click), Ctrl/Shift+click to select several, missing folders
  flagged with "Remove missing"; **source folders** scanned for repositories to
  a chosen depth (Rescan picks up new ones); **workspaces** (nested with `/`),
  each remembering its own tabs, switched from the manager or the command
  palette ("Workspace: …"), shown in the window title. **Open Quickly**
  (Ctrl+Shift+O) searches every known, recent and scanned repository.
- **Multi-repository dashboard** (in the Repository Manager): cards or a list
  with branch, commits ahead/behind the upstream, local changes, last fetch,
  last commit and problems (a failed fetch, a merge or rebase in progress);
  filters (changes, ahead, behind, problems) with counts; **Fetch all** and
  **Pull all (fast-forward only)** on the repositories shown, run in the
  background four at a time with progress and a result per repository
  (listed in the Activity window, cancellable); open tabs reload afterwards.
- **Toolbar** like Fork's: large buttons with the label underneath, in groups
  (Fetch / Pull / Push, Branch / Stash / Pop, Undo, Terminal / Folder), with
  the commits to pull and to push as badges on Pull and Push and a spinner on
  the button whose operation runs. When the window is too narrow the labels
  hide and only the icons stay. Buttons can be hidden in Settings.
- **Tabs**: real tabs attached to the view, showing the repository color, the
  current branch and a dot for uncommitted changes; × on hover (always on the
  active tab); the strip scrolls when there are many tabs; drag a tab to move
  it. Reopen closed tabs (Ctrl+Shift+T), middle-click to close, same-named tabs
  show the folder that tells them apart (a worktree shows "repo (worktree)"),
  and a menu with Close Others/All, Rename, Color, Open in terminal, Show in
  file manager, Open in new window, Repository settings and Move to workspace;
  optionally a vertical tab list (name and branch per row).
- **Repository overview** (sidebar > Overview): the rendered README (with its
  images read from the repository), a chart of commits per week over the last
  year, remotes and counts of commits, contributors, branches and tags, and the
  size on disk.
- **Insights** (sidebar > Insights, next to Overview): repository health for a
  period (30 days to all time) and a path: **hotspots** (files changed most
  often and recently) with a churn chart of lines added and deleted,
  **knowledge risk** (files mostly changed by one person) and the **bus
  factor**, **contributors over time** (stacked per person), **team
  activity** (a heatmap of each person's commits or changed lines per week,
  with month labels and totals per person and per week; click a cell to see
  those commits in the history), and **code owners** from CODEOWNERS (who
  owns a path). People are joined by `.mailmap`. Computed with libgit2 in the
  background; click a file for its history.
- **Cleanup assistant** (Insights > Cleanup): the **largest files in history**
  (size, versions, commits, still in HEAD or not) with advice (Git LFS, with
  the `git lfs migrate` command, or removal); **remove paths from history** with
  git filter-repo when it is installed (backup refs under
  `refs/spider/backup/filter-…`, an optional bundle of everything, a restore
  point, typed confirmation and a clear force-push warning), otherwise the
  commands to run by hand; **merged branches** (local and remote) to delete
  after a preview; `git gc` with the space it freed.
- **Sparse checkout** (Insights > Sparse checkout): pick the folders of a large
  repository in a tree (cone mode); "Check out everything" turns it off.
- **Opening**: drop a folder on the window (`git init` is offered when it is not
  a repository); `spider PATH` and `spider log -- FILE` reuse the running window;
  "Open in Desktop" links (`x-github-client://openRepo/…`,
  `sourcetree://cloneRepo/…`) open the clone dialog. A stale `index.lock` can
  be deleted from the error, and folders git does not trust can be added to
  `safe.directory`. Repository settings (pull request remote, commit template,
  issue link rules) are shared by all worktrees.
- **History** with a colored branch graph, branch/tag labels, search by
  message/author/hash, inside changes (`git log -S`) or by file path (current
  branch or all, recent searches, Enter/F3 for the next match), keyboard
  navigation, and more commits loaded as you scroll. Branch labels follow the
  theme (current branch in the accent color, local branches in their lane's
  color, remote ones outlined, tags gold); hovering a row highlights its branch
  path and shows a card with the full message, refs and changed file count;
  optional relative dates ("3 h ago", full date on hover); empty panels show
  hints and shortcuts.
- **Graph options**: collapse/expand merges (with a tooltip of what a merge
  brought in), topological order, first parent, reflog with unreachable commits
  greyed out, hide remote branches/tags/stashes, show only or hide branches,
  folders and remotes (saved per repository, shown in the status bar),
  unpushed/unpulled markers, author avatars (Gravatar/GitHub, can be turned
  off; colored initials otherwise) with `.mailmap`, author highlight, conventional commit prefixes, issue
  tracker links (regex rules and `#123`), compact labels, details beside the
  list, and Shift+wheel for wide graphs.
- **Drag commits** on the current branch to reorder or squash them.
- **Repository statistics**: commits per weekday, hour and author, and a
  treemap of changed folders.
- **Commit details** in tabs (Commit / Changes / File Tree, remembered):
  author and committer, parent links, the branches and tags that contain the
  commit, commit ids in the message with a preview on hover, copy id or info,
  open the commit on GitHub, GitLab, Bitbucket or Gitea-style hosts; changed
  files as a tree or a list; a large popup (Space in the commit list), a
  separate window per commit, and a collapsible pane (Ctrl+Alt+D).
- **File Tree** of any commit: browse the repository at that revision, view
  text (with syntax colors), images and Git LFS pointers, save a file to disk.
- **Compare**: Ctrl+click two commits, pick two branches in the sidebar, or
  compare a commit or stash with the working copy; swap the two sides.
- **Diff viewer** (a one-line toolbar of icons, every option also in its
  Options popover): unified or side by side, syntax highlighting, changed words
  highlighted, find (Ctrl+F), map of changes, next/previous change, ignore
  whitespace, word wrap, font size, whole file or N context lines, visible
  whitespace and tab width, optional `-`/`+` markers, a large window (Space),
  rename and file mode changes, scroll position kept per file.
  **Images** (PNG, JPEG, GIF, BMP, WebP, ICO, TGA, SVG, first page of PDF) side
  by side, as a swipe, onion skin or pixel difference; binary size changes; Git
  LFS pointers with a download/preview; commits between two submodule
  revisions; large untracked files load on request.
- **Local changes**: stage/unstage/discard whole files, hunks or single lines;
  flat, tree or single-list view; file status as colored badges; filter; drag
  files (also several selected ones) between lists, the target list lights up; hide
  untracked / show ignored files; `.gitignore` by file, folder, extension or
  pattern (optionally untracking) and built-in templates; large-file warning for
  files outside Git LFS; copy or save changes as a patch; reset a file to a revision.
- **Commit box**: large subject and description fields, a subject counter
  (gray up to 50, orange up to 72, red beyond), a primary button that says what
  is committed ("Commit 3 files", or "Stage and commit…" when nothing is
  staged) with the branch and author under it, more ways to commit in its
  menu, a ruler (wrap at ruler), recent messages, drafts kept per worktree,
  `commit.template`, `Co-authored-by:` completion, sign-off, amend (shows the
  last commit's changes, warns if already pushed), commit and push, live hook
  output with "commit without hooks", detached HEAD warning, and an optional
  AI-written message (see Private AI below).
- **Branches, remotes, tags, stashes, submodules and worktrees** in the sidebar,
  each with a context menu (checkout, merge, rebase, rename, delete, push, track…).
- **Sidebar**: branch folders by `/` (with counts, drag a branch onto a folder to
  move it), pinned branches and tags (also in the palette), quick filter, sorting
  (alphabetical, most recent commit, folders first; `v2` before `v10`), upstream
  icons (○ local only, ☁ published, ⚠ upstream gone), **drag a branch** (a
  sidebar row or a label in the graph) onto another branch to merge, rebase or
  cherry-pick its commits, or onto a remote to push it (a menu asks first, then
  the usual dialog confirms), double-click to check out / track / open, "Select stale
  local branches" for bulk delete, annotated tag messages in tooltips, and a "+"
  per section. Open folders and sort order are kept per worktree; pins and
  issue link rules are shared by all worktrees of a repository.
- **Branches**: quick checkout with fuzzy search (Ctrl+B); new branch with
  folder prefix completion (Tab), validation (`git check-ref-format`, already
  exists), space replacement and the last prefix remembered; rename (F2) also
  on the remote; delete several at once with their remote branches and the
  worktrees that have them checked out; copy the name from the sidebar or the
  commit menu.
- **Tags**: multiline messages, signed tags (`-s`, when a signing key is set),
  push from the create dialog, a details window (tagger, date, message,
  commit), delete locally and/or on a remote.
- **Stashes**: stash only some files, snapshots (keep the working copy),
  rename, apply with the staged state restored (`--index`), save as a patch,
  drop several; a stashes dropdown in the toolbar and quick stash
  (Ctrl/Alt+click on Stash).
- **Git LFS** (toolbar ☰ > Git LFS, when `git lfs` is installed): tracked
  patterns (track / untrack, from `.gitattributes`), status, fetch / pull / prune
  with progress, install, lock / unlock from the local changes file menu, and a
  locks dialog with a filter and multi-unlock (optionally forced). LFS content in
  diffs can be downloaded, previewed and saved.
- **Submodules**: add (URL, path, branch), remove (deinit, `git rm` and the clone
  in `.git/modules`), move, change URL (with `git submodule sync`), update the
  selected ones (init / recursive), discard their changes, open in a tab next to
  the parent; icons for a moved commit (⟳), uncommitted changes (📝) and
  untracked files (+). Optional update after checkout, cherry-pick and revert
  (Settings > Git: never / ask / always).
- **Worktrees**: linked worktrees nested under the main one, "Check out as
  worktree…" for local and remote branches (with a suggested folder), a 📂 icon on
  branches checked out in another worktree; double-clicking one opens that
  worktree in a tab.
- **Fetch, pull and push** with live progress, force-with-lease and upstream setup.
  A plain click on the toolbar button runs with the remembered options;
  Alt/Ctrl+click, right-click or the ⏷ next to it opens the dialog. Ahead/behind
  counts on the Pull and Push buttons. Fetch options (prune, all tags), pull
  with stash and reapply (`--autostash`), push to a remote branch with another
  name, push several branches at once (atomic), push one, several or all tags,
  warning about submodule commits that are not pushed. Searchable branch lists.
- **Automatic background fetch** of open repositories every 10 minutes (with
  `--prune`, never on top of a running operation; interval in Settings > General,
  0 turns it off), can be turned off per remote from its sidebar menu.
- **Fast-forward branches without checking them out** (branch menu, or several
  at once from the sidebar selection), check out a remote branch whose local
  branch is behind or has diverged (fast-forward, merge, rebase or reset),
  change the tracking branch (and pull, with stash and reapply), edit and rename
  remotes, copy their URL and test the connection.
- **Merge, rebase, cherry-pick and revert dialogs** that check for conflicts
  before running ("Will conflict in: …", via `git merge-tree`, git 2.38+), with
  `--no-commit`, `--allow-unrelated-histories`, `--autostash`, `--update-refs`,
  rebase onto any branch, remote branch or tag, cherry-pick `-x`, and the parent
  of a merge commit. Cherry-pick, squash or drop several commits selected with
  Ctrl/Shift+click in the history.
- **Interactive rebase** planner: reorder by drag and drop or Alt+Up/Down,
  reword, squash, fixup, edit, drop (keys P R E S F D on the selected rows),
  avatars, an optional backup branch and moving dependent branches along; asks
  before throwing away a changed plan. Quick actions in the commit menu (reword,
  edit, squash or fixup into parent, drop) run without the planner.
- **Three-way conflict resolver** with per-conflict choices and an editable
  result, sides named after the branches, markers next to the scroll bar,
  resolving several files with one side, images, LFS files and submodules (pick
  a side), and a diff of files resolved by hand or in a merge tool. A banner
  shows what is being merged or rebased (with links to the commits and rebase
  progress), Continue / Skip / Abort, and undoes a resolution. Progress, next /
  previous unresolved conflict (Ctrl+Up / Ctrl+Down), an optional base column
  (diff3 markers) and "all ours / all theirs" for the remaining conflicts.
- **Structural diff**: the Structural toggle in the diff toolbar (remembered per
  repository) compares the code as syntax trees, in the spirit of difftastic:
  indentation, line breaks and other formatting do not count, changed tokens
  are marked (comments and strings word by word) and moved code is shown in
  blue. Works in local changes, commit details, compare and file history.
  Built-in tree-sitter grammars: Rust, JavaScript, TypeScript/TSX, Python, Go,
  Java, C, C++, C#, JSON, YAML, TOML, HTML, CSS and Markdown; other files and
  files over 1 MiB keep the line diff.
- **Semantic merge**: when a merge, rebase or cherry-pick stops with conflicts,
  each conflicted file is merged declaration by declaration in the background
  (functions, classes, `impl` blocks, struct fields, imports, JSON/YAML/TOML
  keys…). Files it resolves are offered as "Resolved automatically — review",
  with what it decided and a diff against each side; nothing is written or
  staged until you use the result and mark the file as resolved. Real
  conflicts get a one-line reason. If [mergiraf](https://mergiraf.org) is
  installed it is tried too (it is GPL, so Spider runs it rather than linking
  it). Both can be turned off in Settings > Tools.
- **Local changes on checkout**: when a checkout would overwrite them (or
  always, in Settings), choose to stash and reapply, discard or keep them.
- **Cherry-pick, revert, reset (soft/mixed/hard), move branch** from the commit
  menu; double-click a branch or tag label in the graph to check it out.
- **Stacked branches** (like Graphite / git-town): branches based on each other
  are detected (or recorded when created as a stack, in
  `branch.<name>.spiderParent`) and shown in the sidebar's Stacks section and as
  "stack 2/3" marks in the graph. Restack rebases the whole stack after a branch
  below moves with one `git rebase --update-refs` (git 2.38+; one branch at a
  time on older git); Push stack (force with lease); Create pull/merge requests
  for the stack, each based on the branch below and linking the others in its
  description; add a branch on top or insert one in the middle.
- **Branch intent**: a Markdown plan per branch (goal, checklist, out of
  scope), written in an editor with a live preview (branch menu > Intent,
  Repository > Branch intents, palette). It is kept in git notes
  (`refs/notes/spider-intent`), attached to an object named after the branch,
  so it follows the branch through new commits, amends and rebases; renaming
  the branch moves it and deleting the branch removes it. The current branch's
  plan shows above the history with its checklist (tick items there) and
  progress; branches with a plan get a flag in the sidebar and the plan in
  their tooltip. "Create pull request" starts the description with it and
  "Write with AI" uses it as context. Push intents to / fetch intents from a
  remote (merged with `git notes merge -s union`), optionally with every
  automatic fetch (Settings > General).
- **Absorb** (Changes view, Repository menu, palette): each hunk of the local
  changes goes as a `fixup!` commit into the commit of the branch that last
  touched its lines (split per line when a hunk replaces lines of several
  commits), then an optional autosquash rebase. A preview shows hunk → commit
  and what stays local, and why.
- **Move hunks between commits**: in the details of a commit of the current
  branch, move the selected lines (or the file) into another commit, or split
  them into a new one, from the "Move … to" menu or by dragging them onto a
  commit in the history.
- **Safe history rewriting**: restack, absorb and moves save the branches
  first under `refs/spider/backup/<op>-<unix seconds>/<branch>`, show a
  preview, stop on conflicts like any rebase (continue or abort), and their
  toast offers Undo.
- **Undo** for commits, checkouts, branch/tag changes, merges, rebases and more.
- **File history and blame** (follows renames): history of files and folders
  on any branch, compare two revisions (Ctrl+click), open them in the external
  diff tool, reset a file to a revision (with undo); blame at any revision with
  back/forward, the gutter colored by line age (with a legend), a slider of
  the file's commits, "blame before this change"
  and Go to line; the **file timeline** (Timeline, or "File timeline" in file
  menus): drag the slider (one tick per commit) to see the file as it was at
  each commit, with the lines changed since the one before highlighted (or
  only those changes); ← / → step one commit, Play walks to the newest, and
  revisions load in the background while you drag; history of a range of lines (`git log -L`) from the blame or
  any diff line's menu; a separate window per file; "File history…" in the
  command palette finds files and folders by name.
- **Hosted services**: accounts for GitHub (and Enterprise), GitLab (and
  self-hosted), Bitbucket Cloud and Server/Data Center, Azure DevOps and
  Gitea/Forgejo, several per service (uses your GitHub CLI login
  automatically). List, check out and create pull/merge requests (with the
  repository's PR templates). **Review them in Spider**: a click opens the
  request with its description, labels and reviewers; the **Conversation**
  (general comments and threads on lines, reply, resolve / unresolve);
  **Files changed** in the diff viewer, where a line's menu writes a comment
  for the review; finish the review with Comment, Approve or Request changes;
  **merge** (merge commit, squash or rebase, as the repository allows),
  close and reopen. **CI checks** (GitHub check runs and commit statuses,
  GitLab pipeline jobs, Gitea/Forgejo, Bitbucket and Azure DevOps statuses)
  with their state, duration and log link, asked again while they run;
  "Re-run failed" for GitHub Actions and GitLab pipelines; a state icon per
  request in the list and for the current branch in the status bar. GitHub
  and GitLab support everything; Gitea/Forgejo cannot reply to or resolve
  threads through its API, Azure DevOps has no files tab, and Bitbucket
  Server shows checks only. An **Issues** view with state, author,
  assignee, label and text filters, recent searches and "New issue"; GitHub
  notifications in the toolbar; "Open website" in the Repository menu; the
  remote used for pull requests and issues can be picked when a repository
  has several. The clone dialog lists the accounts' repositories (SSH or
  HTTPS URL).
- **Authentication**: HTTPS usernames/passwords and SSH passphrases asked in
  a window (Spider is git's `GIT_ASKPASS`/`SSH_ASKPASS`; answers can be
  remembered until it closes), unknown SSH hosts shown with their
  fingerprints before trusting them. Settings > SSH keys lists the keys in
  `~/.ssh` and other locations, generates ED25519 keys, adds them to the
  ssh-agent (which remembers the passphrase) or to a GitHub/GitLab/Gitea
  account; a first-time SSH assistant does it in one go.
- **AI code review** of a branch (branch menus) or of two compared commits,
  with the AI provider from Settings > AI and an editable prompt.
- **Private AI** (Settings > AI, off until you turn it on): pick a provider
  card. **Anthropic** (Claude models; default Claude Opus 5.5 with adjustable
  effort): "Sign in with Anthropic" runs the official `ant` CLI's browser
  sign-in, no key to copy, or paste an API key ("Create a key" opens the
  Console); billed to the Anthropic Console account. **OpenAI** with an API
  key. **Local** models through Ollama or any OpenAI-compatible server (LM
  Studio, llama.cpp, vLLM). **CLI**: Claude Code or Codex with your
  subscription. Each card shows when it is ready; a model picker and a
  connection test that sends none of your code. Anthropic, OpenAI and local
  servers can also call tools in a conversation (for the AI assistant). Every AI button says where the data goes ("Local ·
  model" or "Cloud · service"); lines the secret detector flags are masked
  and the context is capped before anything is sent. Features: **Explain**
  a commit, a diff or a file's history (context menus, streamed into a side
  panel); **Suggest resolution** in the conflict editor (a merged file with
  an explanation, shown as a review card, never applied by itself);
  **natural-language search** (history search mode "Ask": "by Ana last month
  in src/" becomes editable filter chips; simple phrases in English and
  Portuguese are read offline when AI is off); **Split into commits** (local
  changes toolbar: the model groups hunks with messages, you edit and move
  them, then one job commits group by group after a restore point); **Write
  with AI** for pull request descriptions (also for stacked requests) and
  commit messages.
- **AI assistant panel** (Ctrl+Shift+I, the robot button in the status bar,
  View > AI assistant or the palette): a conversation on the right of each
  repository tab, kept while the tab is open ("New conversation" starts
  over), with Markdown answers streamed as they come, the "Local · model" /
  "Cloud · service" badge and a Stop button. The first message carries the
  branch, its upstream and a summary of the local changes; attach the
  selected commit or the local diff. Secrets are masked before anything is
  sent. The assistant reads the repository on its own (status, log with
  filters, show and diff, branches, tags, stashes, worktrees, remotes, blame,
  files of the working tree up to a size, history search) and can run any
  git command, never another program: reading commands run at once, every
  change shows a card with the exact command and the reason, and runs only
  after you press Run, after a restore point, as a normal operation (live
  output, Activity, notifications); its output goes back to the model.
  Force pushes, remote deletions, `reset --hard`, `clean`, history rewrites
  and other risky commands get a red warning. Declined commands are reported
  to the model. It can also open the AI review of a branch and the new pull
  request dialog filled in (you still create it). Providers without tools
  (the CLI ones) answer with text only. **Routines** (Settings > AI >
  Routines, each one can be turned off): found with git alone in the
  background, no AI request: worktrees whose folder is gone or whose branch
  is merged, local branches merged into the default branch or whose upstream
  was deleted, "Do you want me to review the branch X?", commits not pushed
  for days, old stashes, a merge or rebase stopped halfway. They show as
  cards on top of the panel with a count on its button: run the fix (with
  the same approval), ask the assistant, or "Don't ask again".
- **Profiles**: per-repository name, email, SSH key and commit signing.
- **Built-in terminal** (Ctrl+` or Ctrl+J, the toolbar's Terminal button, View >
  Terminal or the palette): a panel under the tab, across the sidebar and the
  view, running your shell (`$SHELL`, PowerShell on Windows, or a command set in
  Settings > Tools) in the repository or worktree folder, through a real
  pseudo-terminal (ConPTY on Windows). Colors (16, 256 and true color) follow the
  theme, with bold, dim, italic, underline and inverse, block/bar/underline
  cursors and the alternate screen, so vim, less and htop work; resizing the
  panel resizes the terminal. Scrollback with the wheel or Shift+PageUp /
  PageDown (Shift+End returns), drag to select (Shift+drag in programs that use
  the mouse), double-click selects a word, Ctrl+Shift+C / Ctrl+Shift+V copy and
  paste (Ctrl+C copies a selection, else interrupts), bracketed paste, and a
  right-click menu with Clear, Restart and Open in external terminal. While it
  has the focus every key goes to the shell except the show/hide shortcut. Each
  tab keeps its own shell when you switch tabs; closing the tab ends it, and a
  shell that exits restarts with Enter. Alt+click on the toolbar button (or its
  ⏷) opens the external terminal instead, and a setting makes that the default.
- **External tools**: open the repository in a terminal, the file manager or
  your editor/IDE (VS Code, Zed, Sublime, JetBrains, Neovim, Cursor or a custom
  command); external diff and merge tools (Meld, KDiff3, Beyond Compare,
  P4Merge, VS Code, vimdiff, git's difftool/mergetool or a custom command).
  Files in local changes, commit details, the compare view and the file tree
  open in the editor or the file manager; a diff line opens in the editor at
  that line (right-click); Ctrl+D compares a file in the external diff tool.
- **Preferences**: global git identity, git executable and verbose git output,
  code font and size, tab width, relative/absolute/long dates, system accent
  color, toolbar buttons, branch name space replacement, default merge type.
- **Command palette** (Ctrl+P): commands, branches to check out (local and
  remote), pinned refs, files (opens their history), tabs, "Create pull
  request", "Add worktree" and custom commands, grouped by kind with an icon
  and their shortcuts, matched characters highlighted, recently used entries
  first. Light/dark theme, zoom, tabs that reopen with the app.
- **Customizable keyboard shortcuts** (Settings > Shortcuts): click a shortcut
  and press the new keys, several keys per action, reset one or all, conflicts
  flagged.
- **Custom commands** (Settings > Custom commands): shell commands, programs
  with arguments or URLs for the repository, a commit, a branch, a file or a
  submodule, in the context menus (submenus with `/` in the name) and the
  palette. Variables `$SHA`, `$SHORT_SHA`, `$branch`, `$file`, `$path`,
  `$remote`, `$submodule`, `$selected_shas` (shell-quoted when needed); an
  optional form before running (text, branch, file, checkbox, choice, each
  value becoming `$name`); per-system commands; confirm, show output (live
  window, also in Activity) and refresh after. Teams can share them in
  `.spider/custom-commands.json` (same format as "Copy as JSON"); each shared
  command shows its text and asks for approval before its first run, and again
  when it changes.
- **Status bar**: the current branch (a click opens quick checkout) with its
  upstream and ahead/behind, the repository state (merging, rebasing,
  bisecting…), the running operation with a spinner, its progress and a cancel
  button, the graph filter, the last fetch time and the author identity (a
  click edits it). The pulse button and the running operation open the
  **Activity** window with every operation, the exact git commands, their
  output and result (user and background operations apart). Running
  operations (fetch, pull, push, clone…) can be cancelled.
- **Toasts**: finished operations say what they did in the bottom-right corner
  ("Pushed 3 commits to origin/main", "Fetched 2 remotes") and fade out (not
  while hovered); errors stay until dismissed, with Copy (and Delete the lock
  file when git left one behind).
- **Operation timeline — undo anything**: before every operation that
  rewrites or drops work (rebase, reset, merge, cherry-pick, amend, discard,
  stash drop, branch and tag delete, force push, custom commands…) Spider saves
  a restore point: refs, HEAD, stashes, the index and the working tree
  (untracked files included, up to 100 MB) in hidden refs
  (`refs/spider/restore/…`, never pushed), without touching your files. The
  timeline (Edit > Operation timeline, Ctrl+Alt+Z) lists them by day with what
  changed (moved/deleted branches, dropped stashes, saved files) and the
  backups of history rewrites (`refs/spider/backup/…`). "Restore…" brings back
  branches, tags, HEAD, stashes and, if you want, the files — after saving the
  current state as a new point, and ending a rebase or merge in progress.
  Ctrl+Z and the Undo button on the toast pick the newest step: a quick undo
  or a restore point. Points are kept for N days (Settings > Safety).
- **Secret detection**: before a commit (and a push), the staged lines (and
  the commits to push) are scanned for API keys and tokens (AWS, GitHub,
  GitLab, Slack, Stripe, Google, OpenAI, Anthropic, npm, PyPI…), private keys,
  passwords in URLs, hard-coded secrets, `.env`/key files and high-entropy
  strings. A warning shows the lines found (masked) with Unstage, Ignore once,
  Add to allowlist (per repository, stored as hashes) and Cancel; `spider:allow`
  on a line accepts it. Rules can be turned off, custom patterns added, and the
  check disabled (Settings > Safety).
- **Learning mode** (Window > Learning mode): a panel shows the git commands
  each action runs, as they run, with copy buttons and a short explanation;
  the tooltips of Fetch, Pull, Push, Stash, Pop and Commit show their command.
- **Live refresh** without freezing: the working folder is watched for
  changes (or polled at a set interval), reloads run in the background, and
  long operations that finish while the window is in the background raise a
  desktop notification. Window size and position, panel widths and scroll
  positions are remembered.
- **Git-flow** without the git-flow extension (toolbar ☰ > Git-flow): init
  with custom branch names and prefixes (stored in the same config keys as
  git-flow AVH), start and finish features, releases and hotfixes (no-ff,
  tag with a message, merge back into develop, delete the branch, push), and
  remove the settings. Flow branches get "Finish…" in their sidebar menu.
- **Git hooks editor** (Repository > Git hooks…, Repository settings, palette):
  every hook git knows in the real hooks folder (`core.hooksPath` and
  worktrees respected) with its state (active, off, only git's sample, not
  set); create one from a template (block commits on main, Conventional
  Commits message, `cargo fmt --check`, `npm test` before pushing, conflict
  markers, issue number from the branch name) or from git's sample; edit with
  syntax colors; turn on and off (executable bit on Unix, `NAME.disabled` on
  Windows); delete with confirmation. The old text of a replaced or deleted
  hook is copied to `.git/spider/hook-backups/` and can be restored from
  "Earlier versions". "Run now" runs it as git would (`git hook run`, with a
  test message file for `commit-msg`), with its output in the window and the
  Activity window, after a restore point. Hooks managed by husky, lefthook,
  pre-commit or a versioned `core.hooksPath` folder show a warning and are
  read-only until "Edit anyway".
- **Bisect**: start from a commit's menu (or two selected commits), mark
  commits good / bad / skipped from the history menu or the banner; marked
  commits are colored in the graph, and the banner shows the commit being
  tested, a timeline of the marks, the revisions and steps left, the first bad
  commit once found (all clickable) and Reset.
- **Patches**: save or copy a commit, several selected commits or a range as
  one patch (`format-patch`), the local changes or a stash. Apply a patch
  from a file, by dropping a `.patch`/`.diff`/`.eml` file on the window or
  by pasting it (Ctrl+V in the history or local changes): a preview lists the
  commits and files and checks whether it applies cleanly, is already applied
  or needs a 3-way merge; then commit it (`am`), or only change (and
  optionally stage) the files (`apply`). A stopped `am` shows the banner
  with Continue, Skip and Abort.
- **Updates**: a check once a day against GitHub Releases (can be turned off
  in Settings) shows an Update button in the toolbar. Its window installs the
  new version for the AppImage, the Windows installer, the macOS app and the
  copies installed by `get.sh`/`get.ps1` (download, SHA-256 check against the
  release's `SHA256SUMS`, replace, restart), and says how to update the other
  formats (Flatpak, packages, Homebrew, Scoop). Nothing is downloaded before
  you click Install.

Writes go through the `git` command line, so hooks, credential helpers, SSH
config and Git LFS behave exactly as in the terminal. Reads use libgit2 for speed.
Git must be installed and on the `PATH` (or chosen in Settings > Git).

## Keyboard shortcuts

Every shortcut except the context keys at the end of the table can be changed
in Settings > Shortcuts. Defaults:

| Action | Shortcut |
|---|---|
| Command palette | Ctrl+P or Ctrl+Shift+P |
| Open repository | Ctrl+O |
| Settings | Ctrl+, |
| Refresh | F5 or Ctrl+R |
| Open Quickly (search known repositories) | Ctrl+Shift+O |
| New tab (Repository Manager) / reopen closed tab | Ctrl+T / Ctrl+Shift+T |
| History (again: jump to HEAD) / Local changes | Ctrl+1 / Ctrl+2 |
| Search commits (or find in the diff under the pointer) | Ctrl+F |
| Next / previous match | F3 / Shift+F3 (Enter / Shift+Enter in the search field) |
| Jump to HEAD | Ctrl+0 |
| Go to commit (Go to line in the blame under the pointer) | Ctrl+G |
| Only the current branch in the graph | Ctrl+Shift+A |
| Show reflog | Ctrl+Shift+. |
| Show / hide the commit details | Ctrl+Alt+D |
| Show / focus / hide the built-in terminal | Ctrl+` or Ctrl+J |
| Show / hide the AI assistant | Ctrl+Shift+I |
| Large diff window (diff focused) / large commit details (commit list focused) | Space |
| Copy commit info (commit list focused) | Ctrl+Shift+C |
| External diff of the selected file | Ctrl+D |
| Previous / next hunk in the diff | Ctrl+Up / Ctrl+Down |
| Blame: back / forward | Alt+Left / Alt+Right |
| Commit (in the message box) | Ctrl+Enter |
| Commit and push | Ctrl+Shift+Enter |
| Check out a branch (search) | Ctrl+B |
| New branch | Ctrl+Shift+B |
| New tag (at the selected commit, else HEAD) | Ctrl+Shift+G |
| Rename the selected sidebar branch | F2 |
| Delete the selected sidebar branch, tag or stash (asks first) | Delete |
| Stash (Ctrl/Alt+click on the Stash button: quick stash) | Ctrl+Shift+S |
| Fetch / Pull / Push (dialog) | Ctrl+Shift+F / Ctrl+Shift+D / Ctrl+Shift+U |
| Undo (quick undo or the newest restore point) | Ctrl+Z |
| Operation timeline (restore points) | Ctrl+Alt+Z |
| Open in terminal / show in file manager | Ctrl+Alt+T / Ctrl+Alt+O |
| Close tab, next / previous tab | Ctrl+W, Ctrl+Tab / Ctrl+Shift+Tab |
| Quit | Ctrl+Q |
| *Context keys (fixed):* | |
| Copy commit id (commit list focused) | Ctrl+C |
| Apply the patch on the clipboard (history or local changes focused) | Ctrl+V |
| Repository Manager: open, rename, remove from the list | Enter, F2, Delete |
| Collapse / expand the selected merge | Left / Right |
| Main menu: open the first menu / a menu / switch menus | F10 / Alt+letter / Left, Right |
| Stage / unstage selected files | Enter (Ctrl/Shift-click to select several) |
| Fetch / Pull / Push with options | Alt+click, right-click or ⏷ on the toolbar button |
| Quick stash (no dialog) | Ctrl/Alt+click Stash in the toolbar |
| Move a tab / close a tab | Drag it / middle-click or × |
| Compare two commits / select several | Ctrl+click / Shift+click |
| Move between sidebar, commit list and details | Tab / Shift+Tab |
| Sidebar: move, open/close, check out, select | Arrows, Home/End, Enter, Space |
| Interactive rebase: pick, reword, edit, squash, fixup, drop | P, R, E, S, F, D |
| Interactive rebase: move the selected commits | Alt+Up / Alt+Down |

On macOS, Cmd replaces Ctrl.

### Single instance and links

`spider PATH` and `spider log -- FILE` hand the request to a running Spider
(through a socket in its data folder) and exit; set
`SPIDER_NO_SINGLE_INSTANCE=1` to always start a new window. To clone from the
browser's "Open in Desktop" buttons, register Spider for the
`x-github-client` and `sourcetree` URL schemes: the Linux `.desktop` file does
it already; on Windows add `HKEY_CURRENT_USER\Software\Classes\x-github-client`
(with an empty `URL Protocol` value and `shell\open\command` =
`"C:\path\to\spider.exe" "%1"`), and on macOS add the schemes to
`CFBundleURLTypes` in `Spider.app/Contents/Info.plist`.

## Structure

- `crates/spider-core` — Git logic (libgit2 reads, git CLI writes), no UI code
- `crates/spider-app` — desktop app (`egui`/`eframe`), binary `spider`
- `crates/spider-app/assets/fonts` — embedded fonts (Inter and JetBrains Mono
  under the OFL, Phosphor icons under MIT; licenses next to them), cut down by
  `scripts/build-fonts.py`

## Building

The toolchain runs in a container; nothing needs to be installed on the host
besides Podman. The `dev` helper lives in `~/containers` (see its README).

```sh
dev rust cargo build            # build
dev rust cargo test             # unit and UI tests
dev rust cargo clippy --all-targets
./target/debug/spider [path...] # run on the host
./scripts/install-linux.sh      # release build + app menu entry (Linux)
```

Without the container, plain `cargo build` / `cargo test` work too.

Each tree-sitter grammar is a cargo feature of `spider-core` (`lang-rust`,
`lang-cpp`, `lang-csharp`…, all on by default through the app's
`all-languages` feature). For a smaller binary, pick some:
`cargo build --release --no-default-features --features spider-core/lang-rust,spider-core/lang-python`.

### Development aids

- `SPIDER_SCREENSHOT=out.ppm ./target/debug/spider <repo>` saves a screenshot
  and quits (`SPIDER_SCREENSHOT_FRAMES=N` waits longer).
- `SPIDER_START="changes;select:unstaged:src/main.rs"` opens a specific screen;
  the steps are listed in `startup_commands` in `app.rs` (diff options:
  `diff:sbs,wrap,find=TEXT,large,options,...`, see `diff_prefs::dev_step`;
  `relative-dates` in the commit list; details:
  `details:tree;details:open=src;details:select=src/main.rs`,
  `details:compare=0,3`, `details:workdir=1`, `details:popup`, `details:window`,
  see `details::dev_step`;
  merge, rebase and cherry-pick dialogs: `flow:merge=REV`, `flow:rebase=REV`,
  `flow:pick=REV,REV`, `flow:select=REV,REV`, see `flow::dev_steps`;
  `gitflow:init|start=feature|finish=BRANCH`, `bisect:dialog|start=BAD,GOOD`,
  `patch:FILE`;
  repositories: `manager`, `quick:TEXT`, `overview`, `repo-settings`,
  `workspace:NAME`, `vertical-tabs`, `manager-list`,
  `manager-filter:changes|ahead|behind|problems`, `fetch-all`,
  `insights[:cleanup|rewrite|sparse]`, see `app/repos.rs`;
  hosted services: `issues`, `settings:accounts`, `settings:ssh`,
  `hosted:askpass[=PROMPT]`, `hosted:review=BASE..HEAD`, `hosted:ssh-setup`,
  `hosted:trust=HOST`, `hosted:notifications`, `hosted:new-issue`, see
  `app/hosted.rs`; branch drag and drop menu: `sidebar:drop:SRC>DST` (DST a
  branch or a remote); stacks: `stack:restack|push|prs|absorb|pick`,
  `stack:add=BRANCH`, `stack:insert=BRANCH`, `stack:move=PATH>REV|new`, see
  `ui/stacks.rs`; look: `theme:dark|light|contrast`, `density:compact`;
  sample toasts: `toast:success|info|error`; safety: `timeline`, `restore:N`
  (restore question for the N-th point), `learning`, `secrets:scan` (the
  warning for the staged changes), see `app/safety.rs`; structural diff in every
  repository: `diff:structural`; conflict editor: `conflict:PATH`; AI:
  `ai:ollama=URL,MODEL` (turns AI on with that server), `ai:explain=N`,
  `ai:diff=PATH`, `ai:history=PATH`, `ai:split`, `ai:suggest`,
  `ai:search=TEXT`, `settings:ai`, see `app/ai.rs`; the assistant panel:
  `assistant` or `assistant:MESSAGE`, see `app/assistant.rs`).
- `SPIDER_WINDOW_SIZE=1000x700` sets the first window size (narrow layouts).
- `SPIDER_HOVER=X,Y` moves the pointer there once, to screenshot hover states
  (tooltips, the commit preview card).
- `SPIDER_TIMING=1` prints how long reloading a repository takes.
- `spider --benchmark <repo> [runs]` times each reload step (branches, commits,
  graph layout, status…), loading the whole history, a path search and a text
  search, and prints the best and average of each. `scripts/benchmark.sh`
  runs it on large public repositories, with memory and GUI start time.
- `SPIDER_START=update:appimage|windows|mac|script|flatpak` opens the update
  window as that install kind.

## Installing

Downloads, per OS, are on the [website](https://herlondf.github.io/spider/)
and the [releases page](https://github.com/herlondf/spider/releases). Per-user
install from the latest release, no root/admin, checked against `SHA256SUMS`:

```sh
curl -fsSL https://raw.githubusercontent.com/herlondf/spider/main/get.sh | sh   # Linux
```
```powershell
irm https://raw.githubusercontent.com/herlondf/spider/main/get.ps1 | iex        # Windows
```

## Packaging and releases

CI builds and tests on Linux, Windows and macOS and runs the packaging scripts,
uploading the files as artifacts. Every push to main whose version in
`Cargo.toml` has no tag yet publishes them as release `vX.Y.Z`, once the tests
and builds pass: bump with `scripts/bump-version.sh X.Y.Z` and push. File names carry no version
(`releases/latest/download/<name>` always works):

- Linux (`scripts/package-linux.sh`): `spider-linux-x86_64.tar.gz` (used by
  `get.sh`), `.AppImage`, `.deb`, `.rpm`
- Windows (`scripts/package-windows.ps1`): `spider-windows-x86_64.zip` (used
  by `get.ps1`) and an Inno Setup installer `spider-windows-x86_64-setup.exe`;
  the C runtime is linked statically (`.cargo/config.toml`)
- macOS (`scripts/package-macos.sh`): a universal `Spider.app` in
  `spider-macos-universal.dmg` and `.zip` (ad-hoc signed unless a Developer ID
  is configured)
- Flatpak: `packaging/flatpak/io.github.herlondf.Spider.yml`, built in CI
  (`scripts/flatpak-build.sh` locally; AppStream metadata in `packaging/linux`)
- `scripts/checksums.sh` writes `SHA256SUMS`; `scripts/release-manifests.py`
  writes the winget, Scoop, Homebrew and Flathub manifests

[docs/RELEASING.md](docs/RELEASING.md) is the checklist for releases and for
the steps that need the owner's accounts (Flathub, winget, Homebrew, Apple
notarization, GitHub Pages).

The website lives in `site/` (static HTML/CSS, English and pt-BR, generated by
`python3 site/build.py`) and is published by the manual "Website" workflow.
Benchmarks: `scripts/benchmark.sh` (results in `site/benchmarks.md`).

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option.
