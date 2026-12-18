# Plan: rename Melodia to Tunebirch (#115)

Status: **in progress** (Phases 0 to 7 done; Phase 8 follows the merge) · Created: 2026-12-14 · Issue: #115 · Closes the window: #116

## Context

**What you see today.** "Melodia" appears in the window title, titlebar, About, tray, OS media
controls, the system mixer and 51 translated strings. Internally it names the binary, the
packages, the data folder (`~/.local/share/Melodia`, `%APPDATA%\Melodia`), the database, the logs
and the socket. The app ID is `com.github.kenansalar.melodia`, and the repo is
`KenanSalar/Melodia`.

**Why.** The name is the common word for "melody", so nobody can search for it. Flathub won't
accept `com.github.*` IDs ("reserved for official projects of the code hosting platform"). Every
channel in #73 publishes an ID that is cheap to change before it exists and costly after.

**What you see after.** Tunebirch everywhere, with the new logo, and a Tunebirch theme beside the
other theme families. Each install method moves existing installs across without losing data:
library, ratings, playlists, covers, station logos, settings and scrobbling logins. Once #116
closes the compat window, `git grep -i melodia` finds only the first line of two shipped
migrations, `20260514000000_initial_schema.sql` and `20261112000000_track_loudness.sql`. A shipped
migration is checksummed whole, comments included, so neither can change.

**Name checks (2026-12-14).** Tunebirch is free everywhere checked:
- GitHub: no repository uses it, and the user/org name is free.
- Package registries: crates.io, npm, PyPI, Homebrew, Snap, the AUR, Flathub, winget and Repology
  have nothing.
- App stores: Google Play shows "No results"; the App Store has no match.
- Domains: whois has `.com`, `.org`, `.net`, `.io` and `.fm` unregistered. `.app`, `.dev` and
  `.music` have no DNS records.
- Trademarks: a hand search of TMview and USPTO in classes 9 and 42 on 2026-12-15 found nothing.

## What #115 gets wrong or misses

Each finding below was checked against the code on 2026-12-14.

1. **Shipped clients cannot install an AppImage or tarball update at all, whatever the name.**
   - The staged file is created with `File::create` (`install/download.rs:202,206`), which gives
     it mode 0644. It is renamed over the target (`install/swap.rs:183`) without an execute bit.
     Nothing in the updater sets permissions.
   - The smoke test's `Command::new(target)` (`install/verify.rs:50`) then fails to spawn the new
     file, and the update rolls back. `tests/verify_tests.rs:43` sets 0755 on its own fixture,
     which is why the test suite never sees this.
   - The tarball key's asset is the `.tar.gz` itself (`build-latest-json.py:57,63`), and nothing
     extracts it. So the archive's bytes are what gets swapped in as the binary.
   - Consequence: today the `Melodia ` prefix check binds no shipped client. The installed client
     is the one that runs an update, so the fix works from the first release that carries it. An
     AppImage or tarball install on v0.25.0 or older downloads that release by hand once. RPM, DEB
     and MSI skip the smoke test and update in-app as before.
2. **The move has to run before `Paths::resolve()`, not only before the single-instance claim.**
   - `resolve` creates every folder (`config.rs:50-52`). Run first, it would create the new folder,
     and the move would then refuse because that folder exists.
   - `--logs` resolves too (`main.rs:40-45`). A `tunebirch --logs` before the first boot would
     block the move for good.
3. **A moved folder does not blank the library's covers.** `scan/repair.rs` already re-points
   `tracks`, `albums`, `artists` and `playlists` by their content-addressed file name at the start
   of every scan. Only the two radio columns are left blank. The relative-path migration is still
   right: it covers radio, avoids blank covers until the first scan, and lets that relocation half
   of `repair.rs` be deleted.
4. **Exported files carry the name as a format.** These tags sit in users' files on disk, so no
   release can migrate them:
   - playlists: `#MELODIA-HASH:` and `#MELODIA-CUE-TRACK:` (`playlist_files/m3u.rs:15-16`)
   - stations: `#MELODIA-WEBSITE/LOGO/GENRE/COUNTRY/STATION:` (`library/radio_files.rs:24-34`)

   This is decision D2.
5. **Missing from the issue's list:**
   - GNOME keep-above matches the window class on `"melodia"` (`always_on_top/gnome.rs:39`), so it
     breaks when the app ID changes.
   - The KWin script names `melodia_pin` and `melodia_keep_above_<hash>` (`kwin.rs:20,135`).
   - The log filter's binary token `Melodia={level}` (`logging.rs:57`) has to change in the rename
     release, not the crates pass, because the binary's log target is its `[[bin]]` name.
   - The MSI's `RestartResource` names only `Melodia.exe` (`main.wxs:310`). The new MSI has to
     close the running old client too, so it lists both exe names during the window.
6. **Debian rename shape.** The issue has `Replaces`/`Breaks`/`Provides`. Debian Policy's
   "replacing whole packages" case is `Conflicts` + `Replaces` (+ `Provides`): with them, dpkg
   removes the old package. `Breaks` only deconfigures it.
7. **AppStream.** Flathub's rename procedure puts the old ID in both `<provides>` and `<replaces>`,
   not `<replaces>` alone.
8. **Small corrections:**
   - The Discord generator is `scripts/gen-discord-assets.py`, not `.sh`.
   - `MelodiaTray` is a Rust struct (`ksni_backend.rs:14`), not a generated Slint global.
   - The counts have grown:
     - production Rust: 94 occurrences in 39 files
     - translations: 51 msgids; inflected lines tr 34, pl 19, hu 14, de 2, plus the compounds
       de `Melodia-Symbol`, hu `Melodia-ikon` and nl `Melodia-pictogram`
     - crate references: 4,114 in 1,088 files
   - Releases now come 3 to 16 days apart (v0.24.0 shipped after a 16-day gap).
9. **The issue's open attestation question, answered.** `gh attestation verify --repo` compares
   against the repo name recorded in the certificate when the attestation was signed. GitHub's
   manual says verification "cannot detect whether the repository or owner has since been
   renamed". Phase 8 checks which spelling verifies the old releases.

The rest of the issue holds:
- the six artwork columns
- the backup schemes and `adopt_legacy`
- the log basename
- the socket keyed on the data path
- `MELODIA_RESPAWN` on the detached restart
- the `MELODIA_RELAUNCH` property (since v0.20.0) and the kept `UpgradeCode`
- the `/usr/bin/melodia` restart path
- Discord's compiled app ID and its `melodia` asset key
- Last.fm sessions tied to the API key
- shipped clients following redirects and accepting any manifest URL (no custom `redirect` policy
  in `net/mod.rs`; `manifest.rs:33` is an unchecked `String`)
- the missing redirect for Pages project sites
- never reusing the old repo name

## Decisions

- **D1, app ID:** `io.github.kenansalar.Tunebirch`, with the repo renamed to `KenanSalar/Tunebirch`.
  Flathub works the repo URL out from the ID, and this needs no domain kept up forever.
- **D2, old export tags:** import reads `#MELODIA-*` only during the compat window, and #116
  removes it with the rest. After that, an old export still imports paths and titles but loses its
  hashes, cue-track links and station details. The rename release's notes ask anyone who keeps
  exports to re-export them.
