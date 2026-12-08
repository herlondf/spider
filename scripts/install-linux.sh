#!/usr/bin/env bash
# Builds Spider and installs it for the current user (no root needed):
#   ~/.local/bin/spider, a menu entry and an icon.
# Uses the `dev` container helper when available, plain cargo otherwise.
set -euo pipefail
cd "$(dirname "$0")/.."

if command -v dev >/dev/null; then
    dev rust cargo build --release -p spider
else
    cargo build --release -p spider
fi

install -Dm755 target/release/spider "$HOME/.local/bin/spider"
install -Dm644 packaging/linux/spider.png "$HOME/.local/share/icons/hicolor/256x256/apps/spider.png"
install -Dm644 packaging/linux/spider.desktop "$HOME/.local/share/applications/spider.desktop"
install -Dm644 packaging/linux/io.github.herlondf.Spider.metainfo.xml "$HOME/.local/share/metainfo/io.github.herlondf.Spider.metainfo.xml"
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
gtk-update-icon-cache "$HOME/.local/share/icons/hicolor" 2>/dev/null || true

echo "Spider installed. Open it from the app menu or run: spider [repository]"
