# Lyrics timing editor (#203)

**Status:** Phases 1, 2, 2.1 and 3 done. Phase 4 waits for the hand checks.

## What you see today, and after

**Today.** Now Playing has the cover, title, chips and visualizer on the left, and the lyrics on the
right. In the lyrics menu:

- **Edit lyrics…** opens the tag editor's single text box, which covers the lyrics.
- **Find lyrics…** looks for another sheet.
- **Save to file** writes the sheet out.
- The **Timing** stepper from #191 moves the whole sheet in 100 ms steps.

Fixing one line means finding its `[mm:ss.xx]` in the text box, retyping it and closing the dialog to
see the result. A word's stamp is the same, and a TTML sheet is raw XML.

**After.** **Edit timing** in the lyrics menu swaps the left column for a list of the sheet's lines.
Each row has:

- its time, which can be typed
- **Earlier** / **Later** in 50 ms steps
- **Play from here**
- its text, which a click opens for typing

A word-by-word line expands into its words, each a row indented under it with a guide line tying
it to its line, as in VS Code. A word row has a line row's controls, so a word is picked, moved and
respelled one at a time. **Set to now** stamps the selected line, or word, at the playing position
and moves on.

The lyrics on the right follow every change as it is made. **Save** writes the change back where the
sheet came from, and touches only the bytes that changed.

In a narrow window the editor fills Now Playing and lights the line being sung itself. A song that
ends while the editor is open stops there. **Cancel** drops the changes and offers **Undo**. Leaving
any other way keeps the changes for that track until it is edited again.

**What keeps working:** **Edit lyrics…**, **Find lyrics…**, **Save to file**, the #191 nudge,
romanization, and lyrics from `.lrc` files, `.ttml` files and tags. With the editor closed, Now
Playing looks and behaves as it does today. Nothing new stays in memory except changes kept for a
track.

## Is the issue right?

Mostly. These are the corrections and the gaps it leaves.

1. **"The editor reuses #191's Earlier / Later": only the direction.**
   - #191's nudge is a sheet-wide offset in 100 ms steps (`Nudge::STEP_MS`,
     `melodia-core/src/entities/lyrics.rs:108`). It is applied while the panel follows and never
     written into the lines (`entities/lyrics.rs:58-59`, `now_playing/lyrics/follow.rs:120`).
   - The editor reuses `NudgeStep` and `HoldTouchArea`'s hold.
   - Its step is the issue's 50 ms. That is a word's grain, and nori nudges by the same
     (`nori/crates/look/src/lyrics.rs:55`).
2. **"The lyrics learn there [in #191] to follow a sheet whose times change while it plays": they
   don't.**
   - A new sheet reaches the panel only through `LyricsUi::reload` (`now_playing/lyrics/mod.rs:209-212`).
     That is a release, then "Looking for lyrics…", a fresh lookup, and a full `set_vec`
     (`sheet.rs:155-203`).
   - `follow::republish` takes a changed row count to mean a new sheet (`follow.rs:41-42`). A retimed
     sheet whose interlude row moves keeps the same count.
   - Phase 1 adds an in-place swap.
3. **"Where an lrclib sheet saves follows #191": settled.** `save.rs:63-69` writes a sidecar's sheet
   back into its file, and a sheet from a tag or the store into the tag.
4. **"A song that reaches its end stops there": the mechanism exists, but the sleep timer owns it.**
   - `PlayerState::pause_after_current_track` (`melodia-engine/.../state/mod.rs:76-79`) does three
     things: it blocks the gapless preload (`handlers.rs:252`), blocks the crossfade
     (`handlers.rs:214-218`) and stops at the end (`state/transport.rs:264-267`).
   - The sleep timer shows that flag as "Track end" (`state/view_model.rs:98`) and arms and clears it
     (`ui/sleep_timer.rs:91,97,115`), so the editor needs a second owner.
   - As with the sleep timer, a next track already staged in the last 1.5 s (`PRELOAD_LEAD_MS`,
     `handlers.rs:40`) plays on. `state/mod.rs:77-78` already documents this.
