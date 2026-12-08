#!/usr/bin/env bash
# Builds the Linux release files into dist/ (names without the version, so
# `releases/latest/download/NAME` links keep working):
#   spider-linux-x86_64.tar.gz   binary + desktop entry + install.sh (used by get.sh)
#   spider-linux-x86_64.AppImage updates itself from the app
#   spider-linux-x86_64.deb      Debian / Ubuntu
#   spider-linux-x86_64.rpm      Fedora / openSUSE
# The .deb, .rpm and AppImage need cargo-deb, cargo-generate-rpm and
# appimagetool on the PATH; each one is skipped (with a warning) when its tool
# is missing, unless STRICT=1 (CI). Run after `cargo build --release --locked
# -p spider`, or let this script build.
set -euo pipefail
cd "$(dirname "$0")/.."

arch=$(uname -m)
name="spider-linux-${arch}"
strict="${STRICT:-0}"
mkdir -p dist
[[ -x target/release/spider ]] || cargo build --release --locked -p spider

missing() {
    if [[ $strict == 1 ]]; then
        echo "error: $1 is not installed" >&2
        exit 1
    fi
    echo "warning: $1 is not installed; skipping $2" >&2
}

# Tarball: one folder, as get.sh expects.
stage="target/$name"
rm -rf "$stage"
install -Dm755 target/release/spider "$stage/spider"
install -Dm755 packaging/linux/install.sh "$stage/install.sh"
cp packaging/linux/spider.desktop packaging/linux/spider.png \
    packaging/linux/io.github.herlondf.Spider.metainfo.xml \
    README.md LICENSE-MIT LICENSE-APACHE "$stage/"
tar -czf "dist/$name.tar.gz" -C target "$name"

# Debian / Ubuntu
if command -v cargo-deb >/dev/null; then
    cargo deb -p spider --no-build --output "dist/$name.deb"
else
    missing cargo-deb "the .deb"
fi

# Fedora / openSUSE
if command -v cargo-generate-rpm >/dev/null; then
    cargo generate-rpm -p crates/spider-app -o "dist/$name.rpm"
else
    missing cargo-generate-rpm "the .rpm"
fi

# AppImage: an AppDir with the binary, desktop entry, icon and metainfo.
if command -v appimagetool >/dev/null; then
    appdir=target/AppDir
    rm -rf "$appdir"
    install -Dm755 target/release/spider "$appdir/usr/bin/spider"
    install -Dm644 packaging/linux/spider.desktop "$appdir/usr/share/applications/spider.desktop"
    install -Dm644 packaging/linux/spider.png "$appdir/usr/share/icons/hicolor/256x256/apps/spider.png"
    install -Dm644 packaging/linux/io.github.herlondf.Spider.metainfo.xml \
        "$appdir/usr/share/metainfo/io.github.herlondf.Spider.appdata.xml"
    cp packaging/linux/spider.desktop "$appdir/spider.desktop"
    cp packaging/linux/spider.png "$appdir/spider.png"
    ln -sf usr/bin/spider "$appdir/AppRun"
    # appimagetool is itself an AppImage; extract-and-run avoids needing FUSE.
    APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$arch" appimagetool --no-appstream "$appdir" \
        "dist/$name.AppImage"
else
    missing appimagetool "the AppImage"
fi

ls -l dist
