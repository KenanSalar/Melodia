# Plan: Start at Login and a hidden start (#224, #225)

Status: in progress. Each phase is ticked here in its own change.

- [x] Phase 1: `--hidden`, a start that goes straight to the tray
- [x] Phase 2: the Start at Login switch, Windows and Linux
- [x] Phase 3: Windows closes a copy hidden in the tray for an installer or a session end
- [ ] Phase 4: Tests

## What changes for the user

Today every start draws the window: from the Start menu, a Startup-folder shortcut, or
`~/.config/autostart`. Nothing starts Tunebirch at login. A script that closes the window once the
tray is up still flashes it and races the tray. On Windows, an MSI that Tunebirch didn't start itself
(a downloaded MSI, winget, Settings ▸ Apps) asks each top-level window to close. When the copy is
hidden in the tray with Close to Tray on, the main window hides again and winit's message window is
destroyed. The copy then runs on with a dead tray and the data folder held until the Restart Manager
kills it, and it loses what it writes at quit.

After this lands, Settings ▸ Window has a Start at Login switch, off by default:
- **On:** Tunebirch starts at login hidden in the tray and no window is drawn. The window comes from
  the tray's Show / Hide Window, from a second launch, or from opening a file.
- **By hand:** `tunebirch --hidden` starts the same way.
- **No tray:** a hidden start shows the window. That covers the tray icon switched off, and Linux with
  no StatusNotifier host.
- **Turned off elsewhere:** the switch reads off when Task Manager, Windows Settings or the desktop's
  autostart settings switched the entry off.
- **Windows:** an installer or a logoff closes a copy hidden in the tray the way the tray's Quit
  does, saving state.

What keeps working:
- Any start without the flag shows the window.
- A second launch raises the window, hidden or not.
- A restart that a setting asks for comes back shown. `shutdown.rs:137,157` respawns with no
  arguments, and the MSI's relaunch passes none either (`main.wxs:128`).
- Close to Tray and the tray menu.
- Files on the command line.

## Decisions

- **The window is created hidden, so media keys work before the first show.** Slint 1.19.1 creates
  every window on `resumed` with `visible` forced off (`i-slint-backend-winit/winitwindowadapter.rs:741`).
  The exception is a hidden window on Wayland, which waits for its first show (`lib.rs:670-674`). So
  on Windows and X11 a hidden start has an `HWND`, and `winit_window().await` resolves. SMTC attaches
  through that `HWND` instead of on the loop's first pass after `app.show()`. Linux media keys go
  through MPRIS, which needs no window.
- **A second `--hidden` launch with no files leaves the running copy alone.** It does this by not
  connecting at all, because any connection raises the window: the reader calls
  `on_launch(Vec::new())` on every failure path (`single_instance.rs:199-229`). The frame stays
  files-only, so an older primary still reads a newer launch. A launch that carries files forwards
  them as it does today.
- **The entry is the setting.** Nothing goes into `settings.json`. The switch reads the OS at each
  start and on every focus, as the Windows app mode is re-read (`winit_filter.rs:303-323`).
  - Turning it on clears a Task Manager disable mark.
  - Turning it off deletes the entry.
- **A development build keeps an entry of its own:** `<app id>.Devel.desktop`, and a
  `Tunebirch (development)` Run value. That mirrors its separate `Tunebirch-dev` data folder: it can't
  take over the installed app's entry, and the switch can still be hand-tested under `cargo mcp`.
- **The MSI removes the entry for the user who uninstalls.** This happens on a full uninstall only,
  never during an upgrade, because a stale Run value shows as an unnamed "Program" in Task Manager's
  Startup apps.
  - RPM and DEB can't reach a user's `~/.config`. The Linux entry therefore carries `TryExec=`, so
    the session skips it once the binary is gone.
- **A hidden start shows the window only after the tray has settled.** Linux creates the tray
  synchronously in `tray_bridge::install`, while Windows defers it to the loop's first pass
  (`tray_bridge.rs:206-225`). A hidden start posts its "no tray, show the window" check after that
  deferral. Posted closures run in order, so both platforms read a settled `TRAY_ACTIVE`.
- **A session end quits the way the tray's Quit does.** On `WM_ENDSESSION` it calls
  `slint::quit_event_loop()`, and the usual quit path saves state. For an installer, the Restart
  Manager waits for the exit. For a logoff it is best effort, and the playback monitor's periodic
  save (`tasks/playback_monitor.rs:41`) already covers the queue and position.