- **No bridge release** (drops both of the issue's options). By finding 1, no shipped client can
  install an AppImage or tarball update, so none is bound by the `Melodia ` prefix. The updater fix
  ships in the rename release, and its smoke test expects `Tunebirch ` only.
- **The crates go last**, in their own pass with no behaviour change, as the issue argues.

## Branch and release

Every phase lands on `feat/app-rename`, and the branch goes into `main` as one PR. That PR is the
rename release, with Phase 8 around its tag.

- **AppImage and tarball installs** on v0.25.0 or older download the rename by hand once. Their
  installed updater can't swap anything in, and a separate bridge release would have needed the
  same manual download. In-app updates work from the rename release on.
- **RPM, DEB and MSI** update in-app straight to the rename.
- **The relative-path migration ships with the folder move**, not in a release of its own. The move
  only renames files and the migration only rewrites rows. Boot runs the move first, so neither
  depends on the other.
- **The crates pass stays in its own commits**, last, so the behavioural diff can still be
  reviewed apart from the import churn.

## Structure

Which file owns what:

| Owner | What it holds |
|---|---|
| `tunebirch-core/src/brand.rs` (new) | The one spelling of the display name, the lower-case slug and the app ID: a literal-returning macro for each (`brand_name!`, `brand_slug!`, `brand_app_id!`) for the `concat!` and `include_str!` sites, and the `NAME`, `SLUG` and `APP_ID` constants built from them. |
| `tunebirch-ui/ui/globals/brand.slint` (new) | `Brand.name`, an `in` property that `boot/ui_setup/chrome.rs` fills from `brand::NAME`. The window title, the nav-title fallback, the wordmark and About read it. |
| The root `Cargo.toml`'s `repository` | The repo URL. `about.rs`, `RELEASES_BASE`, the lrclib User-Agent and the Discord button read it through `env!("CARGO_PKG_REPOSITORY")`. |
| `tunebirch-core/src/config.rs` | `Paths::artwork_file`, the one resolver from a stored artwork path to a file, and its inverse `stored_artwork_path`. |
| `tunebirch-integrations/…/media_controls/smtc_display.rs` (new, Windows) | The window's own handle to SMTC's display updater, for the clear souvlaki has no call for. |
| `crates/tunebirch/src/boot/legacy_move/` (new, temporary) | The only place that knows the old folder, file names, socket prefix, backup schemes and env vars: `mod.rs` the sequence and its report, `inside.rs` the renames inside the old folder, `commit.rs` the folder rename or merge. Deleting it is #116. |
| `tunebirch-app/src/library/export_tag.rs` (new) | The export tags' one prefix, written `#TUNEBIRCH-` and read in either spelling; #116 drops the old one. |
| `single_instance::Instance` | A socket prefix and respawn variable, so the move claims the old app's pair; #116 folds it back into `claim`. |
| `updater/install/archive.rs` (new) | Getting the binary and `licenses/` out of a verified tarball. |
| `tunebirch-core/src/themes/tunebirch.rs` (new) | The Tunebirch theme's variants and accents. |

Duplication each phase collapses first:
- Phase 2 routes the name's literals through `brand`, among them the app ID in `main.rs` and the
  four paths `desktop_integration.rs` builds from it, and the repo URL's three spellings through
  `Cargo.toml`.
- Phase 3 deletes the root-relocation half of `scan/repair.rs`.
- Phase 3.5 moves `windows` into `[workspace.dependencies]`, a second member now naming it.
- Phase 4 deletes `backup.rs`'s `adopt_legacy` and both legacy schemes, because the move converts
  them.
- Phase 5 deletes the logo's recolouring: its colours, spelled in both `theme.slint` and
  `palette.rs`, and the tray's light-panel repaint along with the probes only that repaint reads.
- Phase 6 drops the deb's `name` key, which repeats the package name cargo-deb defaults to.

One file this plan touches is near the 800-line cap: `app-window.slint` at 754 lines, which Phase 2
left the same length and nothing later grows. The next largest is `cover_thumbs.rs`, which Phase 3
took from 554 to 562.

## Phases

### Phase 0: owner tasks (done)
- The trademark search is clean (Name checks).
- The redirect needs no rehearsal: `imsnif/what`, renamed to `imsnif/bandwhich` under the same
  owner, answers its old `/releases/latest/download/<asset>` with a 301 to the new name and then a
  200 (2026-12-15). Phase 8 step 2 checks the real repo.

### Phase 1: the updater installs AppImage and tarball updates (done)
- **Fix:**
  - `swap::inherit_target_mode` gives the staged file the target's permissions, flushed, just
    before `swap_in_place`. It stays outside it because two swap tests fail the second rename by
    leaving the staged file out.
  - The tarball keys get their own `InstallMethod::Tarball`. The archive is staged beside the
    target as `<target>.new.tar.gz`, which keeps `install_tests` (whose host resolves to the
    tarball key) out of the real cache folder.
  - Once the signature has been verified, `archive.rs` unpacks the binary to `<target>.new`, the
    file an AppImage swap renames in too, and then removes the archive.
  - It reads `LICENSE` and `licenses/` into memory and writes them beside the binary only after the
    smoke test passes (ADR 0006). A failed write is logged, not reported as a failed update.
  - It looks the binary up by name below any top folder, a literal that Phase 2 routes through
    `brand`.
  - `flate2 1.1.11` (already built, but undeclared) and `tar 0.4.47` without `xattr` become direct
    dependencies.
  - `uninstall-linux.sh` also removes the updater's `.new`, `.new.tar.gz` and `.old` files.
  - Added after the first hand check, and checked by the second:
    - `prune_stale_staging` gives the files staged beside the binary the cache folder's expiry,
      reaping `.new`, `.new.tar.gz` and their sidecars by name, and a failed unpack removes the
      `.new` it wrote. Until then a failure nobody retried left them there for good.
    - An install whose folder is sticky and writable by others, as `/tmp` is, is refused before
      anything is staged: another user could plant the staged names there and rewrite a planted
      archive between the signature check and the unpack.
- Docs: `.claude/rules/updater.md`, and its row in CLAUDE.md.
- **Hand check (passed 2026-12-15)**, against the live v0.25.0 release:
  - **Setup:**
    - A 0.24.99 release build with `--features slint/mcp`, packaged by `build-tarball.sh` and
      `build-appimage.sh`.
    - Both temporary edits (the version and Slint's debug info, below) were reverted, and
      `cargo update --workspace` put the lockfile back.
    - Each install ran under its own scratch `XDG_DATA_HOME`, `XDG_CACHE_HOME` and
      `XDG_CONFIG_HOME`, with `{"onboarding_version": 1}` seeded in `settings.json` to skip
      onboarding. The real data, launcher, metainfo, cache and autostart folders matched a snapshot
      taken before the first launch.
    - Driven through the MCP server: Settings → Updates → Check for Updates → Download & Install →
      Restart Now.
  - **Tarball** (installed with its `install-linux.sh`, with `licenses/GPL-3.0.txt` deleted first):
    - the log shows `smoke test passed: Melodia 0.25.0`
    - the swapped binary is `-rwxr-xr-x` and prints `Melodia 0.25.0`
    - no `.new`, `.new.tar.gz` or sidecar was left
    - `GPL-3.0.txt` came back, byte-identical to the archive's copy
    - Restart Now booted 0.25.0 and reaped `.old`
  - **AppImage:**
    - the log shows `smoke test passed: Melodia 0.25.0`
    - the swapped file is `-rwxr-xr-x` and exactly the size of the release's x86_64 AppImage
    - Restart Now booted 0.25.0 and reaped `.old`
- **Second hand check (passed 2026-12-15)**, same setup, for the two additions:
  - **Expiry beside the binary** (tarball install; `.new`, `.new.tar.gz`, both sidecars and an
    unrelated `Melodia.newer` backdated eight days): 30 s after launch the four staged names were
    gone and `Melodia.newer` stayed; in the cache folder an old file went and a fresh one stayed.
  - **Failed unpack** (the genuine v0.25.0 archive and its sidecar planted, so the download was
    skipped; a watcher renamed a copy truncated after the binary entry over it on the signature
    check's open): the log shows `unexpected EOF during skip`, and the folder watch shows
    `Melodia.new` created, written and deleted. The archive and sidecar stayed for a retry. It
    also showed the race was real: the check passed on the bytes it opened, and the unpack read
    the swapped ones.
  - **A normal update afterwards:** a fresh download, `smoke test passed: Melodia 0.25.0`, a
    deleted `LICENSE` back byte-identical, nothing staged left.
  - **Sticky folders** (mode 1777): the tarball binary and the AppImage were each refused with the
    folder message in the log and the generic toast, and nothing was written beside either.
  - **For the next hand check:**
    - A release build carries no Slint debug info (`melodia-ui/build.rs` turns it on for debug
      builds only), so the MCP tools see an empty tree. Force `debug_info` on for that build only.
    - Outside `cargo`, the MCP port comes from `SLINT_MCP_PORT=9315` on the launch.
    - On Fedora 45, `build-appimage.sh` needs `NO_STRIP=1`: linuxdeploy's bundled `strip` can't read
      `libxml2.so.16`'s `.relr.dyn` section.
    - An AppImage restart keeps the old image mounted until the app quits, because the old runtime
      waits on the PID that the `exec` keeps. That is harmless and predates this phase.
    - A toast can sit over Download & Install, and an MCP click there lands on the toast. Look for
      a new updater line in the log before reading the outcome.
- **On Windows (passed 2026-12-15)**, a `cargo mcp` run over a scratch data folder:
  - A `Melodia.exe.new` and its sidecar, both backdated eight days, were planted beside the dev
    exe. Both were still there after the boot prune, because the MSI key never prunes beside the
    binary.
  - `fmt`, `clippy --all-targets` and the suite with `--skip headless_scan` all pass on Windows.
    CI runs its Windows jobs only on a pull request, so this branch had never been built there.

### Phase 2: spell the name once; threads by role (no behaviour change) (done)
- **What changed:**
  - Every Rust literal that names the app goes through `brand`, `gnome.rs`'s class match included.
  - The four Slint literals read `Brand.name`.
  - The repo URL comes from the root `Cargo.toml`.
  - The five tray menu IDs lose their brand prefix: they never leave the process.
  - `MELODIA_BUTTON` becomes `GET_BUTTON`, and both tray backends share one `QUIT_LABEL`.
  - No production comment names the app any more.
- **Thread names**, per the issue's table: `bg-worker`, `rt-drop`, `ipc-accept`, `ipc-read`,
  `ipc-forward`, `parked-loop`, `discord-rpc`. `packaging.rs`'s 15-byte test still holds them.
- **Stays literal**, each moved by hand in the phase noted:
  - `@tr` strings and their translator note, because the inflected forms rule out interpolation
    (4a)
  - the `MELODIA_*` variable names (4a)
  - `crates/melodia/build.rs`, which doesn't link `melodia-core` (4c, 5a)
  - KWin's D-Bus path and interface: zbus validates the interface name while the macro expands
    (`zbus_macros-5.19.0/src/iface.rs:321-326`), so it can't be built from `brand` (4a)
  - the export tags (D2)
  - the legacy names in `backup.rs` and `desktop_integration.rs`, which name files older releases
    left behind
  - `MelodiaUpdater`, `MelodiaTray`, `SupportMelodia` and `MELODIA_REPO_ROOT` (Phase 6)
- **No test file changed**: the suite pins most of the renamed values and passed unchanged.
  - The hand check below covers the MPRIS names, the tray's, the socket and the window title.
  - Nothing pins these, so each was read against its old literal, and `RELEASES_BASE` against the
    root `Cargo.toml`:
    - `PIN_PLUGIN`, `RELEASES_BASE`, the helper path and the lrclib User-Agent
    - PipeWire's and device reservation's names, ListenBrainz's `media_player` and Discord's
      untagged-track fallback
    - the diagnostics header and the error texts
  - Phase 4 updates the tests the flip breaks.
- **Docs:** `CLAUDE.md`'s untranslated brand chip is now `Brand.name`.
- **Hand check (passed 2026-12-15)**, a `cargo mcp` build under scratch `XDG_DATA_HOME`,
  `XDG_CACHE_HOME` and `XDG_CONFIG_HOME`, seeded with `onboarding_version: 1` and
  `use_native_titlebar: false`:
  - **What the user sees:**
    - The titlebar wordmark and Settings → About read "Melodia".
    - KWin reports the caption "Melodia", and `com.github.kenansalar.melodia` as both the resource
      class and the desktop file.
    - The tray item's `Id` is `melodia` and its `Title` "Melodia", and its menu holds "Melodia" and
      "Quit Melodia". That Quit item quit the app cleanly.
    - The MPRIS bus name is `org.mpris.MediaPlayer2.melodia`, with `Identity` "Melodia".
  - **Internal names:** the data folder is `Melodia-dev` holding `melodia.db` and
    `logs/melodia_rCURRENT.log`, and the socket is `@melodia-<hash>.sock`. The log reads "Melodia
    starting" and "Melodia shutting down: …".
  - **Threads:**
    - `bg-worker` and `ipc-accept` at idle
    - `ipc-read` while a silent client held a connection open
    - `ipc-forward` in a second launch while the first was stopped
    - `discord-rpc` once Rich Presence was switched on
    - `rt-drop` lives only through quit, and `parked-loop` is Windows-only
  - **The page-title fallback** can't be reached at runtime: `MAX_NAV_INDEX` is 10, and boot folds
    4–7 onto 3. The generated `app-window.rs` shows its fallback reading `global_Brand.name`.
  - **Untouched:** nothing in the real `Melodia` and `Melodia-dev` folders, `~/.cache/Melodia`,
    the launcher, metainfo, icon and autostart folders was newer than a marker taken before launch.
  - **For the next hand check:**
    - KWin's `print()` reaches no log here. A script that `callDBus`es an unowned name, read with
      `busctl --user monitor`, gets a window's caption and class out.
    - strace isn't installed. A short-lived thread is caught by holding its wait open: a silent
      socket client for `ipc-read`, and `kill -STOP` on the first instance for `ipc-forward`.
- **On Windows (passed 2026-12-15)**, in the Phase 3 Windows runs below:
  - The titlebar, the window title and About read "Melodia", and the SMTC session is
    `Melodia.exe`'s.
  - The pipe is `\\.\pipe\melodia-<hash>.sock`, and the log is `logs\melodia_rCURRENT.log`,
    opening with "Melodia starting".
  - `GetThreadDescription` names `bg-worker` and `ipc-accept` at idle, and `parked-loop` while a
    titlebar drag holds Win32's modal loop.
  - A second launch over the same data folder exited 0 within a second and brought the first
    window to the foreground.

### Phase 3: artwork paths relative to the data folder (done)
- **Migration** `20261215000000_relative_artwork_paths.sql`:
  - It rewrites a value in any of the six `ARTWORK_COLUMNS` to `<store>/<file>`, with forward
    slashes, where the file sits directly in `artwork`, `artists` or `radio-logos`, whichever
    separator the value was written with. "Contains a store folder" would also have caught a
    store name higher up the path.
  - Anything else stays absolute, and `Paths::artwork_file` reads an absolute value as it is.
    The migration never needs to know the data folder.
- **Writers:** `store_image`, `cache_image_file`, `extract_and_cache_artwork`,
  `find_and_cache_artwork` and `compose_artwork` return the file they wrote, a `PathBuf`. The
  ingest memo's `exists()`, `logo_tile::store`'s `metadata` and the renormalize pass all read it as
  a file. Six producers turn it into the row's value through `stored_artwork_path`:
  - ingest (`metadata.rs`)
  - a tag edit's Replace (`tags.rs`)
  - the playlist mosaic (`compose_thumbnail`, which now takes `Paths`)
  - artist images
  - `logo_tile::store`
  - the renormalize pass
- **Readers** resolve only where they open, stat or hand out the file:
  - `CoverThumbs` holds the `Paths` and resolves its own keys on a decode and on a missing entry's
    re-check, so Slint and every prewarm list still hand it the stored value.
  - The grid tier is a `OnceLock` that boot fills through `install_tier` before any view is
    wired, a `LazyLock` having no `Paths` to build it with. `grid_prewarm::tier()` answers `None`
    until then, which its readers take as nothing to draw.
  - `ArtworkCache`'s two callers, the hero mosaic, the tag editor's preview and Material You's
    `exists()`. Material You's fixed inputs moved into a `Coordinator` struct, so `react` takes
    only the snapshot and the deck.
  - `artwork_is_present` and `classify_logo_answer`.
  - The MPRIS and SMTC cover URL: `init_media_controls` takes the `Paths` and hands back its
    handle in an `Arc`.
  - Repair's missing-file check, and the renormalize pass, which skips an absolute value.
- **Stays in the stored form:** row decoders, the undo restores, the logo answer copied onto a
  station, the `forget_paths` and `repoint_all` binds, every cache key and view-model comparison.
  Resolving any of these would write absolute paths back, or split one cover into two cache
  entries.
- **Deleted:** repair's relocation half (`MissingReferences`, `current_copy` and the re-point).
  `repoint_all` stays: the renormalize pass uses it.
- **Tests the change broke**, fixed here:
  - repair's two relocation cases went with that code
  - the writers' and tiers' fixtures take a `Paths`, rooted nowhere for an absolute fixture
  - `cover_generation.rs`'s constructor needle is now `CoverThumbs::new(`
- **Docs:** `.claude/rules/library-data.md` gains the stored-form bullet, and its globs gain
  `melodia-artwork/src/media/image/` and `config.rs`. `repair.rs`'s `//!` and the reason on
  `referenced_filenames` changed with it.
- **Dry run (2026-12-15)**, the migration's SQL on a `.backup` copy of `Melodia-dev/melodia.db`:
  - Every value in the six columns was rewritten and none stayed absolute: 50,902 tracks, 4,833
    albums, 528 artists, 5 playlists, 3 stations and 8 logo answers.
  - All 5,429 distinct values name a file that exists under `Melodia-dev`.
- **Hand check (passed 2026-12-15)**, two `cargo mcp` runs over a scratch copy of `Melodia-dev`
  under scratch `XDG_DATA_HOME`, `XDG_CACHE_HOME` and `XDG_CONFIG_HOME`, scrobbling, Discord,
  radio clicks and artist-image fetches off:
  - **First run, the copy under its own name:**
    - The boot backed the database up, migrated it and compacted it. No absolute value was left.
    - The restored playlist's custom mosaic and its rows' covers, the album grid, Album Detail's
      hero, the one artist photo among the first eight (the other seven have none in the
      database), all six playlist cards and the three saved stations' logos drew.
    - The logos drew from their stored files (dated 2026-10-09), not a refetch. The 29 logos
      Browse fetched were stored relative.
    - `mpris:artUrl` was `file://<data>/artwork/<file>`, a file that exists.
  - **Second run, the folder renamed to `Renamed-Data` and opened through `MELODIA_DATA_DIR`:**
    - Logos, mosaics and covers drew at once, and `mpris:artUrl` followed the new name.
    - With Material 3 and Material You on, a skip from Daydream to Descent moved the palette from
      periwinkle to sky blue.
  - **Both runs:**
    - Neither log has a warning, a missing-artwork line or a sweep retirement.
    - The boot scans reparsed nothing, and the 123 coverless tracks stayed the only empty rows.
    - Nothing under `Melodia-dev`, `Melodia`, `~/.cache/Melodia`, the launcher, metainfo or
      autostart folders was written.
  - **For the next hand check:**
    - Leave `scrobble_credentials.json` and `scrobble_queue.json` out of a scratch copy. Queued
      loves drain on reachability alone (`submit_loves`), so switching Last.fm off doesn't stop
      them: the first run sent one, which Last.fm refused ("Pro Required").
    - A tab or back click fades the page in, so the first screenshot after it is half drawn.
- **Re-run after the native-separator fix (passed 2026-12-15)**: the same two runs, scrobble files
  left out, Material You on from the start and audio on a null sink:
  - Every view the first runs checked drew again, plus Favorites' and Recently Played's heroes,
    Album Detail's hero, Artist Detail's photo and album strip, and Now Playing.
  - `mpris:artUrl` followed each skip and the renamed folder, and no absolute value was left,
    the logos Browse fetched included.
  - Chillstep's card draws the placeholder: its row is `custom_thumbnail` with a NULL path in
    `Melodia-dev` itself.
- **Windows dry run (2026-12-15)**, the migration's `SELECT` on the real, unmigrated databases
  opened `immutable=1`:
  - Every value in the six columns was backslashed under `C:\Users\…\AppData\Roaming\`, and every
    one would be rewritten.
    - `Melodia`: 402 tracks, 79 albums, 94 artists, 1 playlist, 3 stations and 45 logo answers.
    - `Melodia-dev`: 50,902 tracks, 4,831 albums, 567 artists, 1 playlist, 5 stations and 36
      logo answers.
  - All 320 and all 5,562 distinct `<store>/<file>` values name a file that exists.
- **Windows hand check (passed 2026-12-15)**, `cargo mcp` over a scratch copy of
  `%APPDATA%\Melodia-dev` opened through `MELODIA_DATA_DIR`, with Verbose Logging on and the
  volume at 0:
  - **First run:**
    - The boot backed the database up, migrated it and compacted it. Afterwards no value in the
      six columns held a `\`, a drive prefix or anything outside the three stores.
    - These drew: the playlist mosaic and its row covers, the album grid, Album Detail's hero,
      Artist Detail's photo and strip, Favorites' and Recently Played's heroes, the saved
      stations' logos, a station's detail hero and Now Playing.
  - **The flyout**, read with `GlobalSystemMediaTransportControlsSessionManager`:
    - After each skip, the title and artist were the new track's.
    - The thumbnail's byte count equalled the stored cover's: 37,370 for Avalanche and 29,288
      for Beyond. A station's logo matched too, at 108,203.
    - No `Failed to set media metadata` line was logged, even at debug level.
  - **Two fixes in `souvlaki_backend.rs`**, both for bugs older than the branch:
    - A cover SMTC can't open left the flyout on the previous track, because souvlaki opens the
      cover before it commits anything. `publish_metadata` now logs a warning and publishes
      without the cover. With Blue Loop's cover hidden, the title moved and the log read
      `Media panel refused the cover, … (0x80070002)`.
    - SMTC keeps any field an update leaves out, so a station showed the last track's artist and
      album. `panel_text` writes them empty on Windows: Avalanche followed by 2MFM left both
      blank.
  - **The logo cache** pruned 36 answers past its bounds, and the sweep retired their files. The
    14 files left in `radio-logos` are exactly the 14 the database still names.
  - **Second run, the folder renamed to `renamed`:** covers, the mosaic, the logos and the flyout's
    thumbnail all followed at once, with no warning in the log.
  - **For the next hand check:**
    - Windows PowerShell 5.1 can't hand an SMTC thumbnail's stream to .NET. A reader built with
      the .NET Framework's `csc.exe`, referencing the SDK's `UnionMetadata\…\Windows.winmd`, can.
    - `sqlite3.exe` ends each line with `\r`: strip it before testing a path, or every file reads
      as missing.

### Phase 3.5: the Windows media card clears once nothing plays (done)
- **What you see:** stop a station, or have one fail to open, and the app reads "No track
  playing" while Windows' media card keeps the station's name and logo. The card's Play then
  starts the queue under the station, not the station it shows.
- **Confirmed on Windows (2026-12-15)**, `cargo mcp` over a scratch copy of `Melodia-dev`:
  - 2MFM playing: the session read `2MFM`, Playing, with a 108,203-byte thumbnail.
  - After a Stop sent through the session, the bar read "No track playing". The session still
    read `2MFM` with the same thumbnail, now Stopped, and Quick Settings' media card showed both.
    Nothing was logged at debug.
  - Play on that card started Chains, the queue's current track.
- **Cause:** with no source, `sync` publishes `MediaMetadata::default()`
  (`souvlaki_backend.rs:198`). souvlaki's Windows `set_metadata` sets only the fields that are
  `Some`, and a thumbnail only for a cover, before it commits (`platform/windows/mod.rs:181-221`).
  It has no call that clears.
- **Windows only**, read from source; neither platform was run here:
  - macOS: souvlaki builds a fresh `nowPlayingInfo` per update and carries the old artwork only
    into one with a cover of its own (`platform/macos/mod.rs:160-191`).
  - Linux: MPRIS builds `Metadata` from what `Published` holds, which is `None` once nothing plays,
    leaving only `mpris:trackid` (`interface.rs:138-144`, `published.rs:125-127`).
- **The source goes empty** (`now_playing.rs:41-69`) when:
  - a station stops (`build_stop_actions`, `transport.rs:83-91`): a held press on play in the bar
    or the mini player, or a media panel's Stop
  - a station fails to open (`build_station_failed_actions`, `station.rs:76-83`)
  - briefly, while a queued track's record is fetched (`await_record`, `transport.rs:157-170`).
    That clear lasts until the track publishes, as it already does on macOS and Linux.
  - A stopped track stays seated, so its card staying up is by design.
- **Probe (2026-12-15)**, a C# program driving its own window's SMTC and reading it back through
  the session manager:
  - The update souvlaki sends for nothing playing: every field and the thumbnail stayed.
  - Empty strings: the text cleared and the thumbnail stayed.
  - `ClearAll()`: everything cleared, and the type fell to `Unknown`. Reading `MusicProperties`
    after that threw "The media type has not been initialized".
  - `ClearAll()`, `Type = Music`, `Update()`: everything cleared, and the next publish showed its
    title and artist.
  - A second `GetForWindow` handle's `ClearAll()` cleared what the first one had published.
  - `IsEnabled = false`: the session left the manager's list.
- **Fix:** on Windows, every update that names no cover goes over a cleared card. The window's own
  SMTC handle runs `DisplayUpdater.ClearAll()`, then `Type = Music`, then `Update()`, and
  souvlaki's update follows. That covers the empty update for nothing playing, a coverless track,
  and the retry after a refused cover. macOS keeps souvlaki's update alone.
  - souvlaki's update still runs after the clear: it sets its timeline's end to zero
    (`mod.rs:208-218`), and every `set_playback` re-sends that timeline. The order is safe because
    the two handles drive one card: after our clear, souvlaki's next update didn't bring the
    cleared logo back.
  - The type restore is load-bearing: souvlaki reads `MusicProperties` first in every
    `set_metadata` (`mod.rs:182`) and sets the type only in `attach` (`mod.rs:88`), so without it
    no later track would publish.
  - The handle comes from `ISystemMediaTransportControlsInterop::GetForWindow` on the HWND
    `attach_smtc` already receives, the call souvlaki makes itself (`mod.rs:61`).
  - Found during the hand check, and older than the branch: a coverless track straight after a
    covered one kept the previous cover (Bloom after Avalanche read 37,370 bytes, Avalanche's).
    The same rule fixes it.
- **Rejected:**
  - Empty strings through souvlaki leave the logo up.
  - souvlaki's `detach()` hides the card but drops its button handler (`mod.rs:146-152`). The
    `attach()` that restores it adds a position handler whose token souvlaki never keeps
    (`mod.rs:128-140`), so every stop would add one more.
  - `IsEnabled = false` through our handle takes the session off the list, and with it the card
    whose Play hands back the queue.
  - Waiting on souvlaki: making an all-`None` update clear on Windows, as it already does on macOS,
    would retire this handle and `panel_text`. Worth reporting upstream.
- **Structure:**
  - `media_controls/smtc_display.rs` (new, Windows only) holds the display updater and `clear()`.
    The `GetForWindow` call is its one `unsafe` block, with its `SAFETY:` note.
  - In `souvlaki_backend.rs`, a `Panel` holds souvlaki's controls and, on Windows, the display,
    so `MediaControlsInner` holds one `Option<Panel>`. `attach_smtc` builds both from one HWND,
    ours first, since unwinding it costs nothing; a failure of either leaves the handle inert.
    `Panel::set_metadata` carries the rule, and `publish` and `sync`'s empty branch go through it.
  - `windows` moves into `[workspace.dependencies]` at 0.62.2, the release souvlaki, `wasapi` and
    cpal resolve (0.62.2 is the newest 0.62.x). Each member names its own features; this one takes
    a subset of souvlaki's (`Media`, `Win32_Foundation`, `Win32_System_WinRT`), so no new code is
    built.
- **Docs:** `.claude/rules/unsafe-rust.md`'s table gains the site, its four counts are
  re-derived, and its stored-`HWND` example and `windows` sites follow. `Panel::publish`'s doc
  names souvlaki, not SMTC, as what opens the cover (`mod.rs:193-206`, ahead of the commit at
  `:219`).
- **Hand check (passed 2026-12-15)**, `cargo mcp` over a scratch copy of `%APPDATA%\Melodia-dev`
  (backups and logs left out) through `MELODIA_DATA_DIR`, with Verbose Logging on, volume 0, and
  update checks, radio clicks and artist images off. Stop, Play and Next went through the session,
  and the session was read with the C# reader from Phase 3's notes, now also printing the timeline:
  - **A stopped 2MFM:** no title, artist, album or thumbnail, Stopped, type Music, end 0, and the
    bar read "No track playing".
  - **Quick Settings' card**, playing: "Unknown app", 2MFM and its logo. Stopped: no logo, a Play
    button, and in the title row the dev exe's path, which the shell writes when the title is
    empty. Phase 4's MSI check found the installed build's row showing its Start menu ID, and its
    fix titles nothing playing with the app's name.
  - **Play on the blank card** started the queue's track and the card showed it: Chains with its
    64,149-byte cover on the first run, the coverless Bloom on the second.
  - **Next**, Avalanche to Beyond: each with title, artist, album, end and cover (37,370 and
    29,288 bytes). **2MFM after Beyond:** its 108,203-byte logo, artist and album empty, end 0.
  - **A coverless track** (Bloom) after the blank card and straight after Avalanche: no
    thumbnail. Without the rule, the second kept Avalanche's 37,370 bytes.
  - **Blue Loop with its cover file hidden**, after Avalanche: its own title, artist and album with
    no thumbnail, and `Media panel refused the cover, published without it: The system cannot
    find the file specified. (0x80070002)`. Repair then re-extracted the file byte-identical.
  - Neither run logged `Failed to set media metadata`, `Failed to clear media metadata` or
    `Failed to set media playback status`.
  - **For the next hand check:**
    - A second launch given file paths, under the same `MELODIA_DATA_DIR`, replaces the queue
      and plays it (`open_files`): one exact track with no clicking.
    - Quick Settings' card shows the playing session first, so close any other player before
      reading it.
    - The reader builds with the .NET Framework's `csc.exe` against `Windows.winmd`,
      `System.Runtime.WindowsRuntime.dll` and the v4.8 facades `System.Runtime`,
      `System.Threading.Tasks` and `System.IO`. Quick Settings opens with Win+A and is captured
      under `powershell.exe`, where `System.Drawing` loads.

### Phase 4: the rename release (done)
**Two rounds**, landing together in the one PR:
- **Round 1 (built):** 4a and 4b, plus two slices of 4c.
  - The `[[bin]]` name and `build.rs`'s `APP_NAME`, because the log filter matches the binary's
    target, and that target is the `[[bin]]` name.
  - The `.desktop` and metainfo files with `desktop_integration`'s legacy list, because
    `desktop_integration.rs` runs `include_str!` on both by app ID.
  - 4a and 4b land together: a first `cargo mcp` on the flip alone would make an empty
    `Tunebirch-dev`, which the guard then refuses to move into.
- **Round 2 (built):** the rest of 4c, then 4d's prose:
  - the packaging scripts, the deb assets, `release-build.yml`'s `BINARY` and globs, and WiX
  - the polkit policy and helper (`swap.rs`'s `HELPER` flipped through brand)
  - `MELODIA_RELAUNCH` and `MELODIA_INSTALL_DIR`, each moving with the WiX or install script that
    reads it
  - **Beyond the 4c and 4d lists:**
    - `build-latest-json.py` reads its download URL from the root `Cargo.toml`'s `repository`,
      the line `RELEASES_BASE` reads, so the two URLs a client follows can't drift apart. It
      scrapes the line as `build-env.sh` does, keeping the script's Python 3.8 floor, since
      `tomllib` needs 3.11.
    - `install-linux.sh` also removes the pre-rename launcher, icon and per-user metainfo, so no
      second launcher sits there until the first boot. `uninstall-linux.sh` removes them too,
      along with `~/.local/bin/tunebirch` and, when it is a link, `~/.local/bin/melodia`.
    - **A fix to the uninstaller:** its `remove` tested `-e`, which follows a link. The command
      link dangles once the binary is gone, so the link was never removed. Reproduced against
      HEAD's script.
    - The crates' `description` fields say Tunebirch. Nothing reads them, and the crate names
      wait for Phase 6.
    - **A fix to the move, found by the hand check below:**
      - `single_instance::Claim` gains `Held`, for a live copy that holds the name but takes no
        launch: its forward fails, or a restart's wait runs out. Both cases returned `Unenforced`
        before, against that variant's own doc.
      - `main()` boots on `Held` as on `Unenforced`.
      - The move leaves the old folder alone and exits on `Held`, as it does when a running copy
        takes the launch: the holder still has the folder open, perhaps as an older version than
        this build's migrations. Running from the old folder was weighed and dropped, since it
        would migrate the database under that copy.

**4a. Identity**
- `brand.rs`'s three macros become `Tunebirch`, `tunebirch` and `io.github.kenansalar.Tunebirch`.
  The root `Cargo.toml`'s `repository` becomes `https://github.com/KenanSalar/Tunebirch`.
- **Follows with no further edit:**
  - `--version` prints `Tunebirch <ver>`, and the smoke test expects that prefix
  - the log filter's binary target
  - every data, cache, log, backup, socket, probe and staged file name below
  - the MPRIS bus name and identity, the tray ID and texts, souvlaki, PipeWire and device
    reservation
  - Discord's name and asset key, and ListenBrainz
  - both User-Agents, the "Get" button, `RELEASES_BASE` and About's link
  - the KWin plugin names, the helper path and `PACKAGED_EXEC`
- **By hand:**
  - `cli_contract.rs` and the CLAUDE.md `--version` line
  - KWin's D-Bus path and interface in `kwin.rs`
  - the test files' own mentions: comments, fixtures such as `crash_report_tests.rs`'s thread
    name, and test function names
- Discord asks for the asset key `tunebirch`; the art goes up under both keys.
- **The data folders** (`config.rs:37,41`, both resolved under `dirs::data_dir()`):

  | build | today | after |
  |---|---|---|
  | installed, Linux | `~/.local/share/Melodia` | `~/.local/share/Tunebirch` |
  | installed, Windows | `%APPDATA%\Melodia` | `%APPDATA%\Tunebirch` |
  | installed, macOS (never released) | `~/Library/Application Support/Melodia` | `…/Tunebirch` |
  | dev (`utils/exe.rs:35-46`) | the same parents, `Melodia-dev` | `Tunebirch-dev` |
- **The update cache** (`staging::staging_root`): `<cache>/Melodia/update-staging` becomes
  `<cache>/Tunebirch/update-staging`. That is `~/.cache` on Linux and `%LOCALAPPDATA%` on Windows.
- **Names inside the data folder:**
  - the database `melodia.db` with its `-wal` and `-shm` becomes `tunebirch.db` (`config.rs:78`)
  - the backups `melodia-v<ver>.db` become `tunebirch-v<ver>.db` (`backup.rs:30`)
  - the logs `melodia_r*.log` become `tunebirch_r*.log` (`logging.rs:123`)
- **Other internal names:** the socket `tunebirch-<hash>.sock`, the write probe, the staged file
  names, and the diagnostics and playlist zip names.
- `TUNEBIRCH_*` replaces every `MELODIA_*` except `MELODIA_REPO_ROOT`, CI's env included. The move
  is the only fallback (see 4b).
- Export tags are written as `#TUNEBIRCH-*`. Both parsers (`m3u.rs` and the stations file) also
  read `#MELODIA-*` until #116, per D2.
- Translations: `scripts/update-translations.py`, then each inflected string and compound rewritten
  by hand, and every catalog finished. Where the name took an ending, the new line puts it beside
  the language's word for app or player, which takes the ending instead (pl `aplikacji Tunebirch`),
  so no line has to guess how the name declines.

**4b. The move** (one call, in `main()` ahead of the folders' creation)
- `--logs` stops creating folders.
- **It moves whichever folder the running build uses:** `Melodia` to `Tunebirch` for an installed
  build, and `Melodia-dev` to `Tunebirch-dev` for a dev build, decided by the same
  `is_dev_build()` that `config.rs` asks. A dev build that skipped the move would start on an empty
  `Tunebirch-dev`.
- Order, everything inside the old folder first:
  1. `melodia.db`, `melodia.db-wal` and `melodia.db-shm` to `tunebirch.db*`, as a set: the sidecars
     first, so the database never opens under a name its `-wal` doesn't share. A failure puts the
     set back and runs the session from the old folder under the old name; a failure to put it
     back stops the boot, and the next one finishes the set.
  2. the backups in all three schemes to `tunebirch-v<ver>.db`, each version parsed out of the name,
     never matched by prefix
  3. `melodia_r*.log` to `tunebirch_r*.log`, best effort: a log that won't move keeps its name and
     is reported
  4. a tarball install's `Melodia` binary to `Tunebirch`, or dropped under either name where the new
     folder has its own, and the updater's `Melodia.old`, `Melodia.new` and `Melodia.new.tar.gz`,
     with both `.meta.json` sidecars, removed by name: once renamed, the updater only reaps
     `Tunebirch.*` names
  5. the folder itself, which is the commit point. Where a tarball install already made the new
     folder, each entry moves into it instead, and a failure moves back what went.
  6. the `~/.local/bin/melodia` symlink, repointed if it points at the old binary. Every later boot
     of the window that finds no old folder tries again, so a boot cut short before it still gets
     there.
- **The old update cache is swept on every boot of the window**, not once with the move:
  - `<cache>/Melodia/update-staging` best effort, then `<cache>/Melodia` if that leaves it empty.
  - Not on a launch that a running copy takes: a running v0.25 may be downloading into it.
  - On Windows the in-app MSI relaunches the new build while msiexec is still writing its `/l*v`
    log there. v0.25.0's own log has `RelaunchMelodia` start at 09:34:31, and logging stopped at
    09:34:32.365.
  - A one-shot removal would leave the old MSI and its log behind for good, since the new pruner
    knows only `<cache>/Tunebirch`.
- Guards:
  - The app's own socket on the old folder is claimed first. A session deferred there takes the
    launch, and a respawn waits for it to quit before anything moves.
  - The old socket is held: forward and exit. A respawn waits, honouring the old `MELODIA_RESPAWN`.
  - The new folder exists: stop and log if anything the move would put there is already there.
    - A tarball user who installs the rename release by hand runs its `install-linux.sh` first,
      which creates `$DATA_HOME/Tunebirch`. Its binary, `LICENSE` and `licenses/` never collide:
      the move drops the old copies rather than landing them (step 4), and puts the data in beside
      them.
    - A folder a session already used collides on its store folders.
    - This replaced "holds only the tarball files", which an interrupted merge would fail: what it
      already moved has left the old folder, so it collides with nothing.
    - A step that defers after an interrupted merge stops the boot instead, part of the library
      having left the old folder. The next boot finishes the merge.
      - The test is whether the new folder holds anything besides the tarball files and the
        updater's staged `Tunebirch.*` ones. A folder that can't be read counts as not.
      - The guard's own read failing takes the same test. An interrupted merge and a used folder
        look alike from there, so a used `Tunebirch` beside an unreadable old folder stops the
        boot rather than booting on it.
  - **Windows refuses the folder rename (step 5) while any file inside is open.** A scratchpad
    probe on 2026-12-15 confirmed it, with delete sharing and for a file in a subfolder too.
    - Retry briefly. If Windows still refuses, run the session from the old folder, whose files
      already carry the new names, and move on the next boot.
    - Nothing may create the new folder while the old one exists. Otherwise the guard above
      refuses every later move, and the library comes up empty.
  - `TUNEBIRCH_DATA_DIR` is set: skip the move. The old `MELODIA_DATA_DIR` is logged when present.
- `backup.rs` drops `adopt_legacy` and its legacy paragraph. `legacy_move`'s `//!` names #116,
  which carries the date the window closes once the release sets it (Phase 8, step 10).
- **Pins round 1 removed, restored in Phase 7:**
  - `backup_tests.rs`'s `legacy_backups_are_adopted_and_then_pruned` went with `adopt_legacy`
    (`git log -S legacy_backups_are_adopted` finds it).
  - The export parsers' fixtures were flipped to `#TUNEBIRCH-`, so nothing read an old
    `#MELODIA-` export (D2).
- **Hand check, Linux (passed 2026-12-16).**
  - **The real dev move:** the first `cargo mcp` moved `Melodia-dev` to `Tunebirch-dev`, then
    backed up, migrated (Phase 3's migration, first time on this database) and compacted it.
    - The counts matched before and after: 51,025 tracks, 4,847 albums, 3,142 artists, 6
      playlists, 3 stations and 229 ratings. No absolute artwork path was left.
    - Covers, the mosaic and the queue drew.
    - About read Tunebirch, in Polish as "Wesprzyj aplikację Tunebirch".
    - MPRIS `Identity`, the tray's `Id` and `Title`, KWin's caption, class and desktop file all
      carried the new names. The tray's "Quit Tunebirch" quit cleanly.
    - `kwin_keep_above.js` was regenerated for the new D-Bus path.
  - **Fixtures, under scratch `HOME` and `XDG_*`, with a real uncheckpointed `-wal` row:**
    - A full normal move: the row survived. All three backup schemes were converted, a kept
      version's copy was dropped, the `.tmp` and both decoys were handled, logs were renamed,
      and the tarball binary and its staged files followed. `~/.local/bin/melodia` was repointed.
    - Each interrupted state finished on the next boot: a half-renamed database set, renamed
      files in an unmoved folder, and a half-done merge.
    - A merge into a tarball install kept the new binary and licences.
    - A used `Tunebirch-dev` was refused with the old folder untouched.
    - `TUNEBIRCH_DATA_DIR` skipped the move and logged a set `MELODIA_DATA_DIR`.
    - `--logs` created nothing.
  - **The release build:**
    - The installed move worked.
    - `<cache>/Melodia` was swept.
    - The three old launcher names, `melodia.svg` and the old metainfo were removed, and the new
      ones were written with `Exec=` at the binary.
    - With v0.25.0 running on the same folder, the new build forwarded and exited 0 in 52 ms,
      creating nothing.
  - The halt after a failed put-back and a respawn timing out on the old socket were run in round
    2's hand check (4c).
- **Fixed after the Linux hand check, from a review of the round:**
  - A binary renamed in the old folder by a boot cut short before the folder moved is dropped when
    a tarball install's folder appears meanwhile, rather than failing every later merge.
  - The own-socket claim, the stop after an interrupted merge, the cache sweep skipped on a
    forwarding launch, and the repoint retried (all in 4b above).
- **Their hand check (passed 2026-12-16)**, a release build copied out of `target/`:
  - **Setup:**
    - Each scenario starts from a copy of a real v0.25.0 folder, made by `/usr/bin/melodia`, its
      `-wal` uncheckpointed. It runs under a scratch `HOME` and `XDG_*`, a private D-Bus session,
      and an `~/.asoundrc` that makes ALSA's default a `null` sink.
    - A launch with no display exits after the move and the boot's data work, once winit finds no
      display. A launch that has to stay up runs under `kwin_wayland --virtual`.
  - **Leftover binary:** an old folder holding `Tunebirch`, merged into a tarball folder. The old
    folder went, the install's binary stayed, and the database and settings moved.
  - **Deferred session:**
    - Forced with the data folder's parent read-only. The first launch deferred onto the old folder.
    - A second launch with a track exited 0 in 0.69 s, and a decoy `melodia_r*.log` kept its name,
      so no move step ran. The session loaded the track 0.12 s later.
    - A respawn child left a second decoy alone while the session lived. Once the session was
      stopped, it renamed the decoy and deferred.
  - **Interrupted merge:** a tarball folder already holding `artwork`, with a read-only `lyrics`
    folder forcing the merge's put-back. The boot stopped with the move's error. The new folder's
    listing was unchanged, and nothing was recreated in the old folder. With `lyrics` writable
    again, the next boot finished the merge.
  - **Update cache:** with v0.25.0 up and a file in `<cache>/Melodia/update-staging`, a launch
    exited 0 and the file stayed. Once v0.25.0 was stopped, the next boot moved the folder and
    swept `<cache>/Melodia`.
  - **Command link:** a `~/.local/bin/melodia` link left on the old binary after the move was
    repointed by the next boot.
- **Hand check, Windows (passed 2026-12-17)**, the branch's first build there:
  - **Gates:** fmt, clippy and the workspace's tests pass on Windows.
  - **The real dev move:** the first `cargo mcp` moved `Melodia-dev` to `Tunebirch-dev`, then
    backed up, migrated and compacted it. It was Phase 3's migration's first run on Windows rows,
    and it rewrote every backslashed artwork path.
    - The counts matched: 51,012 tracks, 4,842 albums, 3,140 artists, 26 playlist items, 5
      stations and 211 ratings. No artwork path was left absolute or missing.
    - Covers, the mosaic and the queue drew, and About read Tunebirch, in Polish as "Wesprzyj
      aplikację Tunebirch". The session logged no warning.
  - **The installed move**, a release build copied out of `target\` and run on the real
    `%APPDATA%\Melodia` of an installed v0.25.0, restored from a backup before each scenario.
    `dirs` resolves AppData through `SHGetKnownFolderPath`, so no variable redirects that root.
    The folder held no scrobbling login; Linux's checks carried one.
    - **v0.25.0 running:** a launch exited 0 in 99 ms, creating nothing. A `.cue` path passed to it
      reached v0.25.0's log, so the claim came back `Secondary`.
    - **v0.25.0 suspended** (`NtSuspendProcess`): a launch exited 0 at 2.1 s, the forward's wait,
      with nothing touched. The forward landed once v0.25.0 resumed.
    - **The old app's respawn** (`MELODIA_RESPAWN=1`): with v0.25.0 left running, the child exited
      0 at 5.2 s with nothing touched. Killed at 1.1 s, v0.25.0 freed the name, and the child moved
      the folder, its unclean shutdown's `-wal` included.
    - **A full move:** a committed playlist left in an uncheckpointed `-wal`, both loose backup
      schemes, a `.tmp` and two decoys. The row survived, the backups were converted (retention
      then retired them), the `.tmp` went, and the decoys stayed. The logs were renamed and
      `%LOCALAPPDATA%\Melodia` swept. Counts, covers and station logos held, and a second boot
      found nothing to move.
    - **A refused folder rename:** a log held open with read-write sharing and no delete sharing,
      as an editor holds one.
      - The rename was refused after its retries (`Access is denied`). The held log kept its name
        with a warning, and the session ran from the old folder on `tunebirch.db`.
      - `%APPDATA%\Tunebirch` never appeared, polled every 100 ms through the session, three page
        visits and the quit.
      - With the log released, the next boot moved the folder and renamed the log.
    - **A half-renamed database set** (`melodia.db`, `melodia.db-shm`, `tunebirch.db-wal`): the
      boot finished the set and the move, the `-wal` row included.

**4c. Packaging and CI**
- `[[bin]] name = "Tunebirch"`; `build.rs` ProductName and FileDescription (round 1).
- **RPM:**
  - `Name: tunebirch`, `Obsoletes: melodia < <rename ver>`,
    `Provides: melodia = %{version}-%{release}`.
  - A `/usr/bin/melodia` symlink for the window.
  - The helper becomes `/usr/libexec/tunebirch-update-helper`, in all four of its spellings.
  - The policy action becomes `io.github.kenansalar.Tunebirch.update`.
- **DEB:** `Conflicts`, `Replaces` and `Provides: melodia`, with the same symlink.
- **WiX:**
  - The same `UpgradeCode`.
  - New product name, folder, exe, `HKLM\Software\Tunebirch`, Capabilities,
    RegisteredApplications, `Applications\Tunebirch.exe` and both ProgIds.
  - **That resets every file default set to the app.**
    - `UserChoice` is hash-protected, and it names a ProgId the upgrade removes. This machine's
      `.mp3` is one such default.
    - The reset is taken in this release rather than at #116, which would only move it. The
      release notes say so (Phase 8), and `crates/melodia/Cargo.toml`'s `[[bin]]` comment changes
      with it.
  - Relaunch on `TUNEBIRCH_RELAUNCH OR MELODIA_RELAUNCH`, both `Property` elements
    `Secure="yes"`: the elevated half sees no public property without it.
  - A `RestartResource` for both exe names.
  - `MSIRMSHUTDOWN=1`, so the Restart Manager ends a copy close to tray keeps from closing in an
    install its own updater didn't start (`main.wxs` argues it; the MSI checks below show it).
- **AppImage and tarball:** new file and folder names; `install-linux.sh` and `uninstall-linux.sh`
  install into `$DATA_HOME/Tunebirch`.
- **Desktop files:**
  - The `.desktop` and metainfo files are renamed to the new ID (round 1), and the policy file
    (round 2, with the helper).
  - The metainfo gets the new `<id>`, developer id, launchable and URLs, plus `<provides>` and
    `<replaces>` naming the old ID (round 1).
  - `desktop_integration`'s legacy list gains the old `.desktop`, `melodia.svg` and the old
    metainfo (round 1).
- **Release tooling:**
  - The URL in `build-latest-json.py:261-264`.
  - The `melodia-*` globs and `BINARY` in `release-build.yml`. Rename the globs in one commit: the
    attest step quietly does nothing when a glob matches no files (`:159`).
  - The release title in `release-publish.yml:60`.
  - **The x86_64 glibc floor (decided 2026-12-17):** the four x86_64 Linux slots build on
    `ubuntu-24.04` (`release.yml`), as the aarch64 slots do on `ubuntu-24.04-arm`.
    - **Why:** `ubuntu-latest` names `ubuntu-26.04` now, and v0.25.0's x86_64 slots built
      there. Read from each release's RPM requirements on 2026-12-17:
      - The x86_64 builds needed glibc 2.39 up to v0.23.0 (2026-11-09), and 2.43 from v0.24.0
        (2026-11-25). v0.25.0's aarch64 RPM still needs 2.39.
      - Ubuntu 24.04 ships glibc 2.39 and Debian 13 ships 2.41, checked in their containers.
        Neither runs an x86_64 build since v0.24.0, and v0.25.0's deb needs `libc6 (>= 2.43)`.
      - A user there on v0.23.0 or older can't take a later release in-app, because dnf or apt
        refuses the dependency. A downloaded AppImage or tarball doesn't run.
    - **Why not a floor that follows the runner:** glibc keeps every old symbol version, so a
      2.39 build runs on every later glibc. Only GitHub retiring the label forces a change, and
      its brownouts fail the slot at a tag, before any draft is published.
      - Linking against a chosen glibc on any runner (cargo-zigbuild's `.2.39` target suffix)
        and building inside a container image were weighed and dropped. Either one adds a
        toolchain or a container to a release path no PR runs.
    - **The build cache can't undo it:** rust-cache's key names no image, but a tag can't
      restore another tag's caches. `gh cache list` holds release caches only under
      `refs/tags/v0.25.0`, and that run's x86_64 RPM slot logged `No cache found.`
    - **Checked before the tag (passed 2026-12-17)**, in an `ubuntu:24.04` container with the
      system packages `linux-system-deps` installs, the pinned toolchain and cargo-deb 3.7.0:
      - The slot's own commands built the branch for `x86_64-unknown-linux-gnu`, then the deb
        and, through `build-rpm.sh`, the RPM.
      - The binary's highest symbol version is `GLIBC_2.39`, the deb asks for
        `libc6 (>= 2.39)`, and the RPM's highest `GLIBC_` requirement is 2.39.
      - The deb installed in `ubuntu:24.04` (glibc 2.39) and `debian:trixie` (2.41), and both
        `/usr/bin/tunebirch` and the `/usr/bin/melodia` link printed `Tunebirch 0.25.0`.
    - Checked again on the rename release's draft (Phase 8, step 12), since CI builds the
      artifacts that ship.
- **Round 2's Linux checks (passed 2026-12-17):**
  - **Static:**
    - `shellcheck -x` is clean on the four scripts and the helper.
    - `appstreamcli validate --no-net` and `desktop-file-validate` pass.
    - `xmllint` parses the policy and `main.wxs`.
  - **Builds:** a release build, then each Linux slot's own command line from
    `release-build.yml`. The AppImage needed `NO_STRIP=1` on Fedora 45, and the RPM was built
    under a scratch `HOME`.
    - The RPM lists `/usr/bin/melodia -> tunebirch`, `Provides: melodia = …` and
      `Obsoletes: melodia < 0.26.0`. The deb lists the same link with
      `Conflicts/Replaces/Provides: melodia`, and `/usr/share/doc/tunebirch/copyright`.
    - The extracted AppImage holds `usr/bin/tunebirch`, `tunebirch.svg` and the new desktop and
      metainfo, and prints `Tunebirch 0.25.0`.
    - `build-latest-json.py` classified all four files. Every URL is under
      `KenanSalar/Tunebirch/releases/latest/download/`.
    - A local cargo-deb finds no `dpkg-shlibdeps` on Fedora, so that deb has no `$auto`
      dependencies. CI's Ubuntu runner has it.
  - **Upgrades from v0.25.0's own packages**, in containers, with only `--version` run:
    - **Fedora 45:** v0.25.0's `/usr/libexec/melodia-update-helper rpm <tunebirch rpm>`, which
      the old updater runs under pkexec, had dnf5 replace `melodia` with `tunebirch`.
      `/usr/bin/melodia` is a link that prints `Tunebirch 0.25.0`, and no other file named
      melodia was left. `dnf install` over v0.25.0 did the same, and `dnf remove tunebirch` left
      nothing.
    - **Ubuntu 26.04:** the same through the old helper's `deb` path. apt removed `melodia`,
      `/usr/bin/melodia` prints `Tunebirch 0.25.0`, and `apt purge tunebirch` left nothing.
    - Debian trixie couldn't host this check: v0.25.0's x86_64 deb needs `libc6 (>= 2.43)`,
      because it was built on `ubuntu-26.04`, and trixie has 2.41. Phase 8 step 12 installs the
      rename release's deb there.
  - **The tarball scripts, under a scratch `HOME`:**
    - Ran v0.25.0's `install-linux.sh`, then the new one.
    - `~/.local/share/Tunebirch` holds exactly `Tunebirch`, `LICENSE` and `licenses/`.
    - The pre-rename launcher, icon and metainfo are gone, and `Exec=` names the binary.
    - The new `uninstall-linux.sh` removed both command links and kept a data file.
- **Round 2's hand check (passed 2026-12-17)**, a fresh release build of the round and its
  packages:
  - **Setup:**
    - Each scenario starts from a copy of the real installed v0.25.0 folder, copied while that
      v0.25.0 kept running. Its online features were switched off in the copy, and the
      credentials file was kept for the move to carry.
    - A committed playlist was left in an uncheckpointed `-wal`.
    - Each run used a scratch `HOME` and runtime dir, a private D-Bus session and a null ALSA
      device. The binary ran from outside `target/`, which `is_dev_build` would otherwise claim.
    - The copy holds 80 tracks, 55 albums, 94 artists, 4 playlists with 41 items, 7 stations,
      24 ratings and 238 absolute artwork paths.
  - **Tarball:** v0.25.0's `install-linux.sh` was run, the library copied in, and old backup
    schemes and staged updater files planted. Then the new `install-linux.sh` was run, and the
    new binary launched.
    - The old folder merged into the tarball's folder, with the counts and the `-wal` row intact.
    - Phase 3's migration ran after its backup, leaving no absolute path. The logs and backups
      took the new names.
    - The command link was repointed, the old cache swept, and the install's own binary kept.
      The scrobbling login, covers and station logos all came across.
    - A boot under `kwin_wayland --virtual` scanned the library unchanged, and quit cleanly on
      Ctrl+C with exit 0. Its desktop refresh removed a planted pre-rename launcher and icon.
    - The uninstaller then removed both command links and kept the data.
  - **AppImage:** the new AppImage moved the copied folder, with the same counts and migration.
  - **RPM and deb, with the library** (Fedora 45 and Ubuntu 26.04 containers): a user's v0.25.0
    folder and old update cache were set up, and v0.25.0's own helper ran the upgrade. Then the
    user started `/usr/bin/melodia`. The move, the counts, the `-wal` row, the migration, the
    cache sweep and the user's ownership all held.
  - **polkit** (Fedora 45 container, a real polkitd): `pkaction` lists
    `io.github.kenansalar.Tunebirch.update` with its message, the `tunebirch` icon and
    `exec.path` naming the new helper. No action is left under the old ID.
  - **A failed put-back** (an `LD_PRELOAD` shim failing `melodia.db`'s rename and then the
    `-wal`'s way back):
    - The boot stopped with "could not finish moving the old data folder", before the logger,
      so stderr holds the message.
    - The old folder was left holding `melodia.db`, `melodia.db-shm` and `tunebirch.db-wal`,
      with no new folder created.
    - The next boot finished the set and the move, the `-wal` row intact.
  - **The old app's restart** (`MELODIA_RESPAWN=1` while the real v0.25.0 held the old folder,
    under a virtual KWin):
    - With v0.25.0 quitting a second in, the new build waited, then moved the folder at 1.07 s.
      v0.25.0 exited 0 with no write error.
    - **Left running past the 5 s wait, it failed before the fix:** the claim came back
      `Unenforced`, which `hold` passed with a warning, so the folder moved while v0.25.0 was still
      open. At its quit, v0.25.0 wrote `queue.json`, `settings.json` and `views.json` into a
      recreated `~/.local/share/Melodia`. That session's last state never reached the library,
      and every later boot refused the leftover folder.
    - **How it's reached:** on Linux, v0.25.0 restarts by `exec`, which sets no
      `MELODIA_RESPAWN`, so only an `exec` that fails gets here. On Windows the respawn is always
      detached, but Windows refuses to rename a folder with a file open. A failed forward reaches
      it too, but only a connect or write that fails: on Linux a stopped copy still takes the
      forward, which `forward` reports as done once its 2 s wait runs out.
    - **After the fix (re-run on a fresh release build):**
      - Left running past the wait, the new build exited 0 at 5.01 s with nothing touched.
        v0.25.0 quit into its own folder, and the next launch moved the folder whole, the `-wal`
        row included.
      - With v0.25.0 stopped (`SIGSTOP`), a plain launch waited out the forward's 2 s and exited
        0, and the next launch after v0.25.0 quit moved the folder. That claim came back
        `Secondary`, so this shows the launch exits, not that `Held` is handled.
      - **`Held` through a failed forward** (2026-12-17, a release build of the tree after these
        doc fixes):
        - The setup read v0.25.0's socket name for a copied folder off a real v0.25.0, and
          quit it. A committed row was left in an uncheckpointed `-wal`, and the folder
          snapshotted.
        - A Python socket bound that name without listening. A second bind there fails with
          `EADDRINUSE` and a connect with `ECONNREFUSED`, so the name reads as taken and the
          forward fails.
        - A plain launch exited 0 at once with no output. The old folder stayed byte-identical to
          the snapshot, and no new folder was made.
        - With the name freed, the next launch moved the folder, the `-wal` row included.
      - Unchanged: the normal restart moved the folder at 1.07 s, a plain move kept every count
        and the `-wal` row, and the failed put-back still stopped the boot and recovered on the
        next.
- **The MSI checks, Windows (2026-12-17):**
  - **Setup:**
    - `cargo wix` built the renamed `main.wxs` as 0.25.1 and 0.25.2, with WiX 6.0.2 and
      cargo-wix at the CI pin.
    - Each install ran unelevated, its UAC prompt accepted by hand.
    - v0.25.0, its folders and its install were restored between scenarios and after the last.
  - **Offline:** the tables carry v0.25.0's `UpgradeCode`, both relaunch properties in
    `SecureCustomProperties` and a restart resource per exe name. They name Melodia nowhere else.
  - **Over a running v0.25.0, on its updater's command line (passed).** The MSI was staged in its
    cache and run with `/qb! MELODIA_RELAUNCH=1 /l*v`.
    - `/qb!` showed the files-in-use prompt, as the v0.24.0 to v0.25.0 update's log shows it did.
      The prompt listed Melodia, and OK closed it.
    - msiexec exited 0. No `Program Files\Melodia`, `HKLM\Software\Melodia`, `Melodia.AssocFile.*`
      or `Applications\Melodia.exe` was left. The PATH, the Start menu and
      `RegisteredApplications` name only Tunebirch.
    - `RelaunchTunebirch` started Tunebirch unelevated, and it moved the folder while msiexec was
      still finishing. `%LOCALAPPDATA%\Melodia` was gone after the second boot.
    - Open with lists Tunebirch for `.mp3`, `.flac` and `.cue`, and Default apps opens on its
      page. The `.mp3` default still named the removed ProgId: the reset Phase 8 announces.
    - The media session's source is `Tunebirch.exe`.
  - **The new client's own upgrade (passed):** 0.25.1 was running, and the 0.25.2 MSI ran with
    `TUNEBIRCH_RELAUNCH=1`. It closed in 4 s and relaunched unelevated.
  - **Over v0.25.0 hidden to the tray:** failed, then passed with `MSIRMSHUTDOWN=1`.
    - **Without it:** the Restart Manager closes a running app through its windows, and both
      clients answer a close by hiding when close to tray is on (`winit_filter.rs`'s
      `on_close_requested`).
      - msiexec ran by hand here, as a downloaded MSI, winget or an uninstall runs it. An install
        the app's own updater starts raises `INSTALLER_RUNNING` (since v0.20.0), so the close quits
        instead (`tray_bridge.rs`'s `should_hide_to_tray`).
      - The install asked twice and logged "unable to automatically close all requested
        applications". It moved the running `Melodia.exe` to `C:\Config.Msi` for deletion at the
        next reboot, and still exited 0.
      - The close also destroyed winit's hidden message window, so the stranded copy took a
        forwarded launch but raised nothing. Holding the old folder's name, it took every Tunebirch
        launch. Once it was stopped, the next launch moved the folder with every count intact.
    - **The Restart Manager API reproduced it** against Tunebirch 0.25.1: `RmShutdown` returned 351
      (`ERROR_FAIL_SHUTDOWN`) after its timeout. With its force flag, the behaviour
      `MSIRMSHUTDOWN=1` documents, it ended the hidden app after the same wait. A visible app still
      quit on its own, saving its state.
    - **With it**, run by hand on the in-app updater's command line (`MELODIA_RELAUNCH=1`):
      - One prompt, then v0.25.0 was ended after the Restart Manager's wait. No reboot operation
        was scheduled, and `C:\Config.Msi` was left empty.
      - msiexec exited 0, and Tunebirch relaunched unelevated and moved the folder with every count
        intact.
    - **The cost and the rest:**
      - A copy ended this way loses only what it writes at quit, such as the queue's position.
      - The app side belongs with #225, which makes a hidden start the norm: quitting when Windows
        asks a hidden app to close, and keeping winit's message window through that close.
  - **The media card on an MSI install (passed):**
    - **Setup:**
      - The 0.25.1 MSI with `MSIRMSHUTDOWN=1` from the scenario above, installed over v0.25.0.
        The commits since it was built change no Rust but a doc comment.
      - Tunebirch started through its Start entry and moved the real `%APPDATA%\Melodia`. No
        other media session was open, and the output was muted.
      - 2MFM played from Favorites, then stopped through the session. Win+A opened the card, and
        `GlobalSystemMediaTransportControlsSessionManager` read the session.
    - **Playing:** the header reads Tunebirch with the app's icon, above 2MFM and its logo. The
      session's source is `Tunebirch.exe`, Playing, with the 108,203-byte logo.
    - **Stopped:** the header stays, the logo goes, and Play replaces Pause. The session holds no
      title, artist, album or thumbnail, Stopped, type Music.
      - The title row shows the app's Start menu ID cut short,
        `{6D809377-6AF0-444B-8957-A3773F02200…`. That is the exe's path with Program Files written
        as its known-folder GUID, where a dev build's row shows the plain path.
    - **Fix:** on Windows, nothing playing is titled with the app's name (`souvlaki_backend.rs`'s
      `idle_metadata`), so that row reads Tunebirch. macOS keeps the update with no fields.
      - **Checked (passed 2026-12-17)** on a fresh 0.25.1 MSI of the fix, set up as above. 2MFM
        playing read as before. Stopped, the session's title is `Tunebirch` with no thumbnail,
        and the card shows Tunebirch in both rows with no logo.
      - Play on that card started the queue's Strange Memory with its title, artist, end and
        cover. The log holds no media-control warning.
    - **Found during the check, and older than the branch:** on Windows, the two MSI tests in
      `staging_tests.rs` created the real `%LOCALAPPDATA%\Tunebirch\update-staging`, since
      `dirs::cache_dir()` reads a known folder no test can redirect. They now read
      `msi_file_name` and `staging_root`, and a full test run leaves that folder absent.
    - **For the next hand check:**
      - `explorer.exe shell:AppsFolder\<AppID>` starts an installed build as its Start entry does,
        and `Get-StartApps` lists the ID.
      - v0.25.0's MSI refuses a downgrade, so restoring it means uninstalling the newer product
        first. One elevated script runs both under a single UAC prompt.
      - v0.25.0's in-app update left its MSI in `%LOCALAPPDATA%\Melodia\update-staging`, and it
        matches the release's digest.

**4d. Docs**
- README (with the attestation command Phase 8 step 8 confirms), CONTRIBUTING (the coverage
  URL), SECURITY and the issue templates. FUNDING names only a crate path, so it waits for Phase 6.
- `licenses/ATTRIBUTION.txt` and `packaging/debian-copyright`.
- CLAUDE.md, `.claude/rules/*` and the ADR mentions, and `.gitignore`. `.cargo/config.toml` holds
  only `MELODIA_REPO_ROOT` (Phase 6).

### Phase 5: the new logo and the Tunebirch theme (done)
**5a. The logo (done)** (the prepared one,
`~/Downloads/detailed-headphones/app-icons/headphones-studio-petrol-sand.svg`)
- **One SVG, used everywhere.** The tile with its petrol background serves the launcher, the
  packages, the README, the titlebar, the tray, the Windows icon and Discord. The tile stays
  visible on light and dark surfaces alike, so there is no variant without the background.
- **Where it goes.** It is added as `assets/icons/logo.svg`.
  - Its `<title>` still says Melodia. It becomes `Tunebirch`, with `role="img"` and an
    `aria-label` as the current logo has.
  - `logo-with-background.svg` and `crates/melodia-ui/ui/assets/icons/logo-without-background.svg`
    are deleted.
  - Every consumer points at the new file: the packaging scripts, the deb assets in
    `crates/melodia/Cargo.toml`, `desktop_integration.rs:26`, the README header,
    `gen-discord-assets.py` and the `main.wxs` recipe.
- **The titlebar** (`custom-titlebar.slint:66`) mounts the root `assets/icons/logo.svg` without
  `colorize`.
  - Slint's `@image-url` reaches outside the crate: `passes/resolving.rs` joins a relative path to
    the `.slint` file's folder.
  - `slint-build` emits `rerun-if-changed` for every embedded file.
- **Generated from it:**
  - `assets/tunebirch.ico`, renamed from `melodia.ico`, built with the `magick` recipe in
    `main.wxs`. `crates/melodia/build.rs:9` and the root `Cargo.toml` comment follow.
    - ImageMagick 7.1.2 stores a 256 px entry as PNG only under
      `icon:png-compression-size=256`. Without it the file grew from 154 KB to 411 KB, so the
      recipe carries it.
  - `assets/icons/tray.png` (64×64).
  - The Discord art in `assets/discord/`, from `gen-discord-assets.py`. The script reads the one
    SVG, and its `BACKGROUND` is the tile's petrol `#0F5E5A`. The play and pause badges are flat
    apricot `#F79A62`, the meter's colour. The art is uploaded in Phase 8.
- **Deleted, since nothing recolours the logo any more:**
  - `Theme.brand-mark` and the titlebar's `colorize`
  - the tray's light-panel repaint:
    - `tray/light_taskbar.rs`
    - `BRAND_MARK_ON_LIGHT`, with its re-export from `themes/mod.rs`
    - the light/dark icon choice in `ksni_backend.rs` and `tray_icon_backend.rs`
    - `tray_bridge.rs`'s `on_light_panel`, `PANEL_RECHECK` and `refresh_icon`, with its three
      callers (the `Focused` arm, Windows' `ThemeChanged` arm and the system-theme watcher)
    - the two probes only the tray reads, `system_theme::plasma_panel_is_light` and
      `color_mode::taskbar_theme`
  - The tests that pinned them: `titlebar_tests.rs`, `light_taskbar_tests.rs` and
    `registry_tests.rs`'s brand-mark pin.
- Phase 4 already renamed the installed icon to `tunebirch.svg`, along with `Icon=` and the
  policy's `icon_name`. This phase changes only what they show.

**5b. The Tunebirch theme (done)** (an extra choice; no default or behaviour changes)
- `melodia-core/src/themes/tunebirch.rs`, a `ThemeDef` in `catppuccin.rs`'s shape: a `Palette` per
  variant, accents per variant, a default variant and accent, and System mapped to its dark and
  light variants.
- It is registered in `REGISTRY` (`themes/mod.rs`) in its alphabetical place, between Material 3
  and Windows. Registry order is only the chip order: settings store the theme's id.
- Its variants run Dark, then Light. That is the order the generic chips label
  (`[@tr("Dark"), @tr("Light"), @tr("System")]` in `appearance-section.slint:96-98` and the
  onboarding `appearance-panel.slint`), so neither Slint file changes and no strings are added.
- **The hex values come from the logo's colours**, approved as proposed on 2026-12-18.
  The starting points are petrol `#0F5E5A`, cream `#FFF4E2`, sand `#D9C7A8` and apricot `#F79A62`.
  Every slot is hand-written as Catppuccin's are, none derived in Slint, so a custom theme can
  override each one.
- "Tunebirch" stays untranslated like the other theme names: they come from `ThemeDef.name`
  (`appearance/mod.rs:84`), not `@tr`.
- Docs: the README's "Six theme families" (`:20`, `:192`, `:194`) becomes seven, with Tunebirch in
  the list.

**5c. The README screenshots (done)**, retaken once the logo and the theme were in. The Library
grid's copy of `playlist-detail.png` became `genre-queue.png`; the banner at the top keeps the
detail shot.

**5d. The mark fills the tile (done, 2026-12-18)**, the 24 px taskbar entry having lost its
detail with the mark at 0.74 of the tile.
- Every element of the mark is drawn at full size, and raised 6 units. Its outline was centred,
  but its ink, weighted by the cups and the waveform, sat 15 units below the tile's centre.
- `assets/tunebirch.ico` (`main.wxs`'s recipe) and `assets/icons/tray.png` are re-rendered from
  it.
- A simpler design for the sizes under 48 px was tried first and dropped on the hand check.
- About's first row and the welcome card show the tile at 48 px, through a `leading-image` on
  `SettingRow` and `DialogHeader`.

**5e. The bold meter (done, 2026-12-18)**, the waveform still blurring at the taskbar's 24 px, and
plain headphones with bars reading as the `headphones` and `graphic_eq` glyphs the app's own UI
draws.
- `logo.svg` keeps the tile and its four colours. The mark is bold headphones, a sand pad lining
  the band and sand cushions set into the cups, holding a three-bar level meter: apricot bars under
  sand peaks, cut apart by the tile's petrol.
- Picked from the concepts, size ladders and taskbar mocks in `~/Downloads/logo-tests`.
- `assets/tunebirch.ico` is re-rendered from it with `main.wxs`'s recipe. On Windows the tray went
  through ImageMagick, whose render softens the band pad, so on Linux Inkscape re-renders
  `assets/icons/tray.png` by the recipe on `TRAY_PNG`.
- The Discord art is regenerated on Linux with `gen-discord-assets.py`, which leaves the PNGs'
  write time out so a rerun changes only the files whose pixels did. The `playing` and `paused`
  badges come out pixel for pixel the same.
- **Hand check (passed 2026-12-18)**, on Windows: the titlebar, About's row, the welcome card, the
  taskbar, Alt-Tab, and the tray on a dark and a light taskbar.
- **Hand check on Linux (done, 2026-12-18):** the titlebar, About's row, the welcome card, and the
  tray on a dark and a light Plasma panel.
- **The README screenshots (done, 2026-12-18)**: every shot showing the titlebar is retaken with
  the new mark.

### Phase 6: the crates pass (no behaviour change) (done)
- **The crates:**
  - The 14 crates and their folders are `tunebirch-*`, the binary's package `tunebirch`, and `-p`
    follows in the workflows, scripts and docs. The crate-name tokens went through one script, a
    one-off exception to editing by hand. Every other spelling was edited by hand.
  - The catalogs are `tunebirch-ui.po[t]`, slint-build taking the gettext domain from the package
    name.
  - The log filter's prefix is `tunebirch=`, in the same change as the crate names.
  - `packaging.rs`'s `RUNTIME_NAMED` holds `tunebirch/main.rs`, last now that the ledger sorts it
    after `tasks/`.
  - `Cargo.lock` was rewritten by `cargo update --workspace`. Parsed, it equals the old one with the
    14 names mapped.
- **The identifiers:**
  - `MelodiaUpdater` is `UpdaterUi`, after the tree's other `*Ui` globals. A bare `Updater` is
    mangled by Slint's codegen.
  - `MelodiaTray` is `TrayState`, the name `tray_icon_backend.rs` gives its own.
  - `SupportMelodia` is `SupportPrompt`, after the `support-prompt-*` callbacks.
  - `MELODIA_REPO_ROOT` is `TUNEBIRCH_REPO_ROOT`.
- **Found by Phase 4's round 2 survey, and done:**
  - The deb's `name` key is gone, cargo-deb defaulting to the package name.
  - The frame strings in `diagnostics_tests.rs` and `crash_report_tests.rs` read `tunebirch::…`.
  - `test-data.bin` and `test-data-versioned.bin` say Tunebirch, re-signed under fresh test keys.
- **Found on the way:**
  - The regen scripts never ran as documented: a relative `FIX` broke the last copy once the
    script had moved into its scratch folder. minisign 2, Fedora's, also makes an SLH-DSA key unless
    given `-E`, and minisign-verify reads only Ed25519. Both scripts are fixed, and `regen-data.sh`
    joins them for the base pair, which no script made.
  - The three share `minisign-keygen.sh`, which passes `-E` only when `minisign -h` lists it:
    minisign 0.12 exits on it as an unknown option, its getopt string having no `E`.
  - CONTRIBUTING and CLAUDE.md now name the Slint MCP server `tunebirch-ui`, so a registration
    under `melodia-ui` is re-added under the new name.
- **Checks (passed 2026-12-18):**
  - fmt, clippy and the whole suite after each of the two changes.
  - The generated `app-window.rs` carries the Polish catalog.
  - `cargo metadata` lists only the 14 `tunebirch*` members.
  - `git grep -i melodia` finds only the two migrations' first lines, this plan, and the compat
    pieces #116 lists: `legacy_move/`, `export_tag.rs`, `desktop_integration.rs`'s legacy list,
    the RPM's `Obsoletes`/`Provides`/link and `updater.md`'s note on it, the install and
    uninstall scripts' pre-rename names, the metainfo `<id>`s, the deb's
    `conflicts`/`replaces`/`provides` and link, `main.wxs`'s `MELODIA_RELAUNCH` and `Melodia.exe`,
    and `gen-discord-assets.py`'s old asset key.
- **Hand check (passed 2026-12-18)**, `cargo mcp` on the real `Tunebirch-dev` with backup and
  restore, scrobbling, loves and Discord off:
  - The library opened as left, with the same counts after as before.
  - About read "Version 0.25.0" through `UpdaterUi`. Updates stayed empty, a source build being
    unsupported.
  - Polish translated the UI live, About reading "Wersja 0.25.0" and "Wesprzyj aplikację
    Tunebirch".
  - The log carried INFO lines from `tunebirch_*` targets and from `Tunebirch`, and Verbose
    Logging added DEBUG lines from `tunebirch_app` and `tunebirch_views`.
  - The tray registered as `tunebirch`. Its Show / Hide item hid and restored the window, and
    Quit Tunebirch exited cleanly.
  - With `support_prompt_seen` cleared, the support toast rose two minutes in and its action
    opened Ko-fi.
  - **For the next hand check:**
    - The support toast lands bottom right, over the Verbose switch, so nothing there is
      pressed while it is armed.
    - The love drain runs while the love switches are off, gated on reachability alone. The
      dev folder's 24 queued loves go to Last.fm on every launch, refused with "error 33: Pro
      Required".

### Phase 7: Tests (done)
- **The scope:** the two pins Phase 4 removed, made to hold for Tunebirch, then the stored artwork
  paths read against a real data folder. Nothing else was disabled, the other test functions the
  branch removed being renamed or gone with the code they covered.
- **The backup pin** is rewritten against the move's `rename_backups`, in
  `boot/tests/legacy_move_inside_tests.rs`, keeping the original's fixture. The loose scheme and
  the pre-migration backup are adopted, and the live database and a hand-made backup are its
  decoys. A version already kept as `tunebirch-v…` keeps its copy. Pruning stays pinned in
  `backup_tests.rs`, so the test stops at the six adopted names.
- **The export pin:** the two import fixtures whose assertions need the tag read spell
  `#MELODIA-` again. They are the hash match in `playlist_files_tests.rs` and the website in
  `radio_files_tests.rs`. The writer's round trips keep the new spelling covered.
- Both are compat pieces: #116 deletes the test file with `legacy_move/`, and flips the two
  fixtures back once the old prefix stops being read.
- **The stored artwork paths:** the suites rooted `Paths` nowhere and named every file by an
  absolute path, so no reader was asked to resolve a stored value, and `""` resolved to nothing
  that exists. Now pinned against a real root:
  - `config_tests.rs`: a stored value follows a moved data folder, and an absolute one resolves
    to itself.
  - `migrate_tests.rs`: Phase 3's migration over Linux-spelled rows in all six columns, and the
    paths it must leave alone.
  - `repair_tests.rs` stores the production form, so repair resolves before it clears.
  - `material_you_tests.rs` (a coverless track's empty path) and `radio_logos_tests.rs` (a hit
    in the stored form, and the empty-path guard) root at a folder that exists.
  - `cover_thumbs_tests.rs` decodes a stored key, and the MPRIS `interface_tests.rs` publishes
    one as a `file://` URL under the root.
  - `registry_tests.rs`: every theme's accents cover its variants, and its System pair names
    variants it has.
- **Checks (passed 2026-12-18):**
  - Each pin fails on the code it guards:
    - a loose-backup matcher taking any `melodia.db…` name, which moved the live database
    - an adoption that renames over the kept copy, which overwrote it
    - `value_in` without the old prefix, which failed exactly the two export tests of
      `tunebirch-app`'s 1,124
    - for the artwork paths: each reader resolving the stored value as it is, the empty-path
      guards dropped, the migration's `UPDATE albums` dropped or its store test loosened to
      "contains a store's name", and a mistyped theme key. Each failed its own tests, plus those
      resolving through the code it broke.
  - fmt, clippy and the whole suite: 5,303 tests, no failures.

### Phase 8: owner tasks, around the tag (after the PR with Phases 6 and 7 has merged)
1. Set `RADIO_BLOCKLIST` again from a local build of the branch, then rename the repo to
   `KenanSalar/Tunebirch` right before pushing the tag.
2. `curl -sSL` the old `releases/latest/download/latest.json` and its `.minisig`; both should return
   200. Every shipped client's `RELEASES_BASE` depends on that redirect.
3. Never create a repo named Melodia on the account again. That would end the redirect.
4. Coverage moves to `kenansalar.github.io/Tunebirch`. Pages project sites aren't redirected.
5. Update the description, topics, social preview and project board.
6. Discord portal (done ahead of the tag, 2026-12-18): the application is renamed Tunebirch and
   keeps its ID, and 5e's art is uploaded where `gen-discord-assets.py`'s docstring places it.
7. Last.fm: keep the key. The site can't rename the API application, so after publishing, send
   #216's email, which asks for the rename too.
8. Attestations: the README and `release.yml` use `gh attestation verify <file> --owner KenanSalar`.
   It verified v0.25.0's tarball and RPM on 2026-12-17, and a wrong owner failed. Confirm it on a
   rename-release asset.
9. Signing: nothing changes.
   - The minisign key (`assets/updater-pubkey.b64`) stays. Don't rotate it in this release.
   - The repo's secrets go with it through the rename: `MINISIGN_*`, `LASTFM_*` and
     `RADIO_BLOCKLIST` (set again in step 1).
   - No Authenticode, GPG or notarization exists.
10. Write the date the window closes into #116.
11. The release notes say the rename once and ask users to re-export their playlists and stations
    before the window closes (D2). They also tell AppImage and tarball users to download this
    release by hand, and that in-app updates work for them after it. Windows users are told that
    their file defaults, taskbar pins and the app's sound settings reset once. Windows ties the
    last two to the exe's path, which changes. On Linux the app's own volume in the system mixer
    resets once too: WirePlumber keeps it under the app's name (seen in its `stream-properties`
    after the first run, 2026-12-16). So does a default app chosen for audio files: `mimeapps.list`
    names the old desktop ID, which the release removes, and the freedesktop spec skips an entry
    whose app is no longer installed, with no way to carry it across a rename
    (`mime-apps/latest/default.html`). Last.fm still lists the app as Melodia when a user connects
    it, until Last.fm renames the API application (step 7).
12. Before publishing the draft, check the x86_64 glibc floor (4c):
    - `rpm -qp --requires` on the x86_64 RPM names no `GLIBC_` above 2.39, and the deb's
      `Depends` asks for no `libc6` above 2.39.
    - The x86_64 deb installs in `ubuntu:24.04` and `debian:trixie` containers, and
      `/usr/bin/tunebirch --version` prints `Tunebirch <ver>` in both. Round 2 couldn't run this
      on trixie against v0.25.0's deb.
    - A floor above 2.39 means the draft is rebuilt before anything is published.

## Verification
- **Every phase with a source edit:** `cargo fmt --all`, then
  `cargo clippy --all-targets --locked --workspace -- -D warnings`, then
  `cargo test --locked --workspace`.
- **Phase 1 (done):** the hand check under Phase 1 passed on 2026-12-15. The first live in-app
  AppImage or tarball update is the one after the rename release, on a path already proven against
  real assets.
- **Phase 3:**
  - covers, artist images, a custom mosaic and station logos still render
  - a data folder copied under the data-dir override reads its own covers
  - Windows rows with backslashes are rewritten too
- **Phase 3.5:** on Windows, a stopped station leaves the media card titled with the app's name
  and nothing else, Play on it starts the queue, the next track and station publish in full, and
  a coverless track or a refused cover takes the old cover down.
- **Phase 4:**
  - The move on each platform, against a real old folder containing:
    - covers, a mosaic and a station logo
    - a scrobbling login
    - a `-wal` from an unclean shutdown
    - backups in all three schemes
    - a tarball install inside the folder
  - The dev move: the first `cargo mcp` run on the renamed branch carries `Melodia-dev` over to
    `Tunebirch-dev` with the library intact. Back the dev folder up first.
  - One run interrupted at each step.
  - RPM and DEB upgrades, both from the old in-app helper and from dnf/apt.
  - An MSI upgrade with the old app running, and one with it hidden to the tray.
  - `cargo wix` builds the renamed `main.wxs`.
  - With v0.25.0 running, `msiexec /i tunebirch-….msi /qb! MELODIA_RELAUNCH=1` closes it and
    relaunches Tunebirch. Without the property, the app stays closed.
  - No `Program Files\Melodia` and no `HKLM\Software\Melodia` are left after the upgrade.
  - Default apps and Open with list Tunebirch.
  - The new client's in-app MSI update passes `TUNEBIRCH_RELAUNCH`, and `swap.rs` builds.
  - The media card's header names the app on an MSI install. A dev build's reads "Unknown app",
    though the exe embeds its `FileDescription` (`crates/melodia/build.rs:22`). With a station
    stopped, the card's title reads Tunebirch, where an empty one shows the exe's path.
  - On Windows, a folder rename refused because a log inside is open in an editor: the session
    runs from the old folder, and the next boot moves it.
  - With v0.25.0 suspended (Resource Monitor's Suspend Process), a Tunebirch launch leaves the
    old folder and exits.
  - `%LOCALAPPDATA%\Melodia` gone by the second boot after an in-app MSI upgrade.
  - `git grep -i melodia`, crate names aside, shows only:
    - the compat pieces #116 lists
    - Phase 5's logo files and icon
    - Phase 6's identifiers
    - the two shipped migrations

    Passed 2026-12-17, once `gen-discord-assets.py`'s scratch prefix took the new name. ADR
    0018's `melodia-podcast` and `melodia-radio` are hypothetical crate names, so they go with
    Phase 6.
- **Phase 5:**
  - the titlebar mark on a light and a dark palette
  - the tray icon on a light and a dark panel
  - the launcher icon, the MSI's icon and the Discord art
  - the Tunebirch theme in Settings and in onboarding: both variants, System following the
    desktop, every accent, and the aurora backdrop over it

  5a's Linux half passed 2026-12-17 on a `cargo mcp` build over a copied data folder:
  - The titlebar tile on Mocha and Latte, not recoloured.
  - The tray tile on a dark and a light Plasma panel.
  - Discord with the portal's new art:
    - "Listening to Tunebirch", with the apricot play badge over album art and the pause badge
      when paused.
    - With album art off, the `tunebirch` logo, which takes no badge while playing
      (`payload.rs`).
  - A dev build's taskbar entry shows Wayland's generic icon until the renamed package is
    installed: Plasma finds the icon through `io.github.kenansalar.Tunebirch.desktop`, and only
    v0.25.0's `com.github.kenansalar.melodia.desktop` is on the machine.
  - The launcher icon needs no install of its own. Phase 4's package upgrades proved the names it
    is found by, and 5a changes only the file every packager copies to `tunebirch.svg`, plain
    paths and a rect that any SVG renderer draws.

  5a's Windows half passed 2026-12-18:
  - Clippy and the tests over the Windows-only removals.
  - On a `cargo mcp` build, the tile in the taskbar button, Alt-Tab and Explorer, and in the tray
    on a dark and a light taskbar, unchanged by a mode switch or a focus gain.
  - The MSI's icon needs no install of its own. The `ProductICO` a `cargo wix` build embeds is
    byte for byte `assets/tunebirch.ico`, the icon the exe embeds, and the Start shortcut draws
    the exe's.

  5b passed 2026-12-18 on a `cargo mcp` build over a copied data folder, its colours taken as
  proposed.
