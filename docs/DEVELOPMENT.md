# Developing Spider

## Structure

- `crates/spider-core` — Git logic (libgit2 reads, git CLI writes), no UI code
- `crates/spider-app` — desktop app (`egui`/`eframe`), binary `spider`
- `crates/spider-app/assets/fonts` — embedded fonts (Inter and JetBrains Mono
  under the OFL, Phosphor icons under MIT; licenses next to them), cut down by
  `scripts/build-fonts.py`

## Building

Spider needs a stable Rust toolchain (`rustup`) and `git` on the `PATH`.

```sh
cargo build                     # build
cargo test --workspace          # unit and UI tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
./target/debug/spider [path...] # run
./scripts/install-linux.sh      # release build + app menu entry (Linux)
```

`install-linux.sh` embeds the Google OAuth client of Settings > Account &
Sync when `~/.config/spider-dev/google-oauth.env` exists (see
[google-sync.md](google-sync.md)); release builds get it from the repository
secrets.

Each tree-sitter grammar is a cargo feature of `spider-core` (`lang-rust`,
`lang-cpp`, `lang-csharp`…, all on by default through the app's
`all-languages` feature). For a smaller binary, pick some:
`cargo build --release --no-default-features --features spider-core/lang-rust,spider-core/lang-python`.

## Development aids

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
- `SPIDER_TIMING=1` prints the time to the first frame and how long each step
  of reloading a repository takes.
- `spider --benchmark <repo> [runs]` times each reload step (branches, commits,
  graph layout, status…), loading the whole history, a path search and a text
  search, and prints the best and average of each. `scripts/benchmark.sh`
  runs it on large public repositories, with memory and GUI start time.
- `SPIDER_START=update:appimage|windows|mac|script|flatpak` opens the update
  window as that install kind.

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

[docs/RELEASING.md](RELEASING.md) is the checklist for releases and for
the steps that need the owner's accounts (Flathub, winget, Homebrew, Apple
notarization, GitHub Pages).

The website lives in `site/` (static HTML/CSS, English and pt-BR, generated by
`python3 site/build.py`) and is published by the manual "Website" workflow.
Benchmarks: `scripts/benchmark.sh` (results in `site/benchmarks.md`).