## Structure

Paths below are under `crates/`, and `…` stands for `src/services/platform/` in `tunebirch-platform`.

| File | Owns |
|---|---|
| `tunebirch-platform/…/launch.rs` (new) | `Launch { files, start }` and `StartMode::{Shown, Hidden}`, parsed from argv. Also the one spelling of `--hidden`, which the login entry also writes |
| `tunebirch-platform/…/desktop_entry.rs` (new) | The shipped `.desktop` file rendered with a binary's path, for the launcher (`for_launcher`) and the login entry (`for_login`), extracted from `desktop_integration.rs` with `quote_exec` |
| `tunebirch-core/src/utils/atomic_file.rs` | `write_if_changed`, moved from `desktop_integration.rs` for its second user, the login entry |
| `tunebirch-platform/…/login_entry/{mod,xdg,run_key,unsupported}.rs` (new) | The login entry: its state, enable, disable and refresh, plus `SUPPORTED` and the entry's name (dev or installed) |
| `tunebirch-platform/…/registry.rs` | Every registry FFI call: one read the DWORD, string and binary reads share, plus a set and a delete |
| `tunebirch-platform/…/session_end.rs` (new, Windows) | The main window's subclass, answering `WM_ENDSESSION` |
| `tunebirch-views/src/ui/shell/tray_bridge.rs` | `start_window(ui, StartMode)`: either the first show, or the tray-hide state that a hidden start begins in |
| `tunebirch-views/src/ui/window_chrome/mod.rs` | `once_built`, the one wait for the event loop to build the window |
| `tunebirch-views/src/ui/appearance/login_start.rs` (new) | The switch: seeding it, toggling, the re-read on focus, and the failure toast |
| `tunebirch/src/boot/ui_setup/install.rs` | One Windows step that runs once the window exists: SMTC, the caption polish and the session-end subclass |