5. **"In a window too narrow…": there is no narrow mode today.**
   - Now Playing is always two columns (`views/now-playing-view.slint:132-346`), the right one
     `clamp(width * 0.35, 280px, 420px)` (`:40`).
   - The breakpoint is new work.
   - The panel's own `Timer` drives `Lyrics.tick` (`lyrics-panel.slint:240-274`), so with the panel
     unmounted the editor needs one of its own.
6. **"Word-by-word lines show their words as chips": not from the parsed sheet.**
   - The parser lights a line whole, dropping its words, when they run out of order or past the next
     line (`sheet/lrc.rs:127-131,145-161`, `sheet/ttml.rs:126,271-277`).
   - So exactly the lines that need fixing would list no words. The editor reads its stamps off the
     text instead.
7. **"An added word lights with the word before it": already true.** The panel lights text up to the
   first word not yet due (`follow.rs:257-265`).
8. **Gaps the issue leaves open, each decided below:**
   - a half-timed LRC: once any line is timed, the parser keeps only the timed lines
     (`lrc.rs:62-68`)
   - a repeated line `[a][b]text`: one text and one set of word stamps, sung at two times
     (`lrc.rs:52-59`)
   - a kept #191 nudge
   - a cue sheet's track, which owns no file (`save.rs:22-23`)
   - an untimed TTML (`ttml.rs:110-114`)
   - a line emptied of text: a blank stamped line is an end marker (`lrc.rs:163-180`)
   - an editor that goes away without Save or Cancel
9. **The prior-art claims hold**, with two refinements below.

## Prior art

Read in the sibling checkouts. None of the four players handles TTML.

**fooyin** is a text box with buttons (`fooyin/src/plugins/lyrics/lyricseditor.cpp:120-129`).

- Copy:
  - **Update and Next Line** (`:249-258`) is **Set to now**.
  - Seeking from the cursor line (`:189-201`).
- Don't copy:
  - Its ±100 ms nudge (`:273-278`) matches only `[..]` (`:40`), so word stamps stay behind (`:281`).
  - It rewrites every `[..]` on a line, so `[a][b]text` collapses to one time (`:240,281`).
  - Seek and nudge add the `[offset:]` (`:198,272`) where the parser subtracts it
    (`lyricsparser.cpp:231-232`).
  - A `[1:23]` gets a second stamp prepended rather than updated (`:243`).
  - The preview updates only on Apply (`lyricseditordialog.cpp:111`).
  - Its save options rebuild from the model, dropping tags and a negative offset
    (`lyricssaver.cpp:98,104-133`), and write to a configured place, trashing the original
    (`:238,269-271`).

**rox** is one raw text box (`rox/crates/rox/src/lyrics/edit.rs:115,531`).

- Copy:
  - The live draft: every keystroke republishes it, the panel prefers it, and closing drops it
    (`edit.rs:125-130,171-178`, `crates/rox-panels/src/lyrics.rs:544-556`).
  - Saving back to where the sheet was loaded from (`edit.rs:195-197`,
    `crates/rox-library/src/lyrics.rs:201-229`).
- Don't copy:
  - Its stamp-and-advance ignores `[offset:]` (`rox-library/src/lyrics.rs:341,349` against
    `edit.rs:327`) and collapses repeated stamps.
  - Its shift stops at zero, losing the spacing between early stamps (`lyrics.rs:291`).
  - Escape discards without asking (`edit.rs:486-491`).
  - The refinement to the issue: its ‹/› buttons move the whole sheet, not a line (`edit.rs:252-271`).

**Strawberry** has a plain tag text box (`lyricstab.ui:10`). **nori** has a sheet nudge only,
kept in its database. Neither has a timing editor.

## Decisions

