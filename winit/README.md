# Vendored winit fork

This directory is a **vendored, trimmed copy** of
[winit](https://github.com/rust-windowing/winit) at the `v0.30.13` tag plus
three commits that add Wayland file drag-and-drop support (upstream
[winit#1881](https://github.com/rust-windowing/winit/issues/1881), unmerged),
a fourth that reports where a file drag is, a fifth that lets an X11 window
ask to be activated as a tray icon would, a sixth that keeps an X11 window's
maximized and stacking state when it is set before the window is mapped, and a
seventh that keeps the Windows event loop's hidden window through a `WM_CLOSE`:

1. `wayland: register drag & drop events` (PR #4009 by PeakKS)
2. `wayland-dnd: use platform-internal WindowId for v0.30.13`
3. `wayland-dnd: percent-decode URIs in text/uri-list`
4. `dnd: positioned drag events on Wayland, X11 and Windows`
5. `x11: WindowExtX11::activate_for_user`
6. `x11: write _NET_WM_STATE while the window is unmapped`
7. `windows: keep the thread event target through WM_CLOSE`

The fourth adds `WindowEvent::DragEntered`, `DragMoved`, `DragDropped` and
`DragLeft`, in the shape `v0.31.0-beta.1` and `beta.2` shipped them (PR #4079):
one event per set of files, each carrying the pointer in physical pixels. The
Windows and X11 halves port that PR, the Windows one with its fix to the
`IDropTarget` vtable, which declared the point as a pointer where COM passes it
by value. Those three platforms send the new events in place of `HoveredFile`,
`DroppedFile` and `HoveredFileCancelled`; macOS is untouched and still sends
the old ones. On Wayland a drop that arrives before the path list waits for it,
rather than sending what has been read so far, and a list naming no file enters
nothing, as on X11 and Windows.

Upstream `master` has since replaced these events with ID-based ones whose paths
are fetched separately (PR #4571), so retiring the fork rewrites the filter's
four arms rather than deleting this directory alone.

The fifth sends `_NET_ACTIVE_WINDOW` with source indication 2, the one EWMH
gives pagers and other clients acting on a direct user request, where
`focus_window` sends 1 and so passes through the window manager's
focus-stealing prevention. Upstream has no equivalent. `ui::shell::tray_bridge`
calls it after a tray restore, which on X11 maps a minimized window again
without focusing it, so retiring the fork needs a replacement there.

The sixth writes the `_NET_WM_STATE` property while a window is unmapped, where
upstream sends only the client message, which EWMH has a window manager act on
for a mapped window. Slint creates every window hidden and maps it at its first
show, so upstream drops a maximize and an always-on-top level set at creation or
before a hidden start is first shown (upstream
[winit#2360](https://github.com/rust-windowing/winit/issues/2360), open).
Retiring the fork needs that fixed upstream.

The seventh answers `WM_CLOSE` on the thread event target, the hidden top-level
window every `EventLoopProxy` event and cross-thread closure is posted to, where
upstream lets `DefWindowProcW` destroy it. Restart Manager and `taskkill` close
a process's top-level windows, after which Slint's `quit_event_loop` and
`invoke_from_event_loop` reach nothing and the process runs on (upstream
[winit#4716](https://github.com/rust-windowing/winit/issues/4716), open; PR
[#4917](https://github.com/rust-windowing/winit/pull/4917), open). Retiring the
fork needs that fixed upstream.

Tunebirch builds it via the `[patch.crates-io]` block in the repo-root
`Cargo.toml`, whose comment says when to delete it, and
[ADR 29](../docs/adr/0029-vendored-winit-fork.md) argues why it is checked in.
The tree has been trimmed to only what's needed to compile the crate: upstream
`examples/`, `tests/`, `docs/`, tooling configs and project docs were removed.
`src/` is intact, including its `changelog` module, which is a real `pub mod`
and part of the compiled crate.

winit's `dpi` sub-crate is **not** vendored. It's unmodified upstream, so
`Cargo.toml` here pulls it from crates.io (`dpi = "0.1.1"`). Vendoring it as a
path crate would create a second, un-unifiable `dpi` instance that clashes
with the `dpi` `muda` pulls from the registry on Windows.

Licensed under Apache-2.0: see [`LICENSE`](LICENSE).
