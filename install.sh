#!/usr/bin/env sh
# Downloads, SHA-256 verifies, and installs the latest TExplorer release for Linux (x86_64).
#
# Examples:
#   curl -fsSL https://raw.githubusercontent.com/Textic/TExplorer/main/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/Textic/TExplorer/main/install.sh | sh -s -- --deb
#   curl -fsSL https://raw.githubusercontent.com/Textic/TExplorer/main/install.sh | sh -s -- --system
#   curl -fsSL https://raw.githubusercontent.com/Textic/TExplorer/main/install.sh | sh -s -- --version v1.0.0

set -eu

REPO="Textic/TExplorer"
MODE="tar"
SYSTEM_INSTALL=0
VERIFY_ONLY=0
PINNED_VERSION=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --deb)
      MODE="deb"
      ;;
    --tar)
      MODE="tar"
      ;;
    --system)
      SYSTEM_INSTALL=1
      ;;
    --verify-only)
      VERIFY_ONLY=1
      ;;
    --version)
      shift
      if [ "$#" -eq 0 ]; then
        echo "[TExplorer] Error: --version requires a tag (e.g. v1.0.0)." >&2
        exit 1
      fi
      PINNED_VERSION="$1"
      ;;
    -h|--help)
      cat <<'HELP'
TExplorer Linux Installer (x86_64)

Usage:
  curl -fsSL https://raw.githubusercontent.com/Textic/TExplorer/main/install.sh | sh
  curl -fsSL https://raw.githubusercontent.com/Textic/TExplorer/main/install.sh | sh -s -- [OPTIONS]

Options:
  --deb             Install the .deb package via apt (Debian/Ubuntu; auto-installs runtime deps)
  --tar             Install portable tarball to ~/.local/bin (default)
  --system          Install tarball system-wide to /usr/local/bin (requires root/sudo)
  --version <tag>   Install a specific release tag (e.g. v1.0.0)
  --verify-only     Download and verify SHA-256 checksum without installing
HELP
      exit 0
      ;;
    *)
      echo "[TExplorer] Unknown option: $1 (use --help for usage)" >&2
      exit 1
      ;;
  esac
  shift
done

info() {
  printf '[TExplorer] %s\n' "$1"
}

fail() {
  printf '[TExplorer] Error: %s\n' "$1" >&2
  exit 1
}

OS="$(uname -s)"
ARCH="$(uname -m)"
if [ "$OS" != "Linux" ]; then
  fail "This installer is for Linux only (detected: $OS)."
fi
if [ "$ARCH" != "x86_64" ] && [ "$ARCH" != "amd64" ]; then
  fail "Prebuilt Linux binaries currently support x86_64 only (detected: $ARCH). Build from source with Cargo."
fi

fetch_text() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL -H "User-Agent: TExplorer-Installer" -H "Accept: application/vnd.github+json" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO- --header="User-Agent: TExplorer-Installer" --header="Accept: application/vnd.github+json" "$1"
  else
    fail "Neither curl nor wget is installed."
  fi
}

fetch_file() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL -H "User-Agent: TExplorer-Installer" -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$2" --header="User-Agent: TExplorer-Installer" "$1"
  else
    fail "Neither curl nor wget is installed."
  fi
}

if [ -n "$PINNED_VERSION" ]; then
  case "$PINNED_VERSION" in
    v*) TAG="$PINNED_VERSION" ;;
    *)  TAG="v$PINNED_VERSION" ;;
  esac
  API_URL="https://api.github.com/repos/$REPO/releases/tags/$TAG"
else
  API_URL="https://api.github.com/repos/$REPO/releases/latest"
fi

info "Checking GitHub Releases ($REPO)..."
RELEASE_JSON="$(fetch_text "$API_URL")"

TAG_NAME="$(printf '%s\n' "$RELEASE_JSON" | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
if [ -z "$TAG_NAME" ]; then
  fail "Could not determine release tag from GitHub API response."
fi

if [ "$MODE" = "deb" ]; then
  ASSET_NAME="texplorer-${TAG_NAME}-linux-x86_64.deb"
else
  ASSET_NAME="texplorer-${TAG_NAME}-linux-x86_64.tar.gz"
fi

BASE_DL="https://github.com/$REPO/releases/download/$TAG_NAME"
ASSET_URL="$BASE_DL/$ASSET_NAME"
SUMS_URL="$BASE_DL/SHA256SUMS.txt"

TMP_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT INT TERM

ASSET_PATH="$TMP_DIR/$ASSET_NAME"
SUMS_PATH="$TMP_DIR/SHA256SUMS.txt"

info "Downloading $ASSET_NAME ($TAG_NAME)..."
fetch_file "$SUMS_URL" "$SUMS_PATH" || fail "Failed downloading SHA256SUMS.txt from $TAG_NAME."
fetch_file "$ASSET_URL" "$ASSET_PATH" || fail "Release $TAG_NAME does not contain $ASSET_NAME yet."