- **The editor edits the sheet's own text.**
  - A draft opens on the text as read from disk, with the track's kept nudge baked in.
  - Every edit is a splice into that text. The panel shows it re-parsed by the same parser that will
    read the saved file, so what the panel shows is what Save gives.
  - Save writes only the bytes an edit touched. No model is serialized back, which is where fooyin
    loses data.
- **Rows** are one per line the panel would draw, each copy of a repeated line included, in time
  order.
  - In a plain or half-timed LRC, an untimed line sits after the line written above it.
  - The footer counts the lines with no time yet. They stay in the file and show once timed.
- **A repeated line's copies share their text and word stamps**, because the file writes them once.
  - Each copy's line time is its own.
  - Moving the copy its words are timed from (`lrc/mod.rs:128-135`) moves the written word stamps
    too, and the other copies' words then follow their own stamps when the file is read.
  - Every copy shows the words at the times that copy sings them. An edit on any copy writes the
    shared stamp, less that copy's shift from the one they are timed from.
- **Words show as rows under their line, which expands and collapses.**
  - A word row is indented one step under its line, a guide line down the indent tying it there. A
    background part's words sit one step deeper under a guide of their own, a word being held within
    its part.
  - Line and word rows are one flat list of rows one height, so the list keeps the pick in view by
    arithmetic and no list row changes height. Words as chips inside a list row would vary heights
    the list can't track.
  - A word row has a line row's controls: **Earlier** / **Later**, its time, **Play from here** and
    its text. An end stamp shows ⏹ in place of the text.
  - The chevron is `expand_more` / `expand_less`: a bare `chevron_right` in front of the Earlier
    disc would read as a third step.
  - The sung line and the sung word light in their rows at once.
- **Words are listed as the text writes them.**
  - LRC: each word stamp starts a word that runs to the next stamp. Further words in that run, and
    words before the first stamp, are listed untimed. A stamp with no word after it, the line's end,
    is listed as ⏹.
  - TTML: a word per span the reader stamps, then each background part's. TTML lists no end, since
    each word carries its own `end`.
  - Only lines with a word stamp or a timed span have words to list.
- **What a word move rewrites.** In LRC a word is its one stamp. In TTML it is its span's `begin`
  with its `end` carried, as a line move carries every time in its `p`. A line's first word written
  at the line's own time moves that time with it, on the copy its words are timed from: moved alone,
  it would stop at the line's start.
- **Nothing moves past a neighbour**, Set to now aside (below).
  - A line is held between the rows either side.
  - A word is held between the words either side within its part, and a TTML background part is a
    part of its own. A part's first word is held at the line's start, or at the line's own bounds
    where it moves the line. In LRC a part's last word is held at the sheet's next later stamp, a
    blank end line's included, past which the parser lights the line whole. A repeated line's
    copies share their word stamps, so all of them are held at the tightest of their bounds.
  - A bound a word is already past doesn't hold it, so a word written out of order can be stepped
    back into place.
  - Equal times are allowed. Rows never reorder under a focused field, and a typed time out of range
    is held at the neighbour.
- **A typed time commits on Enter or on any other press in the editor**, before that press acts:
  the row's own **Earlier** / **Later** step from it, and **Set to now** still stamps the line
  that was selected. Escape puts the time back. A field opens with its time selected, so typing
  replaces it.
- **Moving a line moves everything on it.** In LRC that is its stamp, plus the word and end stamps
  where it is the copy they are timed from. In TTML it is the `p`'s `begin`/`end` and every
  `begin`/`end` inside it. A separate blank end line stays put.
- **Set to now** stamps the selected line, or picked word, at the playing position, then selects the
  next one.
  - The stamp is the playing position as it is, even past lines still timed out of place, which
    the list then re-sorts around. Held at a neighbour, a press on a sheet running early would
    stamp each line at the next one's old time.
  - The next one is the line listed after it before the press, wherever it sits after, so pressing
    along with the song walks the sheet in sung order however far off its old times are.
  - With a word picked, the next one is the next word, then the next line's first word, or that
    line itself where it has none. A word stamp passes the words either side, as a line stamp does,
    but is held at its line's start unless it moves the line.
  - Walking words, Set to now expands the line it moves into and collapses the one it leaves, where
    the walk opened it, so timing word by word scrolls one line at a time. Walking lines expands
    nothing.
  - The editor opens on the first line with no time, else the next line to be sung, or the last
    once the song is past them all.
  - `[offset:]` is honoured both ways.
  - In LRC, a line or word with no stamp gets a new one spelled like the sheet's first stamp, or
    `[mm:ss.xx]` where there is none.
  - An edited stamp keeps its spelling, widened only as #191's `fitted` widens it.
