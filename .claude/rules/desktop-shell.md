---
paths:
  - crates/tunebirch-views/src/ui/window_chrome/**/*.rs
  - crates/tunebirch-views/src/ui/shell/tray_bridge.rs
  - crates/tunebirch-views/src/ui/appearance/theme_paint.rs
  - crates/tunebirch-views/src/ui/appearance/window_border.rs
  - crates/tunebirch-views/src/ui/appearance/window_settings.rs
  - crates/tunebirch-views/src/ui/appearance/login_start.rs
  - crates/tunebirch-views/src/ui/callbacks/updater/mod.rs
  - crates/tunebirch-platform/src/services/platform/tray/**/*.rs
  - crates/tunebirch-platform/src/services/platform/registry.rs
  - crates/tunebirch-platform/src/services/platform/launch.rs
  - crates/tunebirch-platform/src/services/platform/login_entry/**/*.rs
  - crates/tunebirch-platform/src/services/platform/session_end.rs
  - crates/tunebirch-integrations/src/services/integrations/media_controls/**/*.rs
  - crates/tunebirch-app/src/services/settings/interface.rs
  - crates/tunebirch-app/src/tasks/device_volume.rs
  - crates/tunebirch/src/main.rs
  - crates/tunebirch/src/boot/**/*.rs
  - crates/tunebirch/wix/main.wxs
  - crates/tunebirch-ui/ui/app-window.slint
  - crates/tunebirch-ui/ui/globals/dialog.slint
  - crates/tunebirch-ui/ui/globals/shell.slint
  - crates/tunebirch-ui/ui/layout/sidebar.slint
  - crates/tunebirch-ui/ui/layout/now-playing-bar.slint
  - crates/tunebirch-ui/ui/views/queue-panel/queue-panel.slint
  - crates/tunebirch-ui/ui/components/custom-titlebar.slint
  - crates/tunebirch-ui/ui/components/caption-buttons.slint
  - crates/tunebirch-ui/ui/components/mini-player/*.slint
  - crates/tunebirch-ui/ui/views/settings/window-chrome-section.slint
  - crates/tunebirch-ui/ui/views/settings/mini-player-section.slint
---

# The desktop shell: window chrome, tray, media keys

**Slint's window API is a cache and winit is the truth**, and what the OS owns attaches late, or
not at all, on at least one platform.

## Window chrome

- **Window controls go through winit, never `slint::Window::set_minimized`/`set_maximized`**,
  which forward only when a cached flag differs, a flag Wayland never clears
  (`window_chrome::controls`).
- **Nothing done through `with_winit_window` reaches the OS before the event loop builds the
  window**, the accessor answering `None`, which a `let _ =` swallows. Go through
  `window_chrome::once_built`, never a post timed to the first show, which a hidden start doesn't
  make; or ride the attributes hook, as maximized does.
- **A caption style is a chip index in Slint and a name in `settings.json`**
  (`window_settings::{idx_for, style_for}`), each chip group's `options` order being the index.
  `idx_for` is exhaustive, but nothing fails on a new style missing `style_for`'s arm, its chip in
  `window-chrome-section.slint` and `mini-player-section.slint`, or its case in
  `custom-titlebar.slint` and `MiniCaptions`. A drawn style rides `CaptionStyle` and adds no branch.
- **The native titlebar, the tray icon and the backdrop style restart rather than apply**, boot
  being each one's only reader: a `DialogKind.restart-*`, a `WindowChrome` callback and
  `window_chrome::controls`' `restart_toggle`.
- **Every respawn goes through `window_chrome::request_respawn_and_quit`**, which can refuse and
  argues why the check sits before the exit.
- **What the OS changes unannounced is re-read in the winit `Focused` arm**: the Windows app mode,
  the accent a window border takes and the login entry. A new OS-owned colour or switch joins that
  arm.
- **The unfocused tint is one brush, `WindowChrome.mantle`**, which argues its terms, and every
  surface the chrome shows through reads it. One spelling the ternary, or `Theme.mantle`, stays
  dark on an unfocused KDE window.

## Tray and media keys

- **The window opens through `tray_bridge::start_window`, and hides and shows through `hide_window`
  and `raise_window`**, the only paths that tell a tray hide from a minimize and rebuild the window
  a Wayland hide re-creates, and every visibility change through `set_window_visible`, whose shadow
  stands in for winit's `is_visible()`, `None` on Wayland. A hidden start leaves the state a tray
  hide does.
- **Every quit goes through `window_chrome::quit`**, `request_respawn_and_quit` aside, **and a
  Windows session end is one** (`platform::session_end`): an installer's Restart Manager or a
  logoff quits the copy whatever Close to Tray says, the `WM_CLOSE` it follows up with only hiding
  it.
- **Start at Login is the OS's login entry, never a `settings.json` field** (`login_entry`). The
  autostart file's name is spelled in `login_entry` and `uninstall-linux.sh`, the Run value's in
  `login_entry` and `main.wxs`, and nothing pins either pair together.
- **`player::engine::state::volume_to_amplitude` is the one volume conversion**, which the OS media
  panel and the device's own control both take; never re-roll `/ 100`.