info "Verifying SHA-256 checksum against SHA256SUMS.txt..."
EXPECTED_HASH="$(awk -v target="$ASSET_NAME" '
  {
    name = $2
    sub(/^\*/, "", name)
    sub(/^\.\//, "", name)
    if (name == target) { print tolower($1); exit }
  }
' "$SUMS_PATH")"

if [ -z "$EXPECTED_HASH" ]; then
  fail "SHA256SUMS.txt does not contain an entry for $ASSET_NAME; aborting."
fi

if command -v sha256sum >/dev/null 2>&1; then
  ACTUAL_HASH="$(sha256sum "$ASSET_PATH" | awk '{print tolower($1)}')"
elif command -v shasum >/dev/null 2>&1; then
  ACTUAL_HASH="$(shasum -a 256 "$ASSET_PATH" | awk '{print tolower($1)}')"
else
  fail "Neither sha256sum nor shasum is installed."
fi

if [ "$ACTUAL_HASH" != "$EXPECTED_HASH" ]; then
  fail "SHA-256 mismatch for $ASSET_NAME (expected $EXPECTED_HASH, got $ACTUAL_HASH)."
fi

info "SHA-256 verified ($ACTUAL_HASH)."

if [ "$VERIFY_ONLY" -eq 1 ]; then
  info "Verify-only complete for $ASSET_NAME ($TAG_NAME)."
  exit 0
fi

if [ "$MODE" = "deb" ]; then
  if ! command -v apt-get >/dev/null 2>&1; then
    fail "--deb requires apt-get (Debian/Ubuntu). Re-run without --deb for the universal tarball."
  fi
  SUDO=""
  if [ "$(id -u)" -ne 0 ]; then
    if command -v sudo >/dev/null 2>&1; then
      SUDO="sudo"
    else
      fail "Installing .deb requires root or sudo."
    fi
  fi
  info "Installing $ASSET_NAME via apt (includes runtime libraries & Mesa Vulkan driver)..."
  chmod 0755 "$TMP_DIR"
  chmod 0644 "$ASSET_PATH"
  $SUDO env DEBIAN_FRONTEND=noninteractive apt-get update
  $SUDO env DEBIAN_FRONTEND=noninteractive apt-get install -y --install-recommends "$ASSET_PATH"
  info "TExplorer $TAG_NAME installed! Launch it with: texplorer"
  exit 0
fi

# Tarball install
tar -xzf "$ASSET_PATH" -C "$TMP_DIR"
EXTRACTED="$TMP_DIR/texplorer-${TAG_NAME}-linux-x86_64"
if [ ! -f "$EXTRACTED/texplorer" ]; then
  fail "Archive did not contain expected texplorer binary."
fi

if [ "$SYSTEM_INSTALL" -eq 1 ] || [ "$(id -u)" -eq 0 ]; then
  BIN_DIR="/usr/local/bin"
  APP_DIR="/usr/local/share/applications"
  ICON_PNG_DIR="/usr/local/share/icons/hicolor/256x256/apps"
  ICON_SVG_DIR="/usr/local/share/icons/hicolor/scalable/apps"
else
  BIN_DIR="${HOME}/.local/bin"
  APP_DIR="${HOME}/.local/share/applications"
  ICON_PNG_DIR="${HOME}/.local/share/icons/hicolor/256x256/apps"
  ICON_SVG_DIR="${HOME}/.local/share/icons/hicolor/scalable/apps"
fi

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_PNG_DIR" "$ICON_SVG_DIR"
install -m 0755 "$EXTRACTED/texplorer" "$BIN_DIR/texplorer"
if [ -f "$EXTRACTED/texplorer.png" ]; then
  install -m 0644 "$EXTRACTED/texplorer.png" "$ICON_PNG_DIR/texplorer.png"
fi
if [ -f "$EXTRACTED/texplorer.svg" ]; then
  install -m 0644 "$EXTRACTED/texplorer.svg" "$ICON_SVG_DIR/texplorer.svg"
fi
if [ -f "$EXTRACTED/texplorer.desktop" ]; then
  sed "s|^Exec=texplorer|Exec=$BIN_DIR/texplorer|" "$EXTRACTED/texplorer.desktop" > "$APP_DIR/texplorer.desktop"
  chmod 0644 "$APP_DIR/texplorer.desktop"
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

info "TExplorer $TAG_NAME installed to: $BIN_DIR/texplorer"

# Helpful runtime library check (especially useful inside minimal Docker/container desktops)
if command -v ldd >/dev/null 2>&1; then
  MISSING_LIBS="$(ldd "$BIN_DIR/texplorer" 2>/dev/null | awk '/not found/ {print $1}' | tr '\n' ' ')"
  if [ -n "$MISSING_LIBS" ]; then
    printf '\n[TExplorer] Warning: missing shared libraries: %s\n' "$MISSING_LIBS" >&2
    if command -v apt-get >/dev/null 2>&1; then
      printf '[TExplorer] Tip (Debian/Ubuntu): re-run with --deb or install runtime deps:\n' >&2
      printf '  sudo apt-get update && sudo apt-get install -y libdbus-1-3 libfontconfig1 libfreetype6 libvulkan1 mesa-vulkan-drivers libwayland-client0 libxcb1 libxcb-render0 libxcb-shape0 libxcb-xfixes0 libxkbcommon0 libxkbcommon-x11-0 xdg-utils\n\n' >&2
    fi
  fi
fi

case ":${PATH}:" in
  *":${BIN_DIR}:"*) ;;
  *)
    printf '\n[TExplorer] Note: %s is not in your PATH yet. Run:\n' "$BIN_DIR"
    printf '  export PATH="%s:$PATH"\n' "$BIN_DIR"
    printf '  texplorer\n'
    ;;
esac