- **TTML times are rewritten in place, in their own spelling.** No attribute or element is ever
  added.
  - A TTML line or word with no time can't be stamped.
  - A text edit stays inside one text node, so it fixes spelling but adds or removes no word, as the
    issue scopes it.
  - Opening an untimed TTML is refused with a toast.
- **Text edits.** The field reports every keystroke with where its cursor lands, and each is one
  contiguous change, placed by the cursor so a letter typed beside its double lands on its side.
  - The field shows an LRC line as written, its stamps taken out, up to its translation mark, so it
    maps byte for byte onto the file and a typed trailing space survives. A TTML line shows as the
    reader folds it.
  - Text typed at a stamp goes in front of it, so it has no time and lights with the word before.
  - A stamp the removed text starts at stays where something is left for it to time: fixing a
    word's spelling keeps its time. One inside the removed text goes with it, and one at its end
    stays.
  - A line's text can't be emptied, and neither can a TTML word's, which would leave its span no
    text node to type back into. Nor can a line be made to hold a stamp or a translation mark, or
    to change how many rows the sheet lists. All of it is checked on the text read back.
  - A word row's field types over the word's own stretch of its line, through the same rules. It
    adds or drops no word, a space inside an LRC word included: that is the line's own field's,
    and the word's row would go from under its field.
  - A field emptied changes nothing until something is typed in its place, which then replaces the
    old text in one edit, a word keeping its stamp. So a word or a line can be retyped from empty,
    and one left empty stays as it was.
  - Where the line reads back otherwise than typed, refused or folded, the field takes what it
    reads, with a toast only for a refusal.
  - In TTML an edit stays inside one text node that reads back as written, so not one roxmltree
    joined with CDATA. What is typed is escaped, and untouched characters keep their references.
    What the reader adds round a background part belongs to no node, so it can't be edited.
  - An edited line loses its romanization in the preview, which carries it by text, until the saved
    sheet reloads.
- **The #191 nudge.** Opening bakes it in, and the panel shows the draft as written. Save writes it
  in and forgets the kept nudge, as Save to file does (`save.rs:62-70`).
- **Save writes back where the text came from**, through Save to file's own path: a sidecar is
  rewritten in place, and a tag's or stored sheet goes into the tag. If the text on disk is no longer
  the one the draft opened from, the save is refused with a toast and the editor stays open with its
  changes.
- **Edit timing is not offered** with lyrics off, on a station, or on a cue sheet's track.
- **Leaving without Save or Cancel keeps the changes.** This covers a track change (Next, Previous, a
  pick), leaving Now Playing, the miniplayer, lyrics switched off, and any reload of the panel's
  sheet.
  - The editor closes, and its unsaved changes are kept for the track. A toast says so.
  - **Edit timing** on that track picks them back up.
  - Only **Cancel** drops changes, and its toast offers **Undo**, which puts them back. Undo is a
    kind of its own in Settings ▸ Undo; with it off, Cancel asks first, as the queue's Clear does.
    It is named Cancel rather than Close, which could read as the changes kept.
  - Cancel, and every way out that leaves the sheet on screen, puts back the rows the panel held at
    open, in place, so the panel shows no "Looking for lyrics…" in between.
  - Kept changes last for the session only, at most eight tracks. The oldest is dropped past that,
    with a toast naming its track.
  - Changes are dropped on resume, with a toast, if the file or the kept nudge changed since.
  - A save in flight owns its draft. Its own write reloads the panel, which is not a way out: a
    failed save with the editor gone keeps the changes for the track, with the toast.