Duplication collapsed first:
- **Argv parsing** gets one home. `single_instance::library_files_from_argv` moves into `launch.rs`.
- **"After show" work** goes through `window_chrome::once_built`, which awaits `winit_window()` and
  works in every start mode. That covers the two Windows `invoke_from_event_loop` sites, the cover
  retune, and the two sites that awaited by hand (`seed_always_on_top`, the tray's re-maximize).
- **The shipped entry's rendering** is extracted into `desktop_entry.rs` before the login entry
  becomes its second user.
- **`updater::INSTALLER_RUNNING`** is deleted in Phase 3. The end-session handler does its job for
  every installer, not only the in-app updater.

## Prior art

Of the sibling clones, only sonora starts at login and only Strawberry and fooyin have a hidden
start. None reads back the OS's disable marks.

- **sonora**, `crates/state/src/autostart.rs`.
  - Taken: the Run value quotes the exe (237-277); StartupApproved is deleted only when the user turns
    the entry on (279-295); the entry is rewritten at launch so a moved install keeps working
    (55-79); a failed write reverts the switch and shows a toast (85-106); `$APPIMAGE` comes before
    the exe path.
  - Not taken: it treats its own setting as the truth, so a Task Manager disable leaves its switch on.
    It also uses bare `unsafe` blocks and has no hidden start.
- **Strawberry**, `src/core/mainwindow.cpp:1062-1104`.
  - Taken: a hidden start falls back to showing the window when no tray is available or the icon is
    off.
  - Not taken: it restores a hidden window from the last session, so a plain launch can open with no
    window.
- **fooyin**, `src/gui/mainwindow.cpp:119-136`.
  - Taken: a hidden start never calls `show()`.
  - Not taken: it never checks that a tray exists, so the app can be stranded with no way to open it.

## Phase 1: `--hidden`

1. **`launch.rs`.** `Launch::from_argv()` finds `--hidden` anywhere in argv and keeps library files
   the way `library_files_from_argv` does. `main()` parses it at `main.rs:53`, after the literal-first
   `--version` and `--logs` branches.
2. **`single_instance::claim(&Launch)` and `legacy_move::run(&Launch)`.** When the name is taken, a
   hidden launch with no files returns `Claim::Secondary` without connecting.
3. **`tray_bridge::start_window`.** Not `open_window`, which `main.rs` already names for building
   the window.
   - `Shown` calls `ui.show()`.
   - `Hidden` sets `HIDDEN_TO_TRAY` and calls `set_window_visible(ui, false)`, the state `hide_window`
     leaves. The first `raise_window` therefore goes through `show_window`, and the visualizer stays
     off.
   - `Hidden` then posts the tray check described under Decisions.

   `main.rs:129` calls it; the anchors in `main_order_tests.rs` still match.
4. **Work that needs the window goes through `once_built`.** That is the cover retune's first run
   (`boot/ui_setup/views.rs:185`, pinned in `ui_setup_tests.rs`), and on Windows SMTC and the caption
   polish, folded into one step (`install.rs:296-345`).
   - Size and position need no change: `main.rs`'s `open_window` sets them before the window
     exists (`main.rs:269-273`).
   - Maximized does, on Windows. winit maximizes a window created maximized through
     `ShowWindow(SW_MAXIMIZE)` whatever its visibility (`winit/…/windows/window_state.rs:362-368`)
     and only then hides it again (`:392-395`), so a hidden start's window would be shown and
     activated for a moment. So there `tray_bridge::may_create_maximized` keeps it out of the
     attributes hook and `geometry` records the maximize as owed: the first show maximizes through
     winit ahead of Slint's show, and a session that never shows the window leaves the saved
     placement alone (`geometry::snapshot_into`).
   - `geometry::reshow()` returns `None` when there is no live reading, so a Wayland first show
     doesn't rebuild the window.
5. **The winit fork's sixth commit: X11 window state before the first map.** winit sets maximized
   and the window level only through a `_NET_WM_STATE` client message, which EWMH has a window
   manager act on for a mapped window (`winit/…/x11/window.rs`'s `set_netwm`). Slint creates every
   window hidden, so a saved maximize was lost on every X11 start, and a hidden start's
   `once_built` pin re-apply on an X11 session would be too (upstream winit#2360, open).
   - `change_netwm_state` writes the property while the window is unmapped, which EWMH has the
     window manager honor at the map, and sends the message otherwise. Maximized and the window
     level go through it; fullscreen already waits for the window to be visible.
   - `winit/README.md` and the root `Cargo.toml`'s patch comment list it, with #2360 added to what
     retiring the fork needs.
6. **Docs.** `desktop-shell.md` gains the hidden start's state under "Tray and media keys", its
   Window chrome bullet points at `once_built`, and `launch.rs` joins its `paths:`.

**Grown files:**

| File | Lines before | After Phase 1 |
|---|---|---|
| `main.rs` | 296 | 303 |
| `tray_bridge.rs` | 359 | 405 |
| `window_chrome/mod.rs` | 242 | 254 |
| `window_chrome/geometry.rs` | 574 | 591 |
| `boot/ui_setup/install.rs` | 369 | 351 |
| `views.rs` | 226 | 223 |
| `single_instance.rs` | 344 | 335 |
| `launch.rs` | new | 54 |

**Edits made blind from Linux:** the Windows step in `install.rs`, and the maximize a hidden start
owes its first show (`main.rs`, `tray_bridge.rs`, `geometry.rs`).

**Hand checks on Linux:**
- `--hidden` on KDE Plasma, under both Wayland and X11.
- GNOME without the AppIndicator extension: the window shows.
- Tray icon switched off: the window shows.
- While hidden: Show / Hide Window, a second launch, and opening a file.
- A second `--hidden` launch while running leaves the window hidden.
- First show on a second monitor and at another scale.
- The restart a tray-icon change asks for, after a hidden start, comes back shown.
- MPRIS controls before the first show.
- With the window last quit maximized, on Wayland and X11: a normal start and a hidden start's
  first show both come up maximized, and un-maximizing returns to the saved size.
- On X11, quit from the tray a hidden start never shown, then launch normally: the window keeps its
  saved size, position and maximized state.
- On an X11 session (`XDG_SESSION_TYPE=x11`), with the window pinned on top: a hidden start's first
  show is still pinned.

**Hand checks on Windows** (done, 2026-12-19):
- The media overlay and media keys before the first show. Windows 11 draws no overlay for
  Play/Pause; its media card is in Quick Settings (Win+A), which showed the track.
- The caption colour and icon at first show.
- With the window last quit maximized, `--hidden` draws no window, the first Show / Hide brings it
  up maximized, and un-maximizing returns to the saved size. That first show flashes no more than
  a normal maximized start does at creation.
- Quit from the tray a hidden start never shown, then launch normally: the window keeps its saved
  size, position and maximized state.
- Also run on Windows, from the Linux list: the tray icon off; Show / Hide, a second launch and
  opening a file while hidden; a second `--hidden` launch; the pinned first show; a first show on
  the second monitor, both monitors at one scale; and the restart after a tray-icon change.

## Phase 2: Start at Login

1. **Extract `desktop_entry.rs`** from `desktop_integration.rs`, and move its tests with it.
   `write_if_changed` moves to `atomic_file`, its tests with it.
2. **`login_entry`, Linux.**
   - The entry is `$XDG_CONFIG_HOME/autostart/<name>.desktop`.
   - It is rendered from the shipped entry with `install_target()`'s path, with ` %F` replaced by
     `--hidden` and `TryExec=` added.
   - It reads on when the file is present, its `Exec=` carries `--hidden`, and it has no
     `Hidden=true`. `X-GNOME-Autostart-enabled=false` doesn't count: systemd's autostart generator,
     which starts the entry under Plasma's systemd boot, ignores it. A launcher that the desktop's
     own autostart settings copied in shares the file name, so it reads off and boot leaves it alone.
   - It is written through `atomic_file`, after comparing against what is already on disk.
3. **`login_entry`, Windows.**
   - The entry is the Run value under `HKCU\…\CurrentVersion\Run`, holding `"<exe>" --hidden`.
   - It reads on when the value exists and its twin under `Explorer\StartupApproved\Run` is either
     absent or has the low bit of its first byte clear. The observed values are `02`/`06` for on and
     `01` (Settings) or `03` (Task Manager), each followed by a timestamp, for off. The format is
     undocumented, so Phase 4 pins the parse.
   - Enable deletes the twin; disable deletes both values.
   - No new `windows-sys` feature is needed: `RegSetKeyValueW` and `RegDeleteKeyValueW` sit behind
     `Win32_System_Registry` alone.
4. **`login_entry`, everywhere.**
   - `refresh()` rewrites an entry that is on but differs from what would be written. It runs at boot
     beside `desktop_integration::refresh_user_install` (`install.rs:274-279`), so a moved AppImage or
     tarball folder keeps working.
   - On macOS, `SUPPORTED` is false and the row is hidden.
5. **The row**, in `window-chrome-section.slint`, after Close to Tray.
   - Its label and description are declared once and join `has-matches`, the `any-above-*` chain and
     a divider.
   - It uses `ToggleSwitch { manual: true }`, with `Settings.start-at-login`, `-supported` and
     `-changed` added to `settings.slint`.
   - The description says the window opens instead when no tray is active (`Settings.tray-active`).
   - The icon is `login`, which needs `scripts/icons.txt`, a re-subset, and a clean
     `scripts/check-icons.py`.
6. **`login_start.rs`.**
   - The write and its read-back run on `spawn_blocking`, and the switch moves only on the read-back.
   - A failed write logs and shows an `OperationFailed` toast.
   - `winit_filter::on_focus` re-reads the state.
7. **`uninstall-linux.sh`** removes `${XDG_CONFIG_HOME:-$HOME/.config}/autostart/<app id>.desktop`.
8. **Translations:** run `scripts/update-translations.py`, then fill every catalog.
9. **Docs.**
   - README: the System integration bullet covers the switch and `--hidden`.
   - `desktop-shell.md`:
     - the login entry joins what the Focused arm re-reads;
     - its names are spelled in `login_entry` and `uninstall-linux.sh` (and `main.wxs` from
       Phase 3);
     - the new files join `paths:`.
   - `unsafe-rust.md`: its table and counts cover the new registry calls.
   - `ui-patterns.md`: the platform-gated bullet points at the owning module's `*_SUPPORTED`
     constant, not only `library::playback`'s.

**Grown files:**

| File | Lines before | After Phase 2 |
|---|---|---|
| `registry.rs` | 44 | 132 |
| `window-chrome-section.slint` | 326 | 346 |
| `settings.slint` | 663 | 669 |
| `winit_filter.rs` | 403 | 406 |
| `appearance/install.rs` | 187 | 188 |
| `boot/ui_setup/install.rs` | 351 | 356 |
| `atomic_file.rs` | 263 | 272 |
| `uninstall-linux.sh` | 96 | 100 |
| `desktop_integration.rs` | 219 | 152 |
| `desktop_entry.rs` | new | 64 |
| `login_entry/` (four files) | new | 229 |
| `login_start.rs` | new | 91 |

**Edits made blind from Linux:** `registry.rs` and `login_entry/run_key.rs`.

**Hand checks:**
- Switch on, log out, log back in: on KDE Plasma, on GNOME with and without the AppIndicator
  extension, and on Windows 11. The window stays hidden where a tray is up and opens where none is.
- Turn the entry off elsewhere, then focus Tunebirch and check the switch reads off: Remove in KDE's
  Autostart settings (Plasma has no disable toggle, KDE bug 274920), GNOME Settings ▸ Apps ▸
  Tunebirch ▸ Autostart, Task Manager's Startup apps, and Windows Settings ▸ Apps ▸ Startup. Switch
  it back on from Tunebirch and check the other tool reads it on.
- Add Tunebirch in KDE's Autostart settings, then start it: the switch reads off, and the copied
  file is byte-identical after the boot refresh. Switching on replaces it with the hidden entry.
- Move an AppImage and start it from the new place: the entry's `Exec=` and `TryExec=` follow.
- Update with the switch on.
- A dev build's switch writes `<app id>.Devel.desktop` or `Tunebirch (development)` and leaves the
  installed app's entry alone.
- The tarball's uninstall removes the entry.

Done on Linux (KDE Plasma 6.8, Wayland, systemd boot), 2026-12-19: every check above except GNOME
and a real logout. The login was checked by running `systemd-xdg-autostart-generator` into a scratch
folder and starting the unit's command with `systemd-run --user`, and the update by renaming a
binary over a tarball install.

Done on Windows 11 with the dev build, 2026-12-19:
- **Login:** run by starting the `Run` value's command with no console and no `wShowWindow`, not
  through a real logout. With the tray up, no window is drawn. With the tray icon off, the window
  opens.
- **Settings ▸ Apps ▸ Startup:** driven through UI Automation, both ways. It writes `01` and a
  timestamp for off, and shows the entry as "Tunebirch".
- **Task Manager:** read only. It runs elevated, so a medium-integrity shell can't drive it. Its
  `03` mark was written by hand; a boot then reads the switch off and leaves the mark in place.
- **A moved exe:** run on a path whose command passes 128 UTF-16 units, so the read takes the
  retry. The value follows the exe, and a second start doesn't rewrite it.
- **The update:** the MSI upgrade was skipped, since its UAC prompt needs someone at the console.
  A relaunch from the same path leaves the value alone.
- **The dev build:** it touches only `Tunebirch (development)`. The `Run` key matched its snapshot
  afterwards.

## Phase 3: Windows closes a copy hidden in the tray for an installer or a session end

1. **Subclass, then log.** `session_end.rs` calls `SetWindowSubclass` on the main `HWND`, from
   Phase 1's step that runs once the window exists. It logs each `WM_QUERYENDSESSION`,
   `WM_ENDSESSION` and `WM_CLOSE`, and passes every message on to `DefSubclassProc`.
   - The `HWND` comes from `win32_hwnd`, in the same step as SMTC.
   - `muda` 0.21.2 already imports `SetWindowSubclass` from `comctl32` by name, so linking needs no
     manifest.
   - It needs `windows-sys`'s `Win32_UI_Shell` and `Win32_UI_WindowsAndMessaging` features, which
     muda and tray-icon already build. The line stays at 0.61.2, the release tokio, mio and tray-icon
     resolve: the latest, 0.101.0, would be a second copy.
2. **Confirm the messages before building on them.** Record which messages reach the main window, and
   in what order, for an MSI upgrade over a hidden copy: one run by hand and one by the in-app
   updater.
   - Microsoft documents `WM_QUERYENDSESSION`, then `WM_ENDSESSION`, both carrying
     `ENDSESSION_CLOSEAPP`, then `WM_CLOSE` to a copy that is still running
     ([guidelines for applications](https://learn.microsoft.com/windows/win32/rstmgr/guidelines-for-applications)).
   - Microsoft's pages disagree on which parameter carries `ENDSESSION_CLOSEAPP`.
   - **Recorded on Windows 11, 2026-12-19**, with a 0.25.99 build of step 1 and Close to Tray on,
     upgraded by the published v0.26.0 MSI. Both runs logged `WM_QUERYENDSESSION` (`lParam` 0x1),
     `WM_ENDSESSION` (`wParam` 1, `lParam` 0x1), then `WM_CLOSE` about 100 ms later, so
     `ENDSESSION_CLOSEAPP` rides `lParam`.
     - By hand, over a copy started with `--hidden` and never shown: it ran on, and the Restart
       Manager forced it closed 30 s later (events 10006, 10002), without its quit-time save.
     - In-app, over a shown copy, its Install button needing the window: the `WM_CLOSE` quit it
       through `INSTALLER_RUNNING`, cleanly.
3. **Quit on `WM_ENDSESSION`.** With `wParam` TRUE, the subclass runs the callback boot hands it,
   which is `slint::quit_event_loop()`. This applies to an installer and a logoff alike (see
   Decisions).
4. **Retire `INSTALLER_RUNNING`** once step 2 shows the in-app updater's msiexec reaching the subclass
   too. That deletes `INSTALLER_RUNNING`, `InstallerRunning` and `installer_running`, the guard at
   `swap.rs:130`, and the read at `tray_bridge.rs:48`.
5. **The winit fork.** `thread_event_target_callback` answers `WM_CLOSE` with 0, instead of letting
   `DefWindowProcW` destroy the window (`winit/src/platform_impl/windows/event_loop.rs:2547`).
   - Slint's `quit_event_loop` and every `invoke_from_event_loop` post through that window
     (`i-slint-backend-winit/lib.rs:1012-1021`). If the Restart Manager's `WM_CLOSE` won the race, the
     quit would be lost, and with it the tray's actions and a second launch's raise.
   - Seen on Windows 11, 2026-12-19, with Close to Tray off: `taskkill` without `/F` on a copy
     hidden in the tray sends `WM_CLOSE` to that window, the only one it finds visible. The window
     is destroyed and the copy runs on.
   - `winit/README.md` lists the change as the fork's seventh commit and adds it to what retiring
     the fork needs.
   - ADR 29's retirement condition names only drag and drop, so that gets raised when this phase
     lands.
6. **WiX.** A deferred, impersonated `WixQuietExec` deletes the Run value and its StartupApproved twin.
   - It runs only when `REMOVE~="ALL" AND NOT UPGRADINGPRODUCTCODE`, with `Return="ignore"`.
   - Spell it against WiX v4's util docs when writing it.
   - The `MSIRMSHUTDOWN` comment (`main.wxs:105-110`) stops naming `installer_running`. The property
     stays, as the backstop for a copy that doesn't answer.
7. **Docs.**
   - `unsafe-rust.md`: its table and counts.
   - `desktop-shell.md`: what a session end does.

**Hand checks on Windows 11:**
- An MSI upgrade over a hidden copy, by hand and through winget, with Close to Tray on and off.
- An uninstall from Settings ▸ Apps over a hidden copy, then check Task Manager's Startup apps.
- The in-app update over a hidden copy.
- A logoff and a shutdown with Tunebirch hidden; after the next login, the queue position is kept.

Done on Windows 11, 2026-12-19, with a 0.25.99 build and the published v0.26.0 MSI. Every copy below
quit on `WM_ENDSESSION`, its shutdown finishing within 30 ms, before any `WM_CLOSE`, with no force
by the Restart Manager:
- **By hand**, with the installer's UI over a copy started with `--hidden`, Close to Tray on.
- **As winget runs an MSI** (`/quiet /norestart`), Close to Tray off. Tunebirch has no winget
  package, so that was the stand-in.
- **In-app**, with the window closed to the tray once the install started.
- **Uninstall**, over a copy hidden in the tray with Start at Login on and an on mark under
  `StartupApproved`. Run through `msiexec /x`, which Settings ▸ Apps runs for an MSI: the quiet
  exec deleted both values. Task Manager listed the entry before; it wasn't reopened after.

Not run: the logoff and the shutdown.

## Phase 4: Tests

## Out of scope

- **macOS:** no macOS build ships. Its login item can come with one.
- **A choice of how a login start opens:** hidden is what #224 asks for.
- **Flatpak and Snap**, which would go through the desktop's background portal instead of the
  autostart folder.

## Gates, every phase

- `cargo fmt --all`
- `cargo clippy --all-targets --locked --workspace -- -D warnings`
- `cargo test --locked --workspace`, so a test the phase breaks is fixed in that phase
- The comment audit in `code-style.md`
- A Windows phase runs the same gates on the Windows machine
