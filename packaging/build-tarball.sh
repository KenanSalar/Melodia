#!/usr/bin/env bash
# Stage the per-user Linux bundle and tar it. Extract anywhere, run
# `./install-linux.sh`, land under ~/.local/share/Tunebirch/. That path is
# user-writable, which is what lets the in-app updater replace the binary.
#
# Usage:
#   ./packaging/build-tarball.sh                        # tunebirch-v<ver>-<uname -m>-linux.tar.gz
#   ./packaging/build-tarball.sh /tmp/custom.tar.gz     # specific output path
#   ARCH=aarch64 ./packaging/build-tarball.sh           # aarch64
#
# The `-<arch>-linux.tar.gz` suffix is not cosmetic: build-latest-json.py's
# PLATFORM_PATTERNS matches on it, and an artifact it cannot classify aborts the
# manifest build.

set -euo pipefail

# shellcheck source=SCRIPTDIR/build-env.sh
source "$(dirname "$0")/build-env.sh"

BINARY="${BINARY:-$REPO_ROOT/target/release/Tunebirch}"
[[ -f "$BINARY" ]] || { echo "ERROR: $BINARY not found. Run 'cargo build --release -p melodia' first."; exit 1; }
OUTPUT="${1:-tunebirch-v${VERSION}-${ARCH}-linux.tar.gz}"

STAGING="$(mktemp -d)"
trap 'rm -rf "$STAGING"' EXIT
BUNDLE="$STAGING/tunebirch"
mkdir -p "$BUNDLE"

cp "$BINARY"                                       "$BUNDLE/Tunebirch"
cp "$REPO_ROOT/LICENSE"                            "$BUNDLE/"
cp -r "$REPO_ROOT/licenses"                        "$BUNDLE/licenses"
cp "$REPO_ROOT/assets/icons/logo-with-background.svg" "$BUNDLE/tunebirch.svg"
cp "$REPO_ROOT/packaging/io.github.kenansalar.Tunebirch.desktop" "$BUNDLE/"
cp "$REPO_ROOT/packaging/install-linux.sh"         "$BUNDLE/install-linux.sh"
cp "$REPO_ROOT/packaging/uninstall-linux.sh"       "$BUNDLE/uninstall-linux.sh"
chmod +x "$BUNDLE/install-linux.sh" "$BUNDLE/uninstall-linux.sh"

tar -C "$STAGING" -czf "$OUTPUT" tunebirch
echo "Built $OUTPUT"
