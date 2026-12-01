#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 4 ]; then
  echo "Usage: $0 <binary-path> <version> <tag> <out-dir>" >&2
  exit 1
fi

BINARY_PATH="$(realpath "$1")"
VERSION="$2"
TAG="$3"
OUT_DIR="$4"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"

mkdir -p "$OUT_DIR"
OUT_ABS="$(realpath "$OUT_DIR")"

if [ ! -f "$BINARY_PATH" ]; then
  echo "Error: binary not found at $BINARY_PATH" >&2
  exit 1
fi

# 1. Build portable .tar.gz archive
STAGE_TAR="$(mktemp -d)"
trap 'rm -rf "$STAGE_TAR" "${STAGE_DEB:-}"' EXIT

PKG_DIR="$STAGE_TAR/texplorer-${TAG}-linux-x86_64"
mkdir -p "$PKG_DIR"
install -m 0755 "$BINARY_PATH" "$PKG_DIR/texplorer"
install -m 0644 "$ROOT_DIR/README.md" "$PKG_DIR/README.md"
install -m 0644 "$ROOT_DIR/assets/texplorer.png" "$PKG_DIR/texplorer.png"
install -m 0644 "$ROOT_DIR/assets/texplorer.svg" "$PKG_DIR/texplorer.svg"
install -m 0644 "$SCRIPT_DIR/texplorer.desktop" "$PKG_DIR/texplorer.desktop"

TAR_OUT="$OUT_ABS/texplorer-${TAG}-linux-x86_64.tar.gz"
tar -C "$STAGE_TAR" -czf "$TAR_OUT" "texplorer-${TAG}-linux-x86_64"
echo "Created $TAR_OUT"

# 2. Build Debian/Ubuntu .deb package
STAGE_DEB="$(mktemp -d)"
mkdir -p \
  "$STAGE_DEB/DEBIAN" \
  "$STAGE_DEB/usr/bin" \
  "$STAGE_DEB/usr/share/applications" \
  "$STAGE_DEB/usr/share/icons/hicolor/256x256/apps" \
  "$STAGE_DEB/usr/share/icons/hicolor/scalable/apps" \
  "$STAGE_DEB/usr/share/doc/texplorer"

install -m 0755 "$BINARY_PATH" "$STAGE_DEB/usr/bin/texplorer"
install -m 0644 "$SCRIPT_DIR/texplorer.desktop" "$STAGE_DEB/usr/share/applications/texplorer.desktop"
install -m 0644 "$ROOT_DIR/assets/texplorer.png" "$STAGE_DEB/usr/share/icons/hicolor/256x256/apps/texplorer.png"
install -m 0644 "$ROOT_DIR/assets/texplorer.svg" "$STAGE_DEB/usr/share/icons/hicolor/scalable/apps/texplorer.svg"
install -m 0644 "$ROOT_DIR/LICENSE" "$STAGE_DEB/usr/share/doc/texplorer/copyright"

INSTALLED_KB="$(du -sk "$STAGE_DEB/usr" | awk '{print $1}')"

cat > "$STAGE_DEB/DEBIAN/control" <<EOF
Package: texplorer
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: amd64
Installed-Size: ${INSTALLED_KB}
Maintainer: Textic <https://github.com/Textic/TExplorer>
Homepage: https://github.com/Textic/TExplorer
Depends: libc6, libgcc-s1, libdbus-1-3, libfontconfig1, libfreetype6, libvulkan1, libwayland-client0, libxcb1, libxcb-render0, libxcb-shape0, libxcb-xfixes0, libxkbcommon0, libxkbcommon-x11-0, libssl3t64 | libssl3, xdg-utils
Recommends: mesa-vulkan-drivers, xdg-desktop-portal
Description: Fast GPU-accelerated file explorer built in Rust (GPUI)
 Modern, minimalist flat-dark file explorer featuring dual-pane split view,
 tabs, built-in Disk Space Analyzer with interactive GPU treemap, instant
 parallel search, universal QuickLook, encrypted P2P transfers (iroh QUIC),
 and native SFTP/FTP/FTPS clients.
EOF

DEB_OUT="$OUT_ABS/texplorer-${TAG}-linux-x86_64.deb"
dpkg-deb --build --root-owner-group "$STAGE_DEB" "$DEB_OUT"
echo "Created $DEB_OUT"
