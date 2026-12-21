#!/usr/bin/env bash
set -euo pipefail

REPO="TechyCSR/OpenCluely"
APP_NAME="OpenCluely.app"
TAG="${OPENCLUELY_VERSION:-}"

info()  { printf "\033[1;36m==>\033[0m %s\n" "$*"; }
ok()    { printf "\033[1;32m✓\033[0m %s\n" "$*"; }
warn()  { printf "\033[1;33m!\033[0m %s\n" "$*"; }
fail()  { printf "\033[1;31m✗ Error:\033[0m %s\n" "$*" >&2; exit 1; }

if [ "$(uname -s)" != "Darwin" ]; then
  fail "This installer only supports macOS. For Windows, download the installer from https://github.com/$REPO/releases"
fi

OS_VER="$(sw_vers -productVersion)"
OS_MAJOR="${OS_VER%%.*}"
if [ "${OS_MAJOR:-0}" -lt 13 ]; then
  fail "OpenCluely requires macOS 13.0 (Ventura) or newer. Detected macOS $OS_VER."
fi

RAW_ARCH="$(uname -m)"
if [ "$RAW_ARCH" = "x86_64" ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = "1" ]; then
  RAW_ARCH="arm64"
fi

case "$RAW_ARCH" in
  arm64|aarch64) ARCH_SUFFIX="aarch64"; ARCH_LABEL="Apple Silicon (arm64)" ;;
  x86_64)        ARCH_SUFFIX="x64";     ARCH_LABEL="Intel (x86_64)" ;;
  *)             fail "Unsupported macOS CPU architecture: $RAW_ARCH" ;;
esac

info "OpenCluely macOS Installer ($ARCH_LABEL, macOS $OS_VER)"

TMP_DIR="$(mktemp -d /tmp/opencluely-install.XXXXXX)"
trap 'rm -rf "$TMP_DIR"' EXIT

TAR_NAME=""
TAR_URL=""

if [ -n "$TAG" ]; then
  case "$TAG" in
    v*) ;;
    *)  TAG="v$TAG" ;;
  esac
  VER="${TAG#v}"
  TAR_NAME="OpenCluely_${VER}_${ARCH_SUFFIX}.app.tar.gz"
  TAR_URL="https://github.com/$REPO/releases/download/${TAG}/${TAR_NAME}"
  SUMS_URL="https://github.com/$REPO/releases/download/${TAG}/SHA256SUMS.txt"
else
  info "Finding latest macOS build from GitHub Releases..."
  LATEST_JSON="$TMP_DIR/latest.json"
  if curl -fsSL -H "Accept: application/vnd.github+json" \
    "https://api.github.com/repos/$REPO/releases/latest" -o "$LATEST_JSON" 2>/dev/null; then
    TAR_URL="$(grep -Eo "https://github\\.com/$REPO/releases/download/[^\"]+_${ARCH_SUFFIX}\\.app\\.tar\\.gz" "$LATEST_JSON" | head -n 1 || true)"
  fi

  if [ -z "$TAR_URL" ]; then
    API_JSON="$TMP_DIR/releases.json"
    curl -fsSL -H "Accept: application/vnd.github+json" \
      "https://api.github.com/repos/$REPO/releases?per_page=15" -o "$API_JSON" \
      || fail "Could not query GitHub Releases. Check your internet connection."
    TAR_URL="$(grep -Eo "https://github\\.com/$REPO/releases/download/[^\"]+_${ARCH_SUFFIX}\\.app\\.tar\\.gz" "$API_JSON" | head -n 1 || true)"
  fi

  if [ -z "$TAR_URL" ]; then
    fail "No macOS ($ARCH_SUFFIX) release archive found yet in $REPO releases."
  fi
  TAR_NAME="${TAR_URL##*/}"
  BASE_URL="${TAR_URL%/*}"
  SUMS_URL="${BASE_URL}/SHA256SUMS.txt"
  TAG="${BASE_URL##*/}"
fi

info "Downloading $TAR_NAME ($TAG)..."
TAR_PATH="$TMP_DIR/$TAR_NAME"
curl -fL --progress-bar "$TAR_URL" -o "$TAR_PATH" || fail "Failed downloading $TAR_URL"

SUMS_PATH="$TMP_DIR/SHA256SUMS.txt"
if curl -fsSL "$SUMS_URL" -o "$SUMS_PATH" 2>/dev/null; then
  EXPECTED_SHA="$(awk -v f="$TAR_NAME" '$2 == f {print tolower($1); exit}' "$SUMS_PATH" || true)"
  if [ -n "$EXPECTED_SHA" ]; then
    ACTUAL_SHA="$(shasum -a 256 "$TAR_PATH" | awk '{print tolower($1)}')"
    if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
      fail "SHA-256 verification failed for $TAR_NAME (expected $EXPECTED_SHA, got $ACTUAL_SHA)."
    fi
    ok "Verified SHA-256 checksum ($ACTUAL_SHA)"
  else
    warn "No matching entry for $TAR_NAME in SHA256SUMS.txt; skipping checksum check."
  fi
fi

EXTRACT_DIR="$TMP_DIR/extract"
mkdir -p "$EXTRACT_DIR"
tar -xzf "$TAR_PATH" -C "$EXTRACT_DIR" || fail "Failed extracting $TAR_NAME"
[ -d "$EXTRACT_DIR/$APP_NAME" ] || fail "Archive did not contain $APP_NAME"

if [ -w "/Applications" ]; then
  DEST_DIR="/Applications"
else
  DEST_DIR="$HOME/Applications"
  mkdir -p "$DEST_DIR"
  warn "/Applications is not writable without admin prompt; installing to $DEST_DIR"
fi
DEST_APP="$DEST_DIR/$APP_NAME"

info "Stopping any running OpenCluely instance..."
pkill -x opencluely >/dev/null 2>&1 || true
sleep 1

info "Installing to $DEST_APP..."
rm -rf "$DEST_APP"
mv "$EXTRACT_DIR/$APP_NAME" "$DEST_APP"

info "Clearing Gatekeeper quarantine attributes..."
xattr -cr "$DEST_APP" >/dev/null 2>&1 || true

# Ensure LaunchServices, Apps/Launchpad, and Spotlight index OpenCluely immediately.
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$DEST_APP" >/dev/null 2>&1 || true
mdimport "$DEST_APP" >/dev/null 2>&1 || true

ok "Installed OpenCluely ($TAG) to $DEST_APP"
info "Launching OpenCluely..."
open "$DEST_APP"

printf "\n"
ok "OpenCluely is running!"
printf "  Shortcuts: Ctrl+Shift+V (Show/Hide) | Ctrl+Option+R (Voice) | Ctrl+Shift+S (Snap)\n"
printf "  Permissions: Grant Screen Recording & Microphone access when prompted in Onboarding.\n"
printf "  Updates: OpenCluely checks for signed updates automatically in the background.\n\n"
