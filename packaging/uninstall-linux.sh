#!/usr/bin/env bash
# Uninstall the per-user Tunebirch install created by install-linux.sh.
#
# Per-user data (queue.json, settings.json, tunebirch.db, artwork/) is
# left in place at $XDG_DATA_HOME/Tunebirch/. That directory is shared
# with `dnf`-installed builds and contains the user's library, so we
# don't touch it. To wipe data too, follow the printed hint.
#
# Environment overrides:
#   TUNEBIRCH_INSTALL_DIR: install dir (default: ~/.local/share/Tunebirch)
#   XDG_DATA_HOME:         base for ~/.local/share
#   XDG_CONFIG_HOME:       base for ~/.config

set -euo pipefail

DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
INSTALL_DIR="${TUNEBIRCH_INSTALL_DIR:-$DATA_HOME/Tunebirch}"
APPS_DIR="$DATA_HOME/applications"
ICONS_DIR="$DATA_HOME/icons/hicolor/scalable/apps"

removed=0
# `-L` too: `-e` follows a link, and the command link dangles once the binary is gone.
remove() {
  if [[ -e "$1" || -L "$1" ]]; then
    rm -f "$1"
    echo "  removed $1"
    removed=$((removed + 1))
  fi
}

# `remove` can't take the third-party licence dir — its contents are whatever
# `licenses/` held at package time, so removing them by name here would drift
# the moment a fourth file lands there.
remove_dir() {
  if [[ -d "$1" ]]; then
    rm -rf "$1"
    echo "  removed $1"
    removed=$((removed + 1))
  fi
}

echo "==> uninstalling Tunebirch from $INSTALL_DIR"
remove "$INSTALL_DIR/Tunebirch"
# The in-app updater's staged files and rollback copy, there when an update was cut short or the
# app hasn't restarted since one.
remove "$INSTALL_DIR/Tunebirch.old"
remove "$INSTALL_DIR/Tunebirch.new"
remove "$INSTALL_DIR/Tunebirch.new.meta.json"
remove "$INSTALL_DIR/Tunebirch.new.tar.gz"
remove "$INSTALL_DIR/Tunebirch.new.tar.gz.meta.json"
remove "$INSTALL_DIR/LICENSE"
remove_dir "$INSTALL_DIR/licenses"
# Try to rmdir the install dir; non-fatal if user data is mixed in.
[[ -d "$INSTALL_DIR" ]] && rmdir --ignore-fail-on-non-empty "$INSTALL_DIR" 2>/dev/null || true

remove "$APPS_DIR/io.github.kenansalar.Tunebirch.desktop"
# The login entry Settings ▸ Window ▸ Start at Login writes.
remove "$CONFIG_HOME/autostart/io.github.kenansalar.Tunebirch.desktop"
# AppStream MetaInfo, which Tunebirch self-deploys to the per-user
# metainfo dir on first launch (see desktop_integration.rs).
remove "$DATA_HOME/metainfo/io.github.kenansalar.Tunebirch.metainfo.xml"
remove "$ICONS_DIR/tunebirch.svg"
# Legacy: the names older installs used, the pre-rename ones included.
# Mirrors install-linux.sh.
remove "$APPS_DIR/com.github.kenansalar.melodia.desktop"
remove "$APPS_DIR/Melodia.desktop"
remove "$APPS_DIR/melodia.desktop"
remove "$DATA_HOME/metainfo/com.github.kenansalar.melodia.metainfo.xml"
remove "$ICONS_DIR/melodia.svg"
remove "$ICONS_DIR/Melodia.svg"

# Symlinks under ~/.local/bin/: the one the install tail suggests, and the
# pre-rename one the app repoints at this install. Best-effort.
[[ -L "$HOME/.local/bin/tunebirch" ]] && remove "$HOME/.local/bin/tunebirch" || true
[[ -L "$HOME/.local/bin/melodia" ]] && remove "$HOME/.local/bin/melodia" || true

# Cache refresh.
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q "$APPS_DIR" || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t "$DATA_HOME/icons/hicolor" || true
fi

if [[ "$removed" -eq 0 ]]; then
  echo "Nothing to remove: Tunebirch wasn't installed at $INSTALL_DIR."
  exit 0
fi

cat <<EOF

✓ Uninstalled $removed file(s).

User data (library, settings, queue) is preserved at:
    $DATA_HOME/Tunebirch/

To wipe everything including data, also run:
    rm -rf "$DATA_HOME/Tunebirch"
EOF
