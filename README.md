<p align="center"><img src="packaging/linux/spider.png" width="112" alt="Spider"></p>

<h1 align="center">Spider</h1>

<p align="center"><b>A fast, friendly Git client for the desktop.</b><br>
Rust · egui · Linux, Windows and macOS · free and open source</p>

<p align="center">
  <a href="https://github.com/herlondf/spider/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/herlondf/spider?color=c4428a"></a>
  <a href="https://github.com/herlondf/spider/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/herlondf/spider/ci.yml?branch=main&label=CI"></a>
  <a href="#license"><img alt="License: MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20%7C%20Apache--2.0-4e3391"></a>
</p>

<p align="center"><a href="README.pt-BR.md">Leia em português</a></p>

<p align="center"><img src="docs/images/history-dark.webp" alt="Spider showing the commit graph of a repository" width="900"></p>

Spider puts the whole Git workflow in one window: a clear history graph,
staging by line, painless rebases and conflicts, pull requests, and an AI
assistant that asks before it touches anything. It opens large repositories
in a blink, with no account and no telemetry.

## Highlights

- **History you can read.** A colored branch graph, search by message, author,
  path or content, and drag and drop to merge, rebase, reorder or squash.
- **Stage exactly what you mean.** Files, hunks or single lines, side by side
  or unified diffs, and a structural diff that ignores formatting.
- **Fearless history editing.** Interactive rebase, stacked branches, absorb,
  a three-way conflict editor with semantic merge, and an operation timeline
  that can undo anything.
- **Your forge, built in.** Pull requests with review, inline comments and CI
  checks for GitHub, GitLab, Bitbucket, Azure DevOps and Gitea.
- **An AI assistant that asks first.** Chat about the repository, let it run
  Git for you with a confirmation and a restore point before each change, and
  get suggestions to clean up merged branches or review new work. Anthropic,
  OpenAI, local models or Claude Code.
- **Everything at hand.** A built-in terminal, Git hooks editor, branch
  intents, Insights with a team activity heatmap, Git LFS, submodules,
  worktrees, bisect and Git-flow.
- **Feels like home on every computer.** Sign in with Google to sync your
  settings, with secrets encrypted by a password only you know.
- **Private by default.** No account, no telemetry; AI is off until you turn
  it on and masks secrets before anything is sent.

<table>
  <tr>
    <td><img src="docs/images/changes-dark.webp" alt="Staging single lines in the local changes view"></td>
    <td><img src="docs/images/history-light.webp" alt="The history in the light theme"></td>
  </tr>
</table>

## Install

| System | How |
|---|---|
| **Linux** | `curl -fsSL https://raw.githubusercontent.com/herlondf/spider/main/get.sh \| sh`<br>or the `.AppImage`, `.deb`, `.rpm` and Flatpak from the [releases](https://github.com/herlondf/spider/releases/latest) |
| **Windows** | `irm https://raw.githubusercontent.com/herlondf/spider/main/get.ps1 \| iex`<br>or the installer from the [releases](https://github.com/herlondf/spider/releases/latest) |
| **macOS** | the universal `.dmg` from the [releases](https://github.com/herlondf/spider/releases/latest) |

Spider needs `git` installed, updates itself when a new release comes out,
and walks you through the setup on the first run.

## Build from source

```sh
git clone https://github.com/herlondf/spider && cd spider
cargo run --release
```

## Learn more

- [All features and keyboard shortcuts](docs/FEATURES.md)
- [Developing, packaging and releases](docs/DEVELOPMENT.md)
- [Website](https://herlondf.github.io/spider/) · [Privacy policy](https://herlondf.github.io/spider/privacy.html)

## License

Spider is dual-licensed under the [MIT](LICENSE-MIT) or
[Apache 2.0](LICENSE-APACHE) license, at your option.
