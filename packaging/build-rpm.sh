#!/usr/bin/env bash
# Build a Fedora RPM from the existing `target/release/Tunebirch` binary.
#
# Run from anywhere; the script resolves the repo root via `git rev-parse`.
# Output: ~/rpmbuild/RPMS/<arch>/tunebirch-<ver>-1.fc<rel>.<arch>.rpm
#
# Usage:
#   ./packaging/build-rpm.sh              # uses existing release binary
#   ./packaging/build-rpm.sh --build      # cargo build --release first
#   ARCH=aarch64 ./packaging/build-rpm.sh # aarch64 (default: native uname -m)
#   sudo dnf install ~/rpmbuild/RPMS/x86_64/tunebirch-*.rpm
#
# The RPM packages the prebuilt binary + a .desktop file + AppStream
# MetaInfo + the SVG logo + the project LICENSE + the third-party
# license texts + the polkit update helper/policy. Per-user data
# (queue.json, settings.json, tunebirch.db, artwork/) stays at
# `$XDG_DATA_HOME/Tunebirch/` and is shared across installs, so neither
# install nor uninstall touches it.

set -euo pipefail

# shellcheck source=SCRIPTDIR/build-env.sh
source "$(dirname "$0")/build-env.sh"

if [[ "${1:-}" == "--build" ]]; then
  # `-p melodia` because the root is virtual: a bare build would compile every
  # member, testkit included, to produce the one binary packaged below.
  echo "==> cargo build --release -p melodia"
  cargo build --release -p melodia
fi

BINARY="${BINARY:-$REPO_ROOT/target/release/Tunebirch}"
[[ -f "$BINARY" ]] || { echo "ERROR: $BINARY not found. Run with --build first."; exit 1; }
FEDORA_REL="$(rpm -E '%{?dist}' | sed 's/^\.//')"

echo "==> packaging tunebirch $VERSION for $FEDORA_REL ($ARCH)"

RPM_HOME="$HOME/rpmbuild"
mkdir -p "$RPM_HOME"/{SPECS,SOURCES,BUILD,BUILDROOT,RPMS,SRPMS}

# Build a source tarball that rpmbuild can unpack in %prep.
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
PKG_DIR="$STAGE/tunebirch-$VERSION"
mkdir -p "$PKG_DIR"

# Stage: binary + icon + desktop file + licenses + polkit helper/policy
cp "$BINARY" "$PKG_DIR/tunebirch"
chmod 0755 "$PKG_DIR/tunebirch"
# With-background SVG for the OS launcher / taskbar / KRunner icon —
# the without-background variant is reserved for the in-app custom
# titlebar where the window mantle provides the disc behind the glyph.
cp "$REPO_ROOT/assets/icons/logo-with-background.svg" "$PKG_DIR/tunebirch.svg"
cp "$REPO_ROOT/LICENSE" "$PKG_DIR/LICENSE"
# The two bundled fonts, the vendored winit fork and the crates on
# copyleft terms are all compiled into the binary, so this package
# redistributes them and owes their license text — Apache-2.0 §4(a),
# GPLv3 §4 and MPL-2.0 §3.2 outright, and SIL's OFL FAQ
# recommends it for a bundled font even though the name-table metadata
# would technically do. `%license` below globs this directory, so a new
# licence file needs no edit here, and flattens the paths, so its
# contents land beside LICENSE in %{_licensedir}/tunebirch/ rather than in
# a `licenses/` subdirectory the way the DEB and AppImage lay them out.
# That still reads as licenses/ATTRIBUTION.txt describes it — "the full
# license text for each sits beside this file" — which is the only
# placement claim it makes, and the only one worth keeping true across
# five formats.
cp -r "$REPO_ROOT/licenses" "$PKG_DIR/licenses"

# Polkit helper + policy for branded auth prompts on in-app updater.
# The helper argv-dispatches to dnf5/dnf/apt/apt-get; the policy
# registers the helper as the target of action
# io.github.kenansalar.Tunebirch.update so the KDE/GNOME auth dialog
# shows "Install Tunebirch update" instead of the raw
# `dnf install -y ...` command line.
cp "$REPO_ROOT/packaging/tunebirch-update-helper" "$PKG_DIR/tunebirch-update-helper"
chmod 0755 "$PKG_DIR/tunebirch-update-helper"
cp "$REPO_ROOT/packaging/io.github.kenansalar.Tunebirch.update.policy" \
   "$PKG_DIR/io.github.kenansalar.Tunebirch.update.policy"

cp "$REPO_ROOT/packaging/io.github.kenansalar.Tunebirch.desktop" "$PKG_DIR/"

# AppStream MetaInfo — KDE Discover / GNOME Software read this for the
# app's display name, developer and license. Shipped verbatim (no
# templating); the same file goes into the DEB, AppImage and per-user
# tarball paths too.
cp "$REPO_ROOT/packaging/io.github.kenansalar.Tunebirch.metainfo.xml" \
   "$PKG_DIR/io.github.kenansalar.Tunebirch.metainfo.xml"

# Best-effort validation — non-fatal so the build still works on hosts
# (e.g. CI runners) without the `appstream` package installed.
if command -v appstreamcli >/dev/null 2>&1; then
  appstreamcli validate --no-net "$PKG_DIR/io.github.kenansalar.Tunebirch.metainfo.xml" \
    || echo "WARNING: appstreamcli reported MetaInfo issues (non-fatal)"
