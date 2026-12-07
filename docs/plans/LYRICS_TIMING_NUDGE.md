# Plan: Nudge a timed lyrics sheet earlier or later, kept for the track

Status: **Phase 4 done, hand-checked; Phase 5 next** · Owner: Kenan · Created: 2026-12-07 · Issue #191, branch `feat/lyrics-timing-nudge`

> **Validated 2026-12-07** against `efc5336c` (`main`), three read-only traces (the lyrics backend, the
> panel and its menu, per-track persistence) and the prior-art checkouts.

Working doc. Each phase is ticked in its own change; the doc is deleted when Phase 5 lands.

## Context

**What you see today.**

- A timed sheet that runs early or late lights every line early or late, in Now Playing and in the
  mini-player's column, which mounts the same panel over the same `LyricsUi`
  (`mini-player.slint:304-314`, `now_playing/mod.rs:192-194`). Nothing in the lyrics menu's six rows
  moves it (`lyrics-menu.slint:75-148`).
- The one fix is typing `[offset:±ms]` into **Edit lyrics…**. The parser honours it, a positive value
  bringing lines sooner (`sheet/lrc.rs:186-195`, pinned at `lrc_tests.rs:125-133`). But:
  - on a track with a `.lrc` or `.ttml` beside it, nothing changes: the sidecar outranks the tag
    (`library/lyrics/mod.rs:89`);
  - on the playing track, nothing changes *yet* either. The tag editor's save reaches no lyrics
    state (`callbacks/tags/commit.rs:69-76`), the source-change subscriber skips a push for the same
    track id (`source_change.rs:61`), and `reseed` returns for a track it holds (`sheet.rs:54-56`).
    The edit shows at the next track change or re-open.
- **Save to file** copies the shown sheet's raw text into the file's tag. It is offered for any sheet
  not already from the tag, never for a cue sheet's track (`sheet.rs:173`).

**Why.** lrclib.net answers are taken within 2 s of the track's length (`lrclib.rs:43`), which a
sheet timed for another edit still passes, and a sidecar or a tag is never checked at all.

**Is the issue right?** Its Why holds line for line (above). Three corrections:

- It misses that Edit lyrics doesn't show on the playing track until the panel reloads. That makes
  the `[offset:]` workaround worse than it says, and would hide its own "a different sheet from
  **Edit lyrics…** starts with no nudge". Phase 1 fixes it.
- Its Note says saving a nudged sheet "from either" the tags or a `.lrc` into the tags changes
  nothing you see. True for a `.lrc`, which outranks the tag; a tag sheet's home *is* the tag.
  Decision 7 settles each case.
- It doesn't name what #203 and #192 need from it. #203 reuses the Earlier / Later control, needs the
  panel "to follow a sheet whose times change while it plays", and saves an lrclib sheet by whatever
  rule this settles. #192's automatic slide is taken back by this nudge.

**What you see after.**

- A **Timing** stepper in the lyrics menu, `‹ 0.3 s earlier ›`, reading **As written** at zero and
  enabled on a timed sheet. Each press moves the lit line at once, playing or paused; a held press
  repeats. The menu stays open so the panel shows the effect. The stepper is Now Playing's alone:
  the mini-player is too small to edit lyrics in, so its column shows a kept nudge and nothing sets
  one there.
- The nudge comes back for that track after a restart, a rename or a move. A different sheet for it,
  from **Find lyrics…**, **Edit lyrics…** or a new sidecar, starts at **As written**.
