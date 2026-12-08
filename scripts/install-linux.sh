#!/usr/bin/env bash
# Builds Spider and installs it for the current user (no root needed):
#   ~/.local/bin/spider, a menu entry and an icon.
# Uses the `dev` container helper when available, plain cargo otherwise.
set -euo pipefail
cd "$(dirname "$0")/.."

# Google sign-in (Settings > Account & Sync) needs the OAuth client of the
# build; see docs/google-sync.md. Read from a private file, never the command line.
oauth="${SPIDER_OAUTH_ENV:-$HOME/.config/spider-dev/google-oauth.env}"
mkdir -p target
env_file=target/.build.env
: >"$env_file"
chmod 600 "$env_file"
[[ -r "$oauth" ]] && cat "$oauth" >"$env_file"
trap 'rm -f "$env_file"' EXIT
build='set -a; . target/.build.env; set +a; cargo build --release -p spider'

if command -v dev >/dev/null; then
    dev rust bash -c "$build"
else
    bash -c "$build"
fi

install -Dm755 target/release/spider "$HOME/.local/bin/spider"
install -Dm644 packaging/linux/spider.png "$HOME/.local/share/icons/hicolor/256x256/apps/spider.png"
install -Dm644 packaging/linux/spider.desktop "$HOME/.local/share/applications/spider.desktop"
install -Dm644 packaging/linux/io.github.herlondf.Spider.metainfo.xml "$HOME/.local/share/metainfo/io.github.herlondf.Spider.metainfo.xml"
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
gtk-update-icon-cache "$HOME/.local/share/icons/hicolor" 2>/dev/null || true

echo "Spider installed. Open it from the app menu or run: spider [repository]"