- **While the editor is open,** five controls are greyed out, because each would reload the sheet
  under the draft:
  - **Find lyrics…**
  - **Edit lyrics…**
  - **Save to file**
  - the Timing stepper
  - the two lookup switches

  Opening ends any lookup in flight and holds the track, so no reseed lands over the preview.
- **Play from here** seeks and plays as one task. A seek never changes the play status, and
  `Player.play-pause` is a toggle (`globals/player.slint:160`).

## Structure

### Duplication collapsed first, in Phase 1, before anything is added

1. **One time-rewriting walker per format.**
   - #191's `lrc::shifted` / `shift_line` (`lrc.rs:356-395`) and `ttml::shifted` (`ttml.rs:336-356`)
     each walk every stamp and rewrite it.
   - They become one walker per format that is handed which times move and to what. The nudge passes
     "every time, plus the nudge"; the editor passes the stamps it edited.
2. **One `write_home` in `library/lyrics/save.rs`.** It takes the sidecar-or-tag dispatch and the
   "changed on disk" check out of `save_to_file` (`save.rs:52-70`), and both saves call it.
3. **`TrackEndStop` in the engine's `state/mod.rs`.** It replaces the `pause_after_current_track`
   bool, with one flag for the sleep timer and one for the timing editor, and `armed()` for the
   readers.
   - The preload and crossfade checks ask `armed()`.
   - The end-of-stream stop clears only the sleep timer's flag, so a replay with the editor open stops
     again.
   - A station clears both.
   - The view model reads the sleep timer's flag alone.
4. **Two publish entry points in `follow.rs`.** One is for a re-measure, the other for a replaced
   sheet, which the caller states instead of `republish` guessing from the row count.
   - The replaced-sheet path writes only the rows that changed (`set_row_data`), and uses `set_vec`
     only when the count moves.
   - `sheet.rs`'s `apply` and the editor's preview both go through it.
5. **`sheet/lrc.rs` (399 lines) and `sheet/ttml.rs` (505) become directories.** The editor's
   projection needs their private recognizers, and TTML would pass 800 lines.

### Which file owns what

