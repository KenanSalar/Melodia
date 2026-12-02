# TTML lyrics: Apple Music's sheets, word by word

Working doc. Delete when the last phase, Tests included, lands.

Status: **Phases 1 to 3 done, hand-checked; Phase 4 next** · Created: 2026-12-01 · Branch `feat/ttml-lyrics`, linked to
#197 (#196 still to link from its Development sidebar)

Issue [#197](https://github.com/KenanSalar/Melodia/issues/197), from the report in
[#196](https://github.com/KenanSalar/Melodia/issues/196).

> Verified **2026-12-01** against `main` at `6ca46614` (#198); roxmltree 0.21.1 (locked) and
> 0.21.2 (latest on crates.io) in the registry sources; the nori and sonora checkouts; the
> [TTML2 Recommendation](https://www.w3.org/TR/ttml2/) (§12.3.1 times, §8.2.10 `xml:space`,
> §10.3.41 whitespace) and Apple's
> [TTML lyrics delivery guide](https://help.apple.com/itc/videoaudioassetguide/en.lproj/itcd7579a252.html).

---

## What you see today

- **A file whose lyrics tag holds TTML shows the XML as lyrics**: `<?xml …>`, `<tt …>`, `<head>`
  and every other line of the file as its own plain row (#196's screenshot, an Opus file). A TTML
  written on one line is one row of XML.
- The same in Now Playing and the miniplayer's column, and Edit Tags' Lyrics tab opens on that XML.
- A `.ttml` beside the track is never read.

## What ships

- TTML in the lyrics tag (`LYRICS` in Opus, Ogg and FLAC, `USLT` in an MP3, `©lyr` in an M4A) or
  in a `.ttml` beside the track (`song.ttml`, `song.mp3.ttml`) shows as lyrics.
- Word-timed TTML lights word by word, line-timed follows line by line, untimed shows as plain
  lyrics. A word Apple splits into syllables lights as each is sung and reads as one word.
- Background vocals show after their line in parentheses.
- A long break between two timed lines shows the notes, TTML stating where each line ends.
- A TTML that doesn't read (cut short, not XML, not TTML, too long) shows no lyrics rather than its
  XML, so the store and the online lookup answer as for a track with none, and the log says why.
- A `.lrc` and a `.ttml` beside one track: the better timed shows, the `.lrc` on a tie.
- A sidecar that won't read, an old-codepage `.lrc` or a locked file included, is skipped and
  logged, so the other format or the tag shows where today the panel is empty.
- The miniplayer's column gets all of it: it mounts the same panel.

**What keeps working:**

- LRC (plain, line-timed, Enhanced) and plain lyrics, from a `.lrc`, the tag or the lookup, look
  and behave exactly as today.
- A sheet beside the track beats the tag; a timed tag beats the store and the lookup.
- Save to tag and Edit Tags write the text as it stands, so TTML saved into a file stays TTML.
- Romanization, clicking a line to seek, the panel following the song, the notes in a long break.
- The online lookup and the store of its answers.

**Also fixed here** (found validating the issue, Phase 3): Save to tag and Edit Tags' offered
sheet can read a sidecar or tag entry the panel skipped because nothing in it draws. Today that
needs a `.lrc` holding only `[ti:]`-style tags; with TTML, any broken `.ttml` does it, and Save to
tag would then write the broken XML over good lyrics in the tag.

---

## Validating the issue

- **Holds: TTML reads as plain lyrics.** `lrc::parse` finds no `[mm:ss]` stamp on any line
  (`lrc.rs:222-233`), so every line lands in `plain` (`lrc.rs:33-45`), one row per line of the
  XML. `embedded::best` parses every entry through `lrc::parse` alone (`embedded.rs:36-50`).
- **Holds: nothing new to draw.** `LyricLine.words` (`entities/lyrics.rs:14-29`) is a byte offset
  and a time per word, what #178's panel lights (`follow.rs:255-262`). TTML fills the same fields.
  `rows_for` draws the notes between a line's `end_ms` and the next line (`rows.rs:28-53`), so
  TTML's per-line `end` gives breaks with no panel change.
- **Holds: Edit Tags and the panel agree on the entry**, both through `best_tag_entry`
  (`embedded.rs:25`, `tags/open.rs:83`) and `resident_text` (`mod.rs:108-137`), once the parse
  behind them reads TTML.
- **Holds: the miniplayer** mounts the same panel; nothing there is format-aware.
- **Holds: cue sheet tracks stay out**: `read_local` hands a sheet track the store alone
  (`mod.rs:176-178`).
- **Holds: Save to tag writes the text as is**: `write_to_tag` is a `FieldEdit::Set` of the raw
  text (`mod.rs:226-238`).
- **Narrows: "every time spelling the format allows".** The issue's examples are Apple's dialect,
  not TTML's: `15.716` (an offset with no unit) and `0:15.716` (a clock time with no hours) are
  both outside TTML2's grammar (§12.3.1), whose clock time is `hh:mm:ss` and whose offset requires
  its unit. Apple's guide defines its times as SMIL clock values, `(Hours ":")? Minutes ":"
  Seconds ("." Fraction)?`, and the files Apple Music serves add the bare offset. So the reader
  takes Apple's spellings and TTML's: one to three `:` fields with an optional fraction, and a
  number with `h`, `m`, `s` or `ms`. Frames (`f`, `hh:mm:ss:ff`) and ticks (`t`) read as no time:
  they need the document's frame and tick rates, which Apple's files don't carry.
- **Narrows: TTML's own time rule doesn't apply.** In TTML a child's `begin` counts from its
  parent's; the issue's sample has `<div begin="0:15.716">` and its first word at `0:15.716`,
  which under that rule would be sung at 31.4 s. Apple writes every time from the track's start
  (its guide: "Time codes of sub-elements must be within the time codes of the parent element"),
  and the reader takes them so.
- **Narrows: "how the file is laid out never reaches a lyric".** Holds between words and at a
  line's ends: TTML's default whitespace rule (`xml:space="default"`) folds any run of spaces,
  tabs and line breaks into one space and trims each line, so one-line and indented files read
  alike. It can't hold between syllables: a pretty-printer that breaks between two spans of one
  word has written whitespace there, and that is all the file says. A full-width space (`U+3000`)
  is text, not XML whitespace, and is kept.
- **Narrows: background vocals "with the line otherwise".** The panel lights a row as one cut
  through its text (`follow.rs:261`), so a part drawn after the line can only light at or after
  the line's last word. Read here as: a background word timed after the main words lights on its
  own time, one sung under them lights with the main line's last word.
- **Narrows: the depth cap is ours and roxmltree's both.** The issue says roxmltree sets no nesting
  limit, so reading a line caps its own depth. Wider: the locked 0.21.1 recurses once per nesting
  level while parsing (`parse_element` and `parse_content` calling each other,
  `roxmltree-0.21.1/src/tokenizer.rs:584`, `:639`, `:683`), so a deeply nested tag overflows the
  stack before any walk of ours runs, and a stack overflow aborts rather than panics. 0.21.2
  (2026-10-24, latest) parses nesting in a loop (`roxmltree-0.21.2/src/tokenizer.rs:662-693`).
  The pin is 0.21.2, which moves Slint's copy too.
- **Holds: no new library ships.** roxmltree reaches every desktop target through Slint's SVG
  support (`i-slint-core` `svg` → `resvg` → `usvg` → `roxmltree`), MIT OR Apache-2.0, no NOTICE,
  so it owes no ATTRIBUTION line (ADR 6).
- **Holds: a DTD is refused by default** (`ParsingOptions::allow_dtd`, `false`), which rules out
  entity expansion beyond the five predefined entities and character references.
- **Holds: the format test in one place.** It moves into the door every parse already passes
  through (Decisions, the door).
- **Narrows: the prior-art note on sonora.** Its parser appends a span's text nodes as the file has
  them (`sonora/crates/lyrics/src/ttml.rs:130`), but every timed sheet then goes through
  `lrc::normalize` (`ttml.rs:32`), which folds each whitespace run to one space and rebuilds the
  line from its words (`sonora/crates/lyrics/src/lrc.rs:159`, `:368-406`). By reading (not run),
  no line break reaches a synced lyric. What both readers do get wrong on an indented file is a
  syllable split across lines, which is the file's own whitespace (above).
- **Wider: Save to tag can overwrite good lyrics.** `read_local` skips a sidecar or tag entry
  nothing draws from (`sidecar::read` and `embedded::read` answer `None`), but `read_local_text`
  takes its text all the same (`mod.rs:125-136`). Save to tag writes `resident_text`
  (`now_playing/lyrics/sheet.rs:94-105`), so with a broken `.ttml` beside a track and good lyrics
  in its tag, the panel shows the tag and Save to tag writes the broken XML into it. The same
  gap sits in `store::read_text` (`store.rs:152-156`) and in `lrc::is_timed`, which asks for a
  stamp rather than a sheet (`lrc.rs:182-187`), so a tag of blank stamps is offered and drawn
  as nothing (`mod_tests.rs` records it). Phase 3 holds both reads to one rule.
- **Wider: a UI string names `.lrc`.** The finder's note when a sidecar outranks a pick says
  "The .lrc file beside this track…" (`lyrics-finder-body.slint:110`), wrong for a `.ttml`.
- **Joins the random-input checks** (#187): a sweep is a test, so it lands in the Tests phase.

---

## Decisions

### The door: one place that tells the formats apart

- `library::lyrics::sheet` takes any lyrics text to a sheet: `parse(text, source)`,
  `parse_file(text, source, file)`, `is_timed(text, source)` and `best(entries)`. Every parse in
  the lyrics module goes through it (sidecar, tag, store, lookup, finder), so no caller asks which
  format it holds, the contract its `//!` states. The lookup's directories answer only LRC, so
  routing them through it costs a prefix test and changes nothing they answer.
- TTML is text that opens, past a BOM and whitespace, with `<?xml` or `<tt`. Anything else is LRC
  as today. Text that opens so and then isn't a TTML document (not XML, or a root other than TTML's
  `tt`) is a TTML that didn't read.
- `ttml::parse` returns `Result<Option<Lyrics>, ttml::Error>`, pure and IO-free as `lrc.rs` is.
  `Error` derives `thiserror::Error`, its XML variant keeping roxmltree's error as its `#[source]`,
  since `error::describe` takes a `&dyn std::error::Error` (`error.rs:195`). `sheet::parse` logs
  an `Err` at `warn` through `describe`, naming the source it was handed and what was wrong (not
  XML, with roxmltree's line and column; not TTML; too long; nested too deep), never the text, and
  answers `None`. `sheet::parse_file` names the sidecar's file in its place, so a library's log
  says which track's file is broken, as a sidecar that won't open already does.
- `best` moves from `embedded.rs` with its rule unchanged: word times over line times over plain,
  the first on a tie, an entry nothing parses from last. It takes entries already parsed, lazily,
  so each caller parses as it logs: the tag's entries through `parse`, the two sidecars through
  `parse_file`.

### Reading a document

- **The caps.** Text past `MAX_TTML_BYTES` (512 KiB) is refused before roxmltree sees it (TTML
  has no repeat to amplify, unlike LRC's chorus), and `ParsingOptions::nodes_limit` at
  `MAX_TTML_NODES` (32,768) bounds the tree itself, the byte cap saying nothing about how densely
  nodes pack (`<a/>` is one every four bytes). roxmltree's `NodesLimitReached` reads as "too long".
  Measured 2026-12-02, roxmltree 0.21.2 alone in release, `/usr/bin/time -v` peak RSS above a
  2.2–2.5 MB baseline:
  - a dense Apple-shaped song (110 lines of 10 words, a third split into syllables, background
    vocals every fourth line, a translation and a word-timed transliteration per line, indented):
    206 KB, 9,947 nodes, +1.1–1.4 MB;
  - 512 KiB of `<a/>x`: stopped at the node cap, +2.9 MB (all 209,712 nodes uncapped, +14.9 MB);
  - 512 KiB of attributes, which `nodes_limit` doesn't count: 101,600 on 4,066 nodes, +7.9 MB.
    At 1 MiB the same is +15.4 MB, which put the byte cap at 512 KiB rather than the 1 MiB first
    proposed.

  An Apple-shaped file reaches the byte cap near 25,000 nodes, so the node cap binds only on
  markup denser than lyrics are written.
- **Lines.** Every `p` under `body`, in document order, whatever `div`s hold it, then a stable sort
  by start as LRC's timed lines take. A `p`'s start is its `begin`, else its first timed word's.
  A `p` with no text after folding is dropped, as LRC's timed path drops a blank line
  (`close_at_blanks`, `lrc.rs:166-180`), so the panel never centres on an empty row.
- **Elements** are matched by TTML's namespace and local name, so a `tt:`-prefixed file reads too.
  `itunes:timing` is matched by its local name alone: the files Apple Music serves bind `itunes`
  to `http://music.apple.com/lyric-ttml-internal`, Apple's guide to
  `http://itunes.apple.com/lyric-ttml-extensions` under any prefix, and roxmltree 0.21 matches a
  bare attribute name whatever its namespace (`lib.rs:1142-1145`).
- **The walk inside a line** is recursive and capped at `MAX_LINE_DEPTH` (8) elements below the
  `p` (Apple nests two: a background `span` holding word `span`s); past it the document is refused
  and logged, never cut silently. Text nodes and `span`s count, a `br` is a space, any other
  element is skipped, and so is a `span` whose `ttm:role` starts `x-translation` or `x-roman`
  (an inline gloss some tools write).
- **Words.** A `span` with a `begin` and no timed `span` inside it is one word, all its text, its
  stamp at the byte its first character lands on; one holding timed spans gives way to them. Text
  before the first stamp lights with the line. A span with no text after folding sets no stamp,
  and one whose `begin` doesn't read keeps its text, untimed.
- **Validity** is #178's: a line keeps its word times only if they run in order (equal is fine)
  and none comes before the line's start; otherwise it lights whole. LRC's third test, nothing
  past the next line's stamp, is left out: Apple's lines overlap where a held note or a background
  part runs on, its guide letting two singers' timings overlap, and the panel stops lighting a
  row once the next starts anyway.
- **End.** A `p`'s `end`, else its last timed word's `end`, is the line's `end_ms`. An end before
  the line's start or its last word stamp is no end, as LRC's `Pace::new` drops one out of order
  (`lrc.rs:125`): `rows_for` would otherwise open the notes row (`rows.rs:35-39`) while words are
  still to light. A line ending past the next one's start draws no break, `rows_for` needing a
  positive gap.
- **Timed or not.** A sheet with any timed line keeps only those, as LRC's does, which is what
  `LyricLine` promises (`at_ms` is `None` only for a sheet with no timing). The times present
  decide, as `Lyrics::timing` decides for LRC, except that `itunes:timing="None"` on the root reads
  as plain whatever times it carries: the file says so, and lines all stamped at one time would
  otherwise light together.
- **Not read:** `head` (translations, transliterations, songwriters), `ttm:agent` (duet sides),
  `xml:space="preserve"`.

### Background vocals

- A `span` with `ttm:role="x-bg"` (TTML's metadata namespace) is held apart and drawn after the
  main text, each in parentheses unless its text already opens and closes with them. Apple's guide
  puts it first in the `p` when it starts before the main vocals, last otherwise, and writes the
  parentheses into its text; a `p` of background alone reads as its own line.
- Its word stamps follow the main ones; a stamp earlier than the one before it is raised to it, so
  a background word sung under the line lights with the line's last word and one sung after lights
  on time. An added opening parenthesis takes its first word's stamp, or `lit_until`
  (`follow.rs:257-263`) lights it with the main line's last word.

### Times

- One to three `:`-separated digit fields (`ss`, `m:ss`, `h:mm:ss`), the last taking a `.`
  fraction; or a plain number with an optional fraction and a unit, `h`, `m`, `s` or `ms` (`ms`
  tested before `s`, whose strip leaves `450m`), so `1:02.5s` reads as nothing. Checked
  arithmetic; an overflow, a sign, a fourth field (frames) or a unit of `f` or `t` reads as no
  time, never as a wrong one.
- A unit's fraction counts in that unit, TTML2's offset being `time-count fraction? metric`:
  `1.5m` is 90 s and `250.5ms` is 250 ms.
- `digits` and `thousandths` are `pub(super)` in `lrc.rs` and serve both grammars. `thousandths`
  reads thousandths of its unit, so under `h`, `m` or `ms` its result is scaled by the unit, never
  added as milliseconds.

### Sidecars

- Candidates `song.lrc`, `song.mp3.lrc`, `song.ttml`, `song.mp3.ttml`. Within a format the first
  non-blank one that reads wins (below); across them `sheet::best`, the `.lrc` on a tie. So a
  track with only readable `.lrc`s reads exactly as today.
- A `.ttml` that doesn't parse leaves the `.lrc` beside it to show, or with none falls through to
  the tag, as a `.lrc` that doesn't parse does today.
- A sidecar of either format that won't read (not UTF-8, locked, unreadable) is logged and counts
  as absent, as a blank one does, so the next name, the other format or the tag shows. Today any
  sidecar that won't read fails the whole read, and with both formats read to compare them a
  UTF-16 `.ttml` (XML allows it; Apple's guide wants UTF-8) would hide a good `.lrc`, an
  old-codepage `.lrc` a good `.ttml`, and an unreadable `.ttml` the tag. A sidecar is the user's
  own file, so its failure is theirs to read in the log rather than a reason to show nothing.

### Text reads answer what draws

- `sidecar::read_text` and `embedded::read_text` answer an entry only where `sheet::best` parsed a
  sheet from it, as `read` does, and `store::read_text` only text that parses, as `store::read`
  does.
- `sheet::is_timed` becomes a parse that comes back synced, the question `read_local` asks
  (`Lyrics::is_synced`), and `lrc::is_timed` and `ttml::is_timed` go. Phase 1's `is_timed` still
  asks `lrc`'s, so Phase 1 changes nothing. Phase 2's sends TTML to `ttml::is_timed`: asking
  `lrc`'s, a timed TTML tag reads as untimed, so `read_local_text` offers a stored timed answer
  instead, and Save to tag writes that LRC over the TTML the panel shows (#196's own case, where
  the tag read as plain and the lookup answered). It takes the source, as `parse` does, and is
  handed only text a read already parsed, so it logs nothing a second time.
- So `resident_text` (Save to tag, Edit Tags' offer) names the sheet the panel shows.
  `best_tag_entry`, the Lyrics field's content, still answers an entry nothing parses from: the
  field shows what the tag holds.

---

## Prior art

Read for shape. nori is AGPL-3.0-or-later and sonora GPL-3.0-or-later; the grammar is small enough
to write against the decisions above, so nothing is copied. rox, termusic, Strawberry and fooyin
read no TTML.

- **Detection.** sonora takes a BOM, then `<tt` or `<?xml`
  (`sonora/crates/local/src/tags.rs:135-136`), the test taken here. nori sends anything opening
  `<` to TTML (`nori/crates/lyrics/src/json.rs:333-342`) and takes every `p` by local name
  (`nori/crates/lyrics/src/formats.rs:356`), so any XHTML reads as lyrics: not copied, the root is
  checked here.
- **Times.** nori's `clock` (`formats.rs:202-223`) is the grammar taken: Apple's and TTML's
  spellings, frames and ticks refused, a unit only after a plain number. sonora strips a trailing
  `s` and sums base-60 places (`ttml.rs:216-226`), so `450ms` fails, `hh:mm:ss:ff` reads as a wrong
  time and a negative clamps to zero: not copied.
- **Whitespace.** nori folds each run, line breaks included, into one space and trims the line
  (`append`, `formats.rs:232-242`; `finish`, `:52-55`), the rule taken. Its runs are
  `char::is_whitespace`'s (`:234`), which takes in `U+3000` and `U+00A0` too: not copied, the fold
  here being over XML's four (space, tab, CR, LF; TTML2 §10.3.41).
- **Words.** nori makes a timed span with no timed span inside it one word of all its text
  (`formats.rs:267-271`) and keeps a span whose `begin` doesn't parse as untimed text
  (`:266-273`), both taken. sonora drops that span's text (`ttml.rs:140`, `:167`), places an
  untimed line at 0 s (`:93-96`) and reads a line-timed file with no `end`s as plain (`:27-29`):
  not copied.
- **Background vocals.** nori keeps them as a separate backing line (`formats.rs:263`,
  `:284-297`); sonora brackets a lane unless it already holds a parenthesis (`lrc.rs:168-193`),
  the shape taken, the panel having one cut per row. sonora drops untimed background text
  (`ttml.rs:193-197`): not copied.
- **Limits.** nori caps input at 2 MiB (`formats.rs:344`) and stops its walk at depth 16 (`:248`),
  dropping deeper content silently, and returns an empty sheet on a parse error with nothing
  logged (`:347`). Both caps are taken as refusals that log. sonora has no cap and an unbounded
  recursive walk (`ttml.rs:142`, `:152`): not copied. nori locks roxmltree 0.21.1, whose own parse
  overflows the stack on deep nesting before its depth cap applies.
- **Also not copied:** nori's rule that a sheet whose lines share one start is untimed
  (`formats.rs:59-61`), which `itunes:timing="None"` answers without the misfire.

## What this does not do

- Apple's translations and transliterations, and inline `x-translation`/`x-roman` spans (a later
  issue could fill the gloss line from them).
- Which singer has a line in a duet; the songwriters.
- TTML from the online lookup: the directories answer LRC.
- Cue sheet tracks, whose tag states the whole disc.
- Frames and ticks; a parent-relative `begin`.

---

## Structure

| File | Owns, after this | Lines today |
|---|---|---|
| `Cargo.toml` | `roxmltree = "0.21.2"`, the comment saying Slint already builds it and why 0.21.2 is the floor; `roxmltree = { opt-level = 3 }` in `[profile.dev.package]`'s "Per track" block, as a dependency run per track | |
| `melodia-app/Cargo.toml` | `roxmltree.workspace = true`, `library::lyrics::sheet::ttml` and nowhere else | |
| `melodia-app/src/library/lyrics/sheet/mod.rs` (new) | the door: which format, `parse`, `parse_file`, `is_timed`, `best`, `Entry::text_if_drawn` (the one home of "only text that parsed"), the log for a TTML that didn't read; its grammars as private children, so nothing else in `library::lyrics` can name one | 43 |
| `melodia-app/src/library/lyrics/sheet/ttml.rs` (new) | the TTML grammar: the prefix test, the cap, the walk, background vocals, times, `Error` | |
| `melodia-app/src/library/lyrics/sheet/lrc.rs` | the LRC grammar only; `//!` no longer claims the "no caller asks" contract; `is_timed` gone (Phase 3) | 324 |
| `melodia-app/src/library/lyrics/embedded.rs` | the tag's reads over `sheet::best` | 31 |
| `melodia-app/src/library/lyrics/sidecar.rs` | both formats' candidates, the choice between them | 45 |
| `melodia-app/src/library/lyrics/mod.rs` | `read_local_text` through `sheet::is_timed` | 254 |
| `online.rs`, `store.rs`, `finder.rs` | `sheet::parse` in place of `lrc::parse`; `store::read_text` only text that parses (Phase 3) | 97, 245, 172 |
| `melodia-core/src/entities/lyrics.rs` | `LyricsSource::Sidecar`'s doc | 189 |
| `melodia-ui/ui/components/dialog/lyrics-finder-body.slint` | the sidecar note, format-neutral | |

`ttml.rs` is the only file of any size, well under 800.

**Duplication collapsed first:**

- Seven direct calls into `lrc` (`lrc::parse` in `sidecar.rs`, `embedded.rs`, `online.rs`,
  `store.rs`, `finder.rs`; `lrc::is_timed` twice in `mod.rs`) become the door's (Phase 1).
- `best` leaves `embedded.rs` for the door, so the tag's entries and the sidecar's two formats are
  chosen by one rule (Phase 1, used by sidecars in Phase 3).
- `read_local` and `read_local_text` stop disagreeing on an entry nothing draws from, and
  `lrc::is_timed`, the second question about timing, goes (Phase 3).

---

## Phase 1: The door (no TTML; nothing visible)

- [x] `sheet.rs` with `parse` and `is_timed` over `lrc` alone, and `best` moved from `embedded.rs`
      taking the source; the seven call sites through it.
- [x] Docs: `lrc.rs`' `//!` hands the "no caller asks which format" contract to `sheet.rs`' `//!`;
      `embedded.rs`' `//!` names `sheet::best` as the choice.
- [x] `lrc` moved under `sheet/` as a private child, `lrc_tests.rs` with it, so only the door can
      name a grammar and Phase 2's `ttml.rs` lands beside it.

**Gate:** fmt, clippy, the suite, unchanged.
**Hand check:** none; LRC behaviour is the suite's.

## Phase 2: Reading TTML (`Cargo.toml`, `melodia-app`)

- [x] Re-check roxmltree's latest on crates.io; pin it in `[workspace.dependencies]` and
      `melodia-app`; `Cargo.lock` moves usvg's copy with it (one copy in the graph). Add it to
      `[profile.dev.package]`'s "Per track" block.
- [x] `ttml.rs`: the prefix test, the caps, the parse with `allow_dtd` off and `nodes_limit` set,
      the walk, background vocals, times, `Error`; the door dispatches and logs.
- [x] `sheet::is_timed` dispatches too, TTML to a silent `ttml::is_timed` (Text reads answer what
      draws).
- [x] Measure the caps: a scratch crate in the scratchpad, roxmltree alone, `/usr/bin/time -v` over
      a cap-sized document of empty elements and over the #196 file (or an Apple sample), and the
      latter's node count. Records the peaks here and settles `MAX_TTML_BYTES` and
      `MAX_TTML_NODES`.
- [x] Docs: `README.md`'s lyrics lines (18, 163, 165) name TTML from the tag; `ttml.rs`' `//!`
      (Apple's dialect: absolute times, the whitespace rule) and the constants' docs.

**Gate:** fmt, clippy, the suite, and `cargo audit --deny unsound --deny unmaintained` clean for
the bump, as CI runs it (`.github/actions/cargo-audit/action.yml`).
**Hand check:** #196's TTML in an Opus tag lights word by word; a broken one shows nothing and
logs why.

## Phase 3: Sidecars, and text reads that match the panel (`melodia-app`, `melodia-core`, `melodia-ui`)

- [x] `sidecar.rs`: the four candidates, first non-blank per format, `sheet::best` between them;
      a sidecar of either format that won't read logged and read as absent.
- [x] `sidecar::read_text`, `embedded::read_text` and `store::read_text` answer only text that
      parsed; `sheet::is_timed` a parse that comes back synced, `lrc::is_timed` and
      `ttml::is_timed` deleted.
- [x] The tests this phase breaks, fixed in it: `mod_tests.rs`' blank-stamps case pins the
      disagreement this removes and turns to pin the one rule, and `sidecar_tests.rs`' three
      `candidates` cases take four names. `lrc_tests.rs`' `is_timed` case goes with its subject,
      and its sweep stops calling it. `embedded_tests.rs`' unread-entry cases stand, since
      `best_tag_entry` is unchanged.
- [x] The finder's sidecar note reworded format-neutral ("The lyrics file beside this track…"),
      then `scripts/update-translations.py` and all fifteen catalogs filled, no empty `msgstr`, no
      `#, fuzzy`.
- [x] Docs: `sidecar.rs`' `//!` and `candidates`' doc; `LyricsSource::Sidecar`; `README.md` lines
      18 and 165 name a `.ttml` beside the track.

**Gate:** fmt, clippy, the suite (`translations.rs` holds the catalogs).
**Hand check:** a `.ttml` beside a track; a `.lrc` and a `.ttml` together, both orders of timing;
a broken `.ttml` beside a track with good tag lyrics, then Save to tag leaves the tag as it was.

## Phase 4: Tests

### Hand tests

In the dev data folder, each against `main` where it should match.

- [ ] #196's lyrics (the reporter's file, or its tag pasted as text) in an Opus, a FLAC, an MP3
      and an M4A.
- [ ] Line-timed and untimed TTML; background vocals before the line, after it and on a line of
      their own; syllable spans; one file on a single line and the same indented.
- [ ] A `.ttml` beside the track under both names; beside a `.lrc`; a UTF-16 one beside a `.lrc`;
      an old-codepage `.lrc` beside a `.ttml`, and alone over lyrics in the tag.
- [ ] A `.ttml` that won't open (`chmod 000`) beside a track with tag lyrics: the tag shows, and
      the log names the file (`lyrics: <path>/song.ttml didn't read: …`).
- [ ] A broken TTML (cut off mid-tag) in the tag and beside the track, the lookup on and off: the
      `.lrc` beside it or the tag still shows, and the log line names the sidecar's path, or
      `Tag TTML` for the tag.
- [ ] Japanese or Korean lyrics (romanization, the full-width space).
- [ ] The miniplayer's column; Edit Tags' Lyrics tab and its offer; seeking into the middle of a
      line; clicking a line; the notes in a long break.
- [ ] LRC (plain, line-timed, Enhanced) from a `.lrc`, the tag and the lookup, as on `main`.

### Tests

- [ ] On a go naming them, after the hand tests.

---

## Cross-cutting

- Every phase: `cargo fmt --all`, `cargo clippy --all-targets --locked --workspace -- -D warnings`,
  `cargo test --locked --workspace`, then `code-style.md`'s comment audit.
- Memory: one parse per text read (each sidecar format, each tag entry), and the editor's offer
  parses its tag entry and stored text again in `sheet::is_timed`; each is freed before the next,
  and the resident sheet is the same shape as LRC's. Phase 2's measurement covers the transient.
- No ADR: the reasons live at their anchors.
- #196 isn't linked to the branch: link it from its Development sidebar, or link the PR there.

## Open questions

None.