- Clicking a line seeks to where it is sung with the nudge applied.
- **Save to file** is offered whenever a nudge is set (a cue sheet's track aside), writes the nudged
  times into the file the sheet came from, and the stepper returns to **As written** with every line
  staying where it was.
- **Edit lyrics…** on the playing track shows the new sheet as soon as it saves.
- **Unchanged:** lyrics from `.lrc`, `.ttml` and tags and their order, the `[offset:]` a sheet
  carries, **Find lyrics…**, **Save to file** on an un-nudged sheet (into the tag, as today),
  **Edit lyrics…**, romanization, click-to-seek, and lyrics switched off reading nothing.

## Prior art

- **nori** (AGPL-3.0-or-later, `/home/kenan/Development/nori`), the closest:
  - The clock adds the nudge to the playhead at display (`crates/look/src/lyrics.rs:436-448`), in
    50 ms steps (`:54-55`). Taken as Decision 1.
  - Kept per song *and per set of words*: the key hashes the source and every line's time and text
    (`crates/lyrics/src/timing.rs:37-51`), so another sheet reads as no nudge. Taken as the print,
    Decision 5.
  - Zero deletes the kept value (`crates/core/src/race.rs:414-420`). Taken.
  - **Not taken:** a string key per (song, hash) in a key-value table, which leaves a stale row for
    every sheet ever nudged (Melodia keeps one row per track and compares the print, as
    `track_loudness` does), and its hand-rolled FNV, blake3 being in the tree.
- **termusic** (MIT): `lyric_adjust_delay` saves the tag on every key press
  (`tui/src/ui/components/lyric.rs:407-430`), re-serializing the whole sheet
  (`lib/src/songtag/lrc.rs:141-155`), and past the first 10 s moves only the current line
  (`:119-139`). **All three are what not to copy:** a file write per press, a serializer that drops
  what it didn't parse, and one key with two meanings.
- **fooyin** (GPL-3.0-or-later): the same `[offset:]` sign as Melodia
  (`src/plugins/lyrics/lyricsparser.cpp:231-232`). Its saver writes `[offset:]` only when positive
  (`lyricssaver.cpp:98`), silently dropping a negative one: **not to copy**. Its editor steps a line
  100 ms at a time (#203's notes).
- **Strawberry**: no listener nudge. It adds a CUE start to the playhead at display
  (`src/context/contextview.cpp:520`, `:1054`), the same display-time shape.

## Decisions settled here

1. **A display-time shift, not rewritten rows.** `follow()` turns the clock into the one sheet
   position everything downstream reads (`follow.rs:119`: `sung_at`, the pin, `interlude_progress`,
   `lit_until`), and the nudge is added there. A click maps back by subtracting it before `jump_to`
   and `invoke_seek` (`follow.rs:163`, `:167`). `SongClock`'s no-step-back rule (`clock.rs:3-5`)
   stays about the song, so a **Later** press may unlight a line, which is the point. Rows, offsets
   and the model are untouched, so a step costs one `follow`.
2. **The sign is `[offset:]`'s**: positive brings lines sooner, and **Earlier** adds a step. A kept
   value reads as the `[offset:]` someone would type.
3. **A 100 ms step, bounded at ±10 s, both owned once by `Nudge` in core.** 100 ms is fooyin's line
   step; nori's 50 ms suits one word, which is #203's editor. `FlyoutStepper` already repeats a held
   press every 90 ms after five ticks (`flyout-stepper.slint:73-84`), so a two-second fix is one
   hold. Step and bound are settled by ear in the hand test. The bound reaches Slint once, written
   by Rust into `nudge-limit-ms`.
4. **Kept in a side table keyed by track id**: `lyrics_nudges (track_id PRIMARY KEY REFERENCES tracks
   ON DELETE CASCADE, sheet BLOB NOT NULL, nudge_ms INTEGER NOT NULL)`.
   - `duplicate_dismissals` argues the key: a row keeps its id through a rename and a move, and a
     removed copy's entry cascades away with it
     (`migrations/20261102000000_duplicate_dismissals.sql:4-5`; moves at
     `queries/scan/watch_batch.rs:77-93`).
   - `track_loudness` is the shape: a row applies only while its fingerprint still matches the track
     (`queries/loudness/mod.rs:1-6`).
   - **Not the lyrics folder**: that is a cache of the directory's answers keyed on the path
     (`store.rs:6-9`), orphaned by a move and pruned to a budget (`store.rs:171-232`). A nudge is the
     listener's work.
   - **Not ADR 21/38's objection**, which refuses lyrics *text* in the database because a scan holds
     every file's columns at once (`docs/adr/0021-lyrics-live-in-the-file.md:16-24`). This is about
     twenty bytes per nudged track, outside `tracks` and the scan. ADR 38's "nothing goes near the
     database" is amended in the phase that adds the table.
5. **A different sheet starts with no nudge by construction.** The row holds a print of the sheet it
   was set on: blake3 over each line's start, end, text, gloss and word stamps, cut to 16 bytes as
   the store's stem is (`store.rs:58-60`). Romanization is derived and the source is no part of the
   timing, so both are left out. **Find lyrics…**, **Edit lyrics…**, a new sidecar or an edited
   `[offset:]` all move the print, so the row reads as zero and the next nudge overwrites it.
   Nothing has to remember to clear it.
6. **Live on each step, kept on release**, Speed's shape: a step plays at once and the release
   persists (`speed-flyout.slint:15-17`, `:38-42`; `overflow-menu.slint:133-134`). One write per
   gesture.
7. **Save to file writes the nudged times where the sheet lives.**

   | Sheet from | No nudge | Nudge set |
   |---|---|---|
   | lrclib.net (the store) | into the tag, as today | into the tag, nudged |
   | the tag | not offered, as today | the tag, rewritten nudged |
   | a `.lrc` or `.ttml` beside the track | into the tag, as today | that sidecar, rewritten nudged |
   | a cue sheet's track | not offered | not offered: it owns no file (`library-data.md`) |

   A nudged sidecar sheet never goes into the tag, which it outranks, so that save would show
   nothing. A sidecar is rewritten through `atomic_file::rewrite_with_sync`
   (`atomic_file.rs:120-157`), which keeps the file's permissions, follows a symlink and refuses a
   read-only file. A save deletes the kept row and the panel reloads.
8. **Stamps rewritten in place**: not an `[offset:]` edit, and not the sheet re-serialized. Every
   reader honours a stamp, not every one honours `[offset:]`, and a serializer would drop ID tags,
   glosses and repeated stamps (`mod.rs:105-107`). Each stamp keeps its own spelling (fraction
   digits, `.` or `,`), gaining hundredths only where the shift needs them, and clamps at zero as
   the parser does (`lrc.rs:137-140`). The sheet's own `[offset:]` line stays as written. A TTML
   sheet has every `begin` and `end` in the document rewritten, a `div`'s and the head's included,
   all counting from the track's start; `dur` is a length and stays. Each is found through
   roxmltree's attribute ranges (the `positions` feature, on by default in 0.21.2) and keeps its
   spelling: a clock its field count, its leading field padded only where written with a leading
   zero; an offset its metric, falling to seconds where minutes or hours can't hold the new time;
   frames and ticks stay. An attribute whose bytes aren't its value (an entity) refuses the save.
9. **The duplicate merge carries a spare's nudge onto a keeper with none**
   (`library-data.md`'s merge rule; `duplicate_merge.rs:71-78`). The print decides at read whether
   it fits the keeper's sheet.
10. **The playing track's lyrics being written is a `Signal`** on `AppState`,
    `playing_lyrics_changed`, beside `library_changed`. It is bumped where lyrics reach the playing
    track's files: `library::tags::apply_tag_edit` when the edit sets or clears lyrics and the playing
    track is among the updated ids, and the sidecar rewrite, both through `reload_if_playing`. The
    panel reloads the track it holds on the tick, so **Edit lyrics…** and both kinds of save share
    one reload.

## Structure

| File | Owns afterwards |
|---|---|
| `crates/melodia-core/src/entities/lyrics.rs` | `Nudge` (milliseconds, sign, step, bound, `stepped`, `to_sheet` / `to_song`) and `NudgeStep`; `Lyrics.nudge`, as written from `new`; `push_stamp` and its `StampSpelling`, moved from the net crate (Phase 3); `push_fraction`, which TTML shares (Phase 4) |
| `migrations/<date>_lyrics_nudges.sql` (new, Phase 2) | the table |
| `crates/melodia-store/src/database/queries/lyrics_nudge.rs` (new, Phase 2) | `read`, `keep`, `forget` over `StoredNudge` (print bytes, milliseconds), and `carry_to_keepers` |
| `crates/melodia-store/src/database/queries/track/duplicate_merge.rs` | calls the carry-over (Phase 2) |
| `crates/melodia-app/src/library/lyrics/nudge.rs` (new, Phase 2) | `SheetPrint::of(&Lyrics)`; `KeptNudge`; attaching the kept nudge in `for_track`; `keep_nudge(state, track_id, KeptNudge)` |
| `crates/melodia-app/src/library/lyrics/mod.rs` | `for_track` reading the kept row beside the local read; `read_local_text` answering where its text lives (`LocalText`, `TextHome`); `reload_if_playing`, the `Signal`'s one bump |
| `crates/melodia-app/src/library/lyrics/save.rs` (new, Phase 3) | Decision 7's table, both halves: `SaveOffer` (what the menu offers) and `save_to_file` (where it writes); `write_to_tag`, private now that it has no other caller |
| `crates/melodia-app/src/library/lyrics/sidecar.rs` | the winning sidecar's path beside its text (Phase 3) |
| `crates/melodia-app/src/library/lyrics/sheet/{mod,lrc,ttml}.rs` | `shifted(text, nudge)`, walking the parsers' own recognisers (Phases 3, 4); `Entry` carrying where its text was read; `times.rs` the time arithmetic both formats share |
| `crates/melodia-app/src/state/mod.rs`, `library/tags.rs` | the `Signal`, and a lyrics edit's call to its bump (Phase 1) |
| `crates/melodia-views/src/ui/now_playing/lyrics/mod.rs` | `LyricsUi::reload`, `nudge` and `print`; `publish_nudge`, the one writer of `nudge-ms` and `can-save-to-file`; wiring the stepper (`step_nudge`) and the `Signal` |
| `.../now_playing/lyrics/follow.rs` | the shift in `follow` and `seek_at` |
| `.../now_playing/lyrics/sheet.rs` | `apply` and `clear` setting the nudge and what Save offers (`SaveOffer`, asked again on each step) for `publish_nudge` to send; the save handler over `save_to_file` |
| `.../now_playing/lyrics/finder.rs` | `reload_panel` calls `LyricsUi::reload` |
| `crates/melodia-ui/ui/globals/lyrics.slint` | `nudge-ms`, `nudge-limit-ms`, `step-nudge(int, int)`, `commit-nudge()`, the stepper gated on `synced`; `save-to-tag` / `can-save-to-tag` renamed `-to-file` (Phase 3), the name going wrong once it can write a sidecar |
| `.../components/now-playing/lyrics-menu.slint` | the Timing row and its reserve |
| `.../components/now-playing/flyout-stepper.slint` | an `enabled` input, and its two icons taken from the host |
| `crates/melodia-net/src/services/net/lyrics_directory/lyricsfile.rs` | gives up `push_stamp` (Phase 3) |

**Duplication collapsed first:**

- ✅ Three spellings of "give the sheet back and look again" (`finder.rs`'s `reload_panel`, the
  save handler's tail and `with_panel_reask`) became `LyricsUi::reload` in Phase 1, which the
  `Signal`'s subscriber calls too.
- ✅ The "is the playing track one of these ids" check in `sync_current_track_if_in` became
  `is_playing_one_of` in Phase 1, which `library::lyrics::reload_if_playing` calls too.
- ✅ `lyricsfile::push_stamp` was the tree's one LRC stamp writer. Phase 3 needed a second, so it
  moved to core beside `sheet_lines`, taking the whole spelling (minute width, mark, fraction width).
- ✅ The panel's save pair (`resident_text` then `write_to_tag`) moved behind one facade call,
  `save_to_file`, which owns the destination.
- ✅ The scans inside `split_stamps` and `split_word_stamps` became the recognisers
  `LeadingStamps` and `WordStamps`, which `lrc::shifted` walks too, and the shift reuses
  `[offset:]`'s `on_track`, a nudge having its sign.

## Phases

### Phase 1: Edit lyrics shows on the playing track at once ✅ done

- `LyricsUi::reload(ui)`: release what the panel holds, then kick. `finder.rs`'s `reload_panel` and
  `with_panel_reask` call it.
- `AppState::playing_lyrics_changed`, bumped in `apply_tag_edit` when `edit.lyrics` is not `Keep`
  and `is_playing_one_of(updated_ids)`.
- The panel subscribes through `ui::signal::on_signal` (`sheet::wire_reload`) and reloads when it
  holds a track. The save handler's own reload goes, its tag write reaching the same bump.
- Docs: `wire_reload`'s doc says why a lyrics write takes the reload; `apply_tag_edit`'s doc names
  the bump.
- Gates. Hand test: on the playing track, add `[offset:+2000]` in **Edit lyrics…**, and the panel
  moves on Save. **Save to file**, a **Find lyrics…** pick and the lookup switch's re-ask still
  reload; an edit to a track not playing leaves the panel. The mini-player's column has no lyrics
  menu and unmounts every dialog, so no write starts under it.

### Phase 2: The nudge, live and kept per track ✅ done

- Core: `Nudge`, `NudgeStep` and `Lyrics.nudge`.
- Store: the migration (idempotent DDL, `track_loudness`'s form), `queries::lyrics_nudge`, and the
  carry-over in `duplicate_merge`.
- App, `library::lyrics::nudge`:
  - `SheetPrint::of` (Decision 5);
  - `for_track` joins the kept row's read with `resolve` through `tokio::join!`, so a lookup gains
    no serial hop, and sets `sheet.nudge` where the print matches. The hop count doc names it;
  - `keep_nudge(state, track_id, KeptNudge)`, as written deleting the row, refused with lyrics off
    as `for_track` is.
- Views:
  - `LyricsUi` keeps the nudge and the print (a timed sheet's only), set in `apply` and reset in
    `clear`;
  - `follow` adds the nudge, and `seek_at` subtracts it before the clock and the seek;
  - `step-nudge` steps, publishes and calls `follow` at once, a paused panel ticking only once a
    second (`lyrics-panel.slint:241`). A press (`held-ticks` 0) latches the track and print, and
    a step on any other sheet is dropped, so a hold outlasting its song moves no other;
  - `commit-nudge` spawns `keep_nudge` with the latched track, print and nudge, and a release
    with no latch writes nothing.
- Slint:
  - the global's four members, `Lyrics.synced` standing in for a `can-nudge`;
  - the Timing row in the menu, after Show romanization, drawn always and enabled on `synced`, at a
    menu row's height; its label built with `@tr` from `nudge-ms` so it translates;
  - `menu-h` reserves seven rows, and the header comment's "a switch leaves the menu open" takes
    the stepper in;
  - `FlyoutStepper` gains `enabled` and host icons, Speed and Sleep passing nothing new.
- `crates/melodia/tests/lyrics_switch.rs`: both menu pins count the stepper as a row.
- `scripts/update-translations.py`, every catalog filled. The chevrons were already subset.
- Docs: a dated amendment to ADR 38 for the table; `library/lyrics/mod.rs`'s `//!`; README's Lyrics
  section gains the nudge.
- Gates. Hand test: a sheet known to be early, nudged while it plays and while paused; the kept
  nudge showing in the mini-player's column; a line clicked while nudged; a restart; the file
  renamed while the app watches; a **Find lyrics…** pick and an **Edit lyrics…** save each starting
  at **As written**; a plain sheet leaving the stepper greyed.

### Phase 3: Save to file writes the nudged times ✅ done

- Core takes `push_stamp`, with the whole spelling; `lyricsfile.rs` calls it.
- `sheet::lrc::shifted`, Decision 8, walking the same stamp recognisers as `split_stamps` and
  `split_word_stamps` over `read_stamp`, so a stamp the parser doesn't read is text it leaves alone.
  `sheet::shifted` dispatches.
- `sidecar` hands back the winning file's path; `read_local_text` answers its text with where it
  lives; `resident_text` keeps the tag editor's text-only answer.
- `save_to_file(state, track, Option<KeptNudge>)` in the new `save.rs`: Decision 7's table, then the
  kept row deleted. A sidecar rewrite bumps the `Signal`, a tag write reaching it through
  `apply_tag_edit`. A nudged save first checks the text on disk still prints as the sheet the nudge
  was set on, refusing and reloading the panel where a sidecar was edited outside the app.
- Views: `can-save-to-file` follows the table, republished on each step; the handler calls
  `save_to_file`; the global's two members are renamed.
- `offset_ms`'s doc (`lrc.rs:186-187`) reads both ways ("the sheet runs early"); it names the effect
  instead, matching `Nudge`'s.
- Docs: `library/lyrics/mod.rs`'s `//!` and `lrc.rs`'s `//!` (it writes as well as reads); the
  README's Save to file line.
- Gates. Hand test, each file diffed before and after: an lrclib sheet saved into the tag; a tag
  sheet saved; a `.lrc` with title and artist lines and an `[offset:]` saved, only its stamps moving;
  a stamp near zero clamped; the stepper back at **As written** with no line moving.

### Phase 4: Save to file for TTML ✅ done

- `ttml::shifted`, Decision 8: every `begin` and `end` value rewritten in its own spelling, read by
  the parser's own `read_time`, located through the attribute's value range, under the parser's
  caps through the `open` both share. `sheet::shifted` answers a typed error where TTML refuses,
  and `save.rs` passes it on.
- Core's `push_fraction` and `sheet/times.rs`'s `fraction_width` each get one home before TTML
  becomes their second caller.
- Docs: `ttml.rs`'s `//!`; the README's stepper line names the `.ttml`.
- Gates. Hand test: a `.ttml` beside a track with background vocals and a translation, saved and
  diffed, only its times moving; the same TTML in a tag.

### Phase 5: Tests

## Verification

- **Every phase:** `cargo fmt --all`, `cargo clippy --all-targets --locked --workspace -- -D warnings`,
  `cargo test --locked --workspace`, and `code-style.md`'s comment audit over the diff. Phase 2 adds
  `scripts/update-translations.py` with every catalog finished, and `check-icons.py` if a glyph is
  new.
- **By hand**, with the app you start through `cargo mcp` (the `melodia-ui` MCP server is not
  connected in this session): each phase's list above, in the dev data folder.
- **Memory:** a held sheet gains a nudge and a 16-byte print, and nothing else stays resident, so no
  RSS run is owed.

## Risks

- A tag write replaces every lyrics entry in the tag (`tag_writer.rs:229-251`), as **Edit lyrics…**
  already does. Saving a nudged tag sheet is a new way to reach that with several languages tagged.
- The migration costs the first boot after it one `VACUUM` (`DbPool::compact`), noticeable on a large
  library.
- A sidecar that isn't UTF-8 never shows (`sidecar.rs:46-51`), so nothing rewrites one lossily.
- A line inside the nudge's first fraction of a second clamps to zero on save, as the parser clamps
  it on read.
- Under a negative `[offset:]`, a stamp the nudge would carry below zero is written at zero and
  lights later than the panel showed it: only an edit to `[offset:]` could place it, which Decision 8
  rules out. Under a positive one every line lands where it showed, a stamp inside the offset
  moving from the offset (`lrc::shifted`), but a word-timed line repeated under several stamps, its
  first inside the offset, has its later copies' words light up to the offset early: one set of
  word stamps can't time both a copy the offset holds at the start and one it doesn't.
- A TTML time spelled through an entity refuses the whole save, rather than respelling it.
- A TTML `body`'s `dur` stays while a **Later** save moves lines toward it, so a reader honouring
  `dur` could cut a last line sung within the nudge of the end.