| Where | Owns |
|---|---|
| `melodia-app/src/library/lyrics/sheet/mod.rs` | Format dispatch, as today, plus `layout` and the walker's entry point |
| `sheet/layout.rs` (new) | The shared projection types: how each line's and word's time is written (`Retiming`), its words and each one's stretch of its text, and its text with a map back to the bytes it was read from (LRC runs between stamps, TTML text nodes) |
| `sheet/lrc/{mod,stamps,rewrite,layout}.rs` | `parse`; the stamp recognizers and `read_stamp`; the one walker (`shifted` among its callers) and the one stamp inserter, for a line or a word; the LRC projection |
| `sheet/ttml/{mod,time,rewrite,layout,text}.rs` | `read`, whose fold also records each word's span and each text node's stretch; `read_time`/`push_time` and the spellings; the walker; the TTML projection; a text node read back character by character, and escaping |
| `library/lyrics/timing/mod.rs` (new) | `Draft`: open (bake the nudge, check the print), the line operations (commands), `rows()` and `preview()` (queries), the 50 ms step, the one retimer for a line or a word, and the neighbour clamps |
| `timing/words.rs` (new) | The word operations and their bounds |
| `timing/text.rs` (new) | A keystroke as one change, to a line or a word's stretch of it, the stamp rules and the one-node rule turning it into a splice, and the check on the text read back |
| `timing/save.rs` (new) | `save_draft`, through `write_home`, then forgetting the nudge |
| `library/lyrics/save.rs` | `SaveOffer`, `save_to_file`, `write_home` |
| `melodia-engine/.../state/{mod,transport,station,view_model}.rs`, `handlers.rs` | `TrackEndStop` and its readers |
| `melodia-app/src/library/playback.rs` | The editor's setter for its own stop flag, and `player_play_from` (seek, then play) |
| `melodia-views/src/ui/now_playing/lyrics/timing/{mod,rows,kept,wire}.rs` (new) | `TimingUi`: the open draft, the pick and the expanded lines; the flat list of lines and words, each listed row resolved to its line or word; the changes kept per track (at most eight); the callbacks |
| `melodia-views/src/ui/model_diff.rs` | `splice_rows`: the list written in place, rows inserted or removed only where they come or go |
| `now_playing/lyrics/sheet.rs` | The preview swap; `release` suspending an open editor first |
| `now_playing/lyrics/follow.rs` | The two publish entry points; the editor's sung row |
| `ui/undo/removal.rs`, `melodia-core/src/entities/undo.rs`, `melodia-core/src/utils/toast.rs` | Cancel's Undo arm and kind; the new toasts |
| `melodia-ui/ui/globals/lyrics-timing.slint` (new) | The editor's global: the listed rows, the selection, the sung line's and word's rows, unsaved flag, untimed count, the field being typed in, callbacks |
| `ui/models.slint` | `TimingRow`, a line or a word |
| `ui/components/now-playing/timing-editor/` (new) | The editor, a row of either kind with its chevron or its indent, the step buttons, and `InlineField` with the time field over it |
| `ui/components/single-line-input.slint` | `cursor-byte`, which places a keystroke |
| `ui/views/now-playing-view.slint` | The left-column swap and the narrow breakpoint |
| `ui/components/now-playing/lyrics-menu.slint` | **Edit timing**, the controls greyed out while editing, and the reserve going from seven rows to eight (`:32`) |
| `ui/components/dialog/dialog.slint`, `ui/globals/{dialog-forms,lyrics-timing}.slint`, `views/.../callbacks/tags/{open,commit}.rs` | **Save and Edit Timing** (Phase 3), the tag dialog reaching the editor through `LyricsTiming`, being wired before Now Playing exists |

New `.rs` files stay well under 800 lines. `app-window.slint` (752 lines) gains only the new global's
export line.

## Phases

Each phase ticks itself done in its own change, and updates the docs it makes wrong in that same
phase. The gates follow the files edited:

- `cargo fmt --all` and `cargo clippy --all-targets --locked --workspace -- -D warnings`
- `cargo test --locked --workspace`, fixing any test the phase broke
- `scripts/update-translations.py` with every catalog filled, for new strings
- the icon scripts, if a new glyph is added
- the comment audit in `code-style.md`

Hand checks are listed per phase. With the `melodia-ui` MCP tools loaded and `cargo mcp` running,
they are done through MCP.

### Phase 1: line timing, live and saved

- The five collapses above.
- **The line projection.**
  - LRC: line stamps, untimed lines and repeated copies, with the clamp neighbours.
  - TTML: `p` begin/end.
  - Each line's carried times: the word and end stamps it moves, or every time inside its `p`. Here
    rather than with the words, since a line moved without them stops lighting word by word in
    both parsers (`lrc.rs:127-131`, `ttml.rs:271-277`).
- **`Draft` with the line operations:** step a line, type its time, set it to now (inserting a stamp
  on an untimed LRC line), and play from it. Then `preview()`, with each line's romanization carried
  over by its text.
- **The engine's editor stop:** armed while the editor is shown and disarmed when it closes.
- **The editor in the left column.**
  - Rows show the time field, **Earlier** / **Later** with hold-to-repeat, **Play from here** and the
    text as a label.
  - The footer has **Set to now**, the untimed count, **Cancel** and **Save**.
  - It paints with the `np-*` tiers, as the lyrics menu does.
- **The live preview** through the in-place swap, with the editor's sung row lit.
- **The narrow layout.**
  - The editor sits beside the lyrics while the left column holds at least about the right column's
    minimum (280 px), settled by eye. Below that it fills Now Playing and mounts its own tick
    `Timer`.
  - Mounting goes through `if`, never `visible`.
