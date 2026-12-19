# Plan: the birch-leaf logo

Status: in progress. Each phase is ticked here in its own change.

- [x] Phase 1: the leaf becomes `logo.svg`, and every raster is rebuilt from it (Linux)
- [x] Phase 2: hand checks, Linux and Windows
- [ ] Phase 3: the README screenshots
- [x] Phase 4: Discord and GitHub, around the release

## What changes for the user

Today the logo is headphones holding a three-bar level meter, on a teal tile. It shows:
- **In the app:** the titlebar (18 px), About's first row and the welcome card (48 px), and the
  tray.
- **On Windows:** the taskbar, Alt-Tab, Explorer, the Start menu shortcut and Apps & features, all
  from `assets/tunebirch.ico`.
- **On Linux:** the launcher and the taskbar. They draw the hicolor SVG that every package installs
  and that a tarball install deploys itself.
- **In Discord:** the app icon and the Rich Presence cover.
- **In the README:** the header and the eight screenshots that show the titlebar.

After this lands, each of those shows a silver-birch leaf pointing right, which reads as a play
button: an apricot upper half, a sand lower half, and cream veins. A cream stalk runs on as the
midrib. The tile and the four colours stay.

What keeps working:
- **The colours.** The Tunebirch theme is drawn from them, so it is unchanged.
- **Every file name and path:** `logo.svg`, `tray.png`, `tunebirch.ico`, and the Discord art.
- **Tarball installs.** One picks up the new icon on its next boot: `desktop_integration.rs`
  rewrites the deployed copy when it differs from the compiled-in one.

## Decisions

- **The leaf, not headphones.**
  - Headphones and a level meter are the two most common music-player icons.
  - A birch leaf ties the mark to the name, and a silver-birch leaf's triangular shape reads as play
    at 16 px.
  - The leaf was picked from the design rounds on the Linux machine, as
    `~/Downloads/new-logos/leaf/b-leaf-v12.svg`. Nothing on Windows needs those files.
- **No `clipPath`, `mask` or filter in `logo.svg`.**
  - Qt's SVG renderer ignores `clip-path`, and KDE draws every icon through it.
  - A leaf whose apricot half was clipped from a whole leaf drew all apricot. That was reproduced
    with `QSvgRenderer` on Qt 6.12.1.
  - So the apricot half has its own outline. It sits over a whole sand leaf, so no seam shows
    between the halves.
- **No strokes.** The six side veins are filled capsules, drawing exactly what 6-unit round-capped
  strokes drew. Every renderer, and the ICO's small sizes, sees the same shapes.
- **The stalk and the midrib are one shape.** The stalk is 10 units wide. The midrib narrows from
  that width to a round end 2 units across. There is no corner where the stalk's bend meets the
  midrib.
- **One drawing for every size.** At 16 px the leaf's silhouette is the play shape, so no
  separate small-size drawing is needed.
- **The rasters are rendered on Linux.** Inkscape is there, and ImageMagick there renders SVG
  through librsvg. On Windows, ImageMagick's render softened the meter's tray icon at 64 px
  (d739db9c).

## Structure

| File | Owns |
|---|---|
| `assets/icons/logo.svg` | The one drawing. The titlebar, About and the welcome card read it through `@image-url`. `desktop_integration.rs` compiles it in. The packages and the DEB's `Cargo.toml` assets copy it |
| `assets/tunebirch.ico` | Windows' icon, from the `magick` recipe in `crates/tunebirch/wix/main.wxs`. `build.rs` embeds it in the EXE, and the MSI names it `ProductICO` |
| `assets/icons/tray.png` | The tray's 64×64 raster, from the `inkscape` recipe on `TRAY_PNG` (`tray/mod.rs`) |
| `assets/discord/app-icon.png`, `cover.png` | The Discord art, from `scripts/gen-discord-assets.py` |