fi

(cd "$STAGE" && tar czf "$RPM_HOME/SOURCES/tunebirch-$VERSION.tar.gz" "tunebirch-$VERSION")

# Generate the SPEC.
cat > "$RPM_HOME/SPECS/tunebirch.spec" <<EOF
%global debug_package %{nil}

Name:           tunebirch
Version:        $VERSION
Release:        1%{?dist}
Summary:        Modern local-first music player with a Material 3-inspired interface
License:        AGPL-3.0-or-later
URL:            https://github.com/KenanSalar/Tunebirch
Packager:       Kenan Salar <kenansalar@users.noreply.github.com>
Source0:        %{name}-%{version}.tar.gz

ExclusiveArch:  $ARCH

# Takes over from the pre-rename melodia package. The bound is fixed, so a
# later package by that name isn't obsoleted too.
Obsoletes:      melodia < 0.26.0
Provides:       melodia = %{version}-%{release}

# Auto-detected runtime deps via rpmbuild's find-requires (fontconfig,
# freetype, wayland, libxkbcommon, alsa-lib, libGL, ...) cover
# everything the binary loads via dlopen / NEEDED entries — no manual
# Requires: list needed.

%description
Tunebirch is a modern, local-first desktop music player with a Material
3-inspired interface. Your music collection stays entirely on your own
machine, with no accounts, streaming or cloud.

It pairs a Slint user interface with a pure-Rust backend: gapless
playback via Symphonia and cpal (MP3, FLAC, M4A/M4B with AAC and ALAC,
Ogg Vorbis, Opus, WAV, AIFF/AIFF-C, Matroska and CAF), a fast local SQLite
library with full-text search, browsing by album, artist, genre and
playlist, OS media controls (MPRIS), and pluggable themes including
system light/dark and Material You.

%prep
%setup -q

%build
# binary is prebuilt; nothing to do

%install
install -D -m 0755 tunebirch %{buildroot}%{_bindir}/tunebirch
# A pre-rename client restarts by the path it was launched from once its own
# update has installed this package.
ln -s tunebirch %{buildroot}%{_bindir}/melodia
install -D -m 0644 io.github.kenansalar.Tunebirch.desktop %{buildroot}%{_datadir}/applications/io.github.kenansalar.Tunebirch.desktop
install -D -m 0644 io.github.kenansalar.Tunebirch.metainfo.xml %{buildroot}%{_datadir}/metainfo/io.github.kenansalar.Tunebirch.metainfo.xml
install -D -m 0644 tunebirch.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/tunebirch.svg
install -D -m 0755 tunebirch-update-helper %{buildroot}%{_libexecdir}/tunebirch-update-helper
install -D -m 0644 io.github.kenansalar.Tunebirch.update.policy %{buildroot}%{_datadir}/polkit-1/actions/io.github.kenansalar.Tunebirch.update.policy

%post
update-desktop-database -q %{_datadir}/applications &>/dev/null || :
touch -c %{_datadir}/icons/hicolor &>/dev/null || :
gtk-update-icon-cache -q -t %{_datadir}/icons/hicolor &>/dev/null || :

%postun
if [ \$1 -eq 0 ]; then
    update-desktop-database -q %{_datadir}/applications &>/dev/null || :
    touch -c %{_datadir}/icons/hicolor &>/dev/null || :
    gtk-update-icon-cache -q -t %{_datadir}/icons/hicolor &>/dev/null || :
fi

%files
%license LICENSE licenses/*
%{_bindir}/tunebirch
%{_bindir}/melodia
%{_datadir}/applications/io.github.kenansalar.Tunebirch.desktop
%{_datadir}/metainfo/io.github.kenansalar.Tunebirch.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/tunebirch.svg
%{_libexecdir}/tunebirch-update-helper
%{_datadir}/polkit-1/actions/io.github.kenansalar.Tunebirch.update.policy

%changelog
* $(date '+%a %b %d %Y') Kenan Salar <kenansalar@users.noreply.github.com> - $VERSION-1
- Initial package of Tunebirch $VERSION.
EOF

echo "==> rpmbuild -bb --target $ARCH $RPM_HOME/SPECS/tunebirch.spec"
rpmbuild -bb --target "$ARCH" "$RPM_HOME/SPECS/tunebirch.spec"

# `%{?dist}` expands to empty on hosts without a Fedora dist tag (e.g.
# the Ubuntu CI runners), so the resulting filename has no `.fcXX` in
# the middle: `tunebirch-0.1.0-1.aarch64.rpm`, not
# `tunebirch-0.1.0-1.fc40.aarch64.rpm`. Match that shape with `${VAR:+...}`
# so the leading `.` only appears when there's actually a dist tag.
OUTPUT="$RPM_HOME/RPMS/$ARCH/tunebirch-$VERSION-1${FEDORA_REL:+.$FEDORA_REL}.$ARCH.rpm"
if [[ -f "$OUTPUT" ]]; then
  echo
  echo "==> built: $OUTPUT"
  echo "==> install with:"
  echo "    sudo dnf install $OUTPUT"
  echo "==> uninstall with:"
  echo "    sudo dnf remove tunebirch"
  echo
  ls -lh "$OUTPUT"
else
  echo "ERROR: expected $OUTPUT not found"
  ls -la "$RPM_HOME/RPMS/$ARCH/" 2>&1
  exit 1
fi