- **Menu changes:** **Edit timing**, and the controls greyed out while editing.
- **Leaving the editor:** Cancel with Undo (or asking first, with that undo kind off), changes kept
  for the track on any other way out, and Save.
- **Measure:** time one edit (splice, parse, republish) on the largest real TTML sidecar at hand. Move
  it off the UI thread only if it takes longer than a frame. Done: no library holds a TTML sidecar,
  so it was timed on a real sheet and on one built from its lines up to the TTML byte cap; both
  fit in a frame, and the edit stays on the UI thread.
- **Docs:**
  - the README's lyrics features
  - `ui-patterns.md`'s catalogue, if the time field is reusable
  - a `ui-patterns.md` line for any coupling that is left between the greyed-out menu controls and
    the Rust side keeping the changes

Hand checks:

- an early line fixed while it plays
- a plain sheet timed from scratch with **Set to now**
- a `.lrc` with title and artist lines saved, then diffed against the original
- a sheet with a kept nudge opened and saved
- **Cancel** with changes, then **Undo**; and with that undo kind off, the question
- **Next** with changes, then **Edit timing** on that track again
- the window narrowed with the editor open
- a song reaching its end with the editor open

### Phase 2: words and text

- **The word projection, read off the text:**
  - LRC: word stamps, untimed chips, and text runs between stamps.
  - TTML: timed spans, background parts, and text nodes with their entities decoded per character.
- **Word operations:** pick, step, type, and set to now, which stamps word by word, then moves on to
  the next line's words. Line moves already carry their words, from Phase 1.
- **The text field per row** (`ControlledInput`'s one-way shape, so Rust re-sending a value never
  moves the cursor), with `timing/text.rs`'s rules.
  - TTML edits stay inside one text node.
  - A refused edit puts the field back and says why.
- Chips wrap in the strip under the list. They are fixed height, so a flex can hold them, and the
  flex sits outside any `if`, as `MetaChipStrip`'s does.
- **Measure:** re-time one keystroke, and one word step, on a TTML at the byte cap, the layout now
  reading words and text nodes too. Done: both fit in a frame in an optimized build, and edits stay
  on the UI thread.
- **Docs:** the README's lyrics features.

Hand checks:

- a word-by-word sheet with one line moved whole and one word moved alone
- a typo fixed on a word-by-word line
- a word added, then stamped
- a TTML sheet with background vocals edited, saved, reopened and diffed against the original
- **Set to now** walked across a line's words into the next line
- a refused edit: a line emptied, and `<00:01.00>` typed into one

### Phase 2.1: words as rows under their line

The strip and its chips give way to expandable lines. The draft's word operations and text rules
stay as Phase 2 left them. The app crate gains only what a word row needs to know: each word's
stretch of its line's text (`WordLayout.shown`, replacing its copied `text`), its part, and
`Draft::edit_word_text`.

- **Collapsed first:**
  - `rows::publish` gives way to `model_diff::splice_rows`, the tree's home for `VecModel` diffs. It
    keeps the equal rows at either end, writes over the rest in place, and inserts or removes only
    the rows that come or go. The repeater keeps every other row's instance through
    `row_added`/`row_removed`, so a line's own edit adding or dropping one of its listed words
    keeps the field being typed in. A repeated line's copy listed above moves the field's row,
    which Rust moves `text-row` with.
  - The strip's controls are a row's controls, so one row component draws both kinds: a line with
    its chevron, a word with its indent and guide. `word-strip.slint`, `word-chip.slint` and
    `TimingWord` go.
  - The global's word members fold into its row ones: `words`, `picked-word` and `typing-word`, and
    the `pick-word`, `step-word` and `set-word-time` callbacks. Rust resolves a listed row to its
    line or word (`rows::Listed`), each operation's line-or-word dispatch written once there.
  - `sung-word` stays, as a listed row, beside `sung-index`: the two light at once.