Duplication: none to collapse. There is one drawing, and each raster's recipe sits beside what reads
it. The one text coupling to the old drawing is `gen-discord-assets.py`'s comment naming the logo's
`tile` and `meter` fills.

## Prior art

- **569c998c** redrew the logo and rebuilt the ICO and the tray icon.
- **d739db9c** carried the mark to the Discord art, re-rendered the tray icon with Inkscape, and
  retook the screenshots.

This plan follows their recipes.

## Phase 1: the leaf becomes `logo.svg` (Linux)

1. **`assets/icons/logo.svg`** takes b-leaf-v12's drawing, with the veins as filled capsules (see
   Decisions).
   - The mark is drawn 1.1× larger, scaled about its own centre so its place in the tile holds.
   - IDs: `tile`, `mark`, `blade-shade`, `blade-lit`, `veins`, `stalk-and-midrib`.
   - The `<title>`, `role` and `aria-label` stay.
2. **`assets/tunebirch.ico`**, from `main.wxs`'s recipe.
3. **`assets/icons/tray.png`**, from the `TRAY_PNG` recipe.
4. **`scripts/gen-discord-assets.py`.**
   - The comment over `BACKGROUND` and `INK` names `tile` and `blade-lit`.
   - Then run the script. `app-icon.png` and `cover.png` change; `playing.png` and `paused.png`
     come out byte for byte the same.

**Checks:**
- `logo.svg` draws two-tone through Qt's `QSvgRenderer`, librsvg and Inkscape.
- At 2048 px, Inkscape's render matches b-leaf-v12's, scaled the same way, except for edge noise
  from the vein change.
- `magick identify assets/tunebirch.ico` lists 256, 128, 96, 64, 48, 32, 24 and 16.

## Phase 2: hand checks

Push the branch for the Windows machine first.

**Linux** (done, `cargo mcp`):
- The titlebar on a dark and a light theme, About's first row, and the welcome card.
- The tray on a dark and a light Plasma panel.
- `assets/icons/logo.svg` opened in Dolphin or Gwenview. They draw through Qt, as Plasma's launcher
  and taskbar do.
- The swap an upgrade makes. Build the RPM with `packaging/build-rpm.sh --build` and install the file
  it lists with `sudo dnf install`. A local build's release carries the dist tag (`1.fc45`), which
  rpm ranks above the released `1`, so this upgrades the installed release and runs its `%post`.
  Then check the application menu and the taskbar show the leaf. If Plasma still shows the
  headphones, its own icon cache is stale: note it here, delete `~/.cache/icon-cache.kcache` and
  log out and back in.

**Windows** (done, 2026-12-19, `cargo mcp`):
- The titlebar, About's first row, and the welcome card.
- The taskbar, Alt-Tab, and the EXE in Explorer. Explorer drew the leaf without an icon-cache
  refresh.
- The tray on a dark and a light taskbar.

## Phase 3: the README screenshots

- **Retake** the eight that show the titlebar's mark: `album`, `genre-queue`, `nowplaying-lyrics`,
  `nowplaying-upnext`, `radio-browse`, `search`, `settings` and `songs`.
- **Keep the rest.** `playlist-detail.png` uses the native caption, and the mini-player shots are
  frameless, so neither shows the mark.
- **The header** reads `logo.svg` itself, so it needs nothing.

## Phase 4: Discord and GitHub, around the release

- **Discord Developer Portal (done, 2026-12-18):**
  - `app-icon.png` is the App Icon and the art for the keys `tunebirch` and `melodia`, the key
    v0.25.0 and older send.
  - `cover.png` is the Cover Image.
  - The `playing` and `paused` badges stay.
- **GitHub (done, 2026-12-19):** nothing there carries the old mark.

## Gates, every phase

- `cargo clippy --all-targets --locked --workspace -- -D warnings`, since `logo.svg` and `tray.png`
  are compiled in.
- `cargo test --locked --workspace`.
- The comment audit in `code-style.md`, for the script's comment.
- The Windows hand check runs the same gates on the Windows machine.
