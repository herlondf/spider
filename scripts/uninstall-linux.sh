#!/usr/bin/env bash
# Removes what install-linux.sh installed. Settings are kept in ~/.local/share/spider.
set -euo pipefail
rm -f "$HOME/.local/bin/spider" \
      "$HOME/.local/share/icons/hicolor/256x256/apps/spider.png" \
      "$HOME/.local/share/applications/spider.desktop" \
      "$HOME/.local/share/metainfo/io.github.herlondf.Spider.metainfo.xml"
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
echo "Spider removed."