- **Expanding.**
  - Lines open collapsed, and a click on a line's chevron expands or collapses it. Several can be
    open at once.
  - What is expanded is kept by line (`LineId`), so a line re-sorted by its new time takes its words
    with it. It is dropped when the editor closes.
  - Picking a word row picks that word for **Set to now**, and picking a line row picks the line.
    Collapsing a line whose word is picked hands the pick to the line.
- **Set to now's walk**, walking words, expands the line it moves into and collapses the one it
  leaves, where the walk opened it.
- **A word row's text** is its stretch of its line's text. An edit there is spliced into the line at
  the word's place and goes through the line's text rules, so the same stamps survive and the same
  edits are refused. One that would add or drop a word is refused too. A word is added in its
  line's own field, and shows as an untimed word row.
- **The sung word** lights in its row, as the sung line does in its own.
- **Structure:**

  | Where | Owns |
  |---|---|
  | `melodia-app/.../sheet/{layout,lrc/layout,ttml/layout}.rs` | `WordLayout.shown` |
  | `melodia-app/.../timing/{words,text}.rs` | `DraftWord.part`; `edit_word_text` over `edit_text`'s splice and read-back |
  | `melodia-views/src/ui/model_diff.rs` | `splice_rows` |
  | `melodia-views/.../lyrics/timing/rows.rs` | `Listed` and its dispatch, and the flat listing, each listed row a line or one of its words |
  | `timing/mod.rs` | The session's pick, expanded lines and walk, and the listed rows as last published |
  | `timing/wire.rs` | The row callbacks for both kinds, and the chevron's |
  | `melodia-ui/ui/globals/lyrics-timing.slint` | A `toggle-words(row)` callback; the word members gone |
  | `ui/models.slint` | `TimingRow` gains `depth`, `expandable` and `expanded`; `TimingWord` goes |
  | `timing-editor/timing-row.slint` | Both kinds: the chevron, or the indent and its guides; ⏹ for an end stamp |
  | `timing-editor/timing-editor.slint` | The list alone, the strip gone |

- `expand_more` and `expand_less` are already subset, so no icon scripts.
- **Docs:** the README's **Edit timing** bullet, and this doc's decisions on how words show.

Hand checks:

- a line expanded, one word stepped and one typed in its row, then collapsed
- **Set to now** walked across two lines' words, each line opening as the walk enters it
- a line re-sorted past another while expanded
- a word's spelling fixed in its own row, and a space typed inside it refused
- a TTML line with a background part, its words one step deeper
- the window narrowed with a line expanded

### Phase 3: Save and Edit Timing

- **Save and Edit Timing** appears beside **Save** in the tag editor's footer when the dialog holds
  one track with a file of its own, that track is playing, the dialog is on the Lyrics tab, lyrics
  are on, and Now Playing is open behind the dialog. The editor opens only on the sheet the panel
  holds, and only in Now Playing: the miniplayer's column holds the sheet with no editor to show.
- It runs the dialog's save, then opens the editor once the write has landed. It opens the editor
  even when nothing changed, which the commit's no-op return would otherwise skip.
- A write into the playing track's lyrics, or a rename of it, which forgets lrclib's answer,
  reloads the panel a turn of the event loop later, so the sheet still showing is the one being
  replaced. The editor waits for the reload's sheet to land, where the panel still holds the
  playing track as the write lands: elsewhere no reload comes.
- Where a sidecar, or a timed sheet from lrclib, outranks the words typed, the editor opens on
  that, which is what shows.
- **Docs:** the README's lyrics features.

Hand checks:

- the button on the playing track
- its absence on another track, on the Tags tab, over several tracks, and with Now Playing closed
- plain lyrics pasted into a track with none, the editor opening on them once the panel reloads
- the button pressed with nothing changed
- a track with a sidecar
- a failed write, which opens no editor
- Now Playing left while the write runs, no editor on return
- a title changed on a track showing lrclib's sheet, the panel looking it up again and the editor
  opening on what it finds

### Phase 4: Tests

Waits for the hand checks above and a go that names the tests.
