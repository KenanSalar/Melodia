# Crossfades from where the music ends, and Automatic ReplayGain

Working doc. Delete when the last phase, Tests included, lands.

Status: **Phase 4 done, hand-checked; Phase 5 (Tests) next** · Created: 2026-12-03 · Branch
`feat/crossfade-silence-auto-replaygain`, linked to #188

Issue [#188](https://github.com/KenanSalar/Melodia/issues/188). Its suggested phases are replaced
by the ones below.

> Verified **2026-12-03** against `main` at `27e0498a` (#201); the nori, fooyin, Strawberry, rox
> and termusic checkouts; ffmpeg's `silencedetect` reference (Context7); the
> [autocue](https://github.com/Moonbase59/autocue) README and presentation; MPD's `replaygain
> "auto"` commit and docs; Roon's Volume Leveling article; the Symfonium and foobar2000 threads
> on their automatic modes.

---

## What you see today

- **With Crossfade on**, the fade starts the set time before the file ends (`should_crossfade`,
  `crossfade.rs:306-325`, timed against the database duration at `handlers.rs:201-208`). A song
  ending in seconds of silence fades that silence into the next song, so the gap a crossfade is
  there to close is heard in full.
- **The next song starts from its first sample** (`decks.rs:188`), so its own leading silence is
  heard under the fade too.
- **ReplayGain offers Track and Album** (`RgModePicker`, `replaygain-controls.slint:22-28`), Album
  the default (`replaygain.rs:23`). Album keeps an album's quiet tracks quiet, right for an album
  in order and wrong for a shuffled queue; Track is the reverse, and switching is by hand.

## What ships

- **A crossfade ends where the outgoing song's music ends**: the fade lands on the music, and the
  silence after it is never played.
- **The incoming song starts where its music starts**, its leading silence skipped, and its
  position reads from there.
- **Silence is quiet enough for long enough**, not digital zero, so a tail of hiss or room tone
  counts.
- **A switch in the Crossfade card**, "Skip silence between tracks", on by default.
- **A third ReplayGain mode, Automatic**: album levels while an album plays in order, track
  levels everywhere else. The Settings row says what it does. Album stays the default.

**What keeps working:**

- A crossfade between songs with no silence at their ends times and sounds exactly as today; the
  pinned crossfade fingerprint stays byte-identical, which is the proof.
- Every gapless change of track, same-album skips and cue-sheet joints included.
- A manual crossfade (Next with the crossfade-on-skip switch) starts the next song from its top.
- Track and Album behave as now, a missing album gain still falling back to the track's.
- With every effect off, output stays bit-perfect: nothing is scanned unless a crossfade is due.
- The audio thread: nothing new runs on it, so the allocation test stands unchanged.

---

## Validating the issue

- **Holds: the wait is over.** #185 closed 2026-11-29, its fingerprints and allocation test in
  `crates/melodia/tests/`.
- **Wrong: "Phase 1 updates [the crossfade's fingerprint]".** The pinned case calls
  `begin_crossfade` directly, mid-track, over a fixture with no silence in it
  (`effect_fingerprints.rs:249-261`, `common/signal.rs:39-41`), so neither the monitor's timing
  nor a skip reaches it. It must stay byte-identical; the silence cases are new pins, in Tests.
- **Holds, and cheaper than it looks: the outgoing track already stops where its ramp lands.**
  `Decks::crossfade_to` arms the outgoing deck with `end_on_complete` (`decks.rs:170-191`) and
  `EqSource` ends the source once the ramp completes (`equalizer.rs:375-377`). Timing the fade
  against the music's end therefore cuts the silent tail with no change to the decks, the mixer
  or the audio thread.
- **Narrows: "once the next song is staged".** A crossfade stages nothing: the next file is
  opened at fade start (`begin_crossfade`, `backend/mod.rs:402-423`), and only the reopen probe
  touches it earlier (`next_needs_reopen`, `handlers.rs:236-254`). The scan starts on the poll
  after a crossfade turns eligible instead, on its own thread, the probe's answer cached outside
  the state lock being the model.
- **Holds: nothing new in the database.** The scan reads a bounded span at each end while the
  song plays.
- **Holds: a hidden track after a gap is out of scope and safe.** The tail scan finds the hidden
  track's music near the file's end, so that crossfade lands as today.
- **Narrows: "the check that already lets a crossfade skip same-album neighbours answers the
  second".** `same_album` compares album title and *track* artist (`crossfade.rs:87-91`), so a
  various-artists album never matches (`crossfade_tests.rs:231-238`), and it ignores order. The
  album gain Automatic would pick belongs to the album by `album_id`: a measured pair counts only
  on its own album (`MATCHING_MEASUREMENT`, `queries/loudness/mod.rs:44`), and an album is its
  name and album artist (`upsert_album`, `upserts.rs:346-351`). `TrackSummary` carries no
  `album_id` (`track.rs:23-49`); Phase 1 adds it.
- **Decided: an album in its own order, not any same-album neighbours.** With neighbours alone, a
  shuffled album keeps album levels, about half its adjacent pairs ascending, which is the case
  the issue's own hand test expects to flip. See Decisions.
- **Holds: Album stays the default, and a downgrade is safe.** An unknown token reads as Album
  (`RgMode::from_settings_str`, `replaygain.rs:65-70`), so an older build reading `"auto"` plays
  Album.
- **Narrows: the skip applies to automatic crossfades.** The next track's start is measured for
  the queued next only; a manual fade, or a pick, starts from the top as today.
- **Settled: the switch ships on.** The issue names no setting; the live-release rule would ship
  it off. Kenan's call (2026-12-03): a switch, default on, since only users who turned Crossfade on
  hear the difference.

---

## Prior art

Read for mechanism; nothing is lifted. nori shares Melodia's AGPL-3.0-or-later, the rest are GPL
or C++.

- **nori, the only player doing both.**
  - Silence trim: 100 ms RMS blocks against an absolute −55 dBFS, first and last loud block
    (`crates/player/src/automix/loudness.rs:5-11`, `:189-195`). The fade ends at the outgoing
    music's end and the incoming starts at its `silence_start_ms`, capped at a third of its length
    (`automix/plan.rs:297`, `:209-215`).
  - Automatic gain: `GainMode::Auto` (`crates/player/src/policy.rs:109`) through `in_album_order`
    (`crates/player/src/transitions.rs:49-70`): shuffle off, same `album_id`, no step back in disc
    or track, either neighbour qualifying, missing numbers not breaking a run.
  - **Not copied:** the mono mid it measures (`(l + r)`), where antiphase content cancels and
    reads as silence; an absolute floor only, which eats a quiet recording's pianissimo; no
    minimum length at the ends; whole-song analysis stored in SQLite, so a first play gets a blind
    fade; analysis and database reads on its engine thread; its plain crossfade ignoring all of it
    (`crates/automix/src/planner.rs:201`).
- **fooyin.** A live Skip Silence DSP, peak over 256 frames, −60 dB, 5 s minimum
  (`src/core/engine/dsp/skipsilencesettings.h:25-30`). Its automatic gain is the shuffle flag
  alone (`replaygainprocessor.cpp:55-58`).
  - **Not copied:** the shuffle-only rule, which gives album levels to a playlist of singles in
    order; a peak detector, where one click breaks a silence; a pending-silence buffer that grows
    with the gap.
- **Strawberry, rox, termusic.** No silence detection and no automatic mode. Strawberry's
  crossfade fires off a one-second poll with fudge constants (`src/engine/gstengine.cpp:691-708`),
  not worth a look.
- **Outside the players.** autocue sets silence relative to the track's loudness (−42 LU under its
  integrated loudness, momentary loudness over 400 ms windows every 100 ms); ffmpeg's
  `silencedetect` defaults to −60 dB for 2 s. MPD's `auto` is the shuffle flag, like fooyin's; Roon's
  Auto takes album levels between adjacent tracks of one album; Symfonium decides by how playback
  started, which Melodia's queue doesn't record (`queue/mod.rs:110-122`).

---

## Decisions

### Automatic ReplayGain

- **The rule.** A track takes album levels on Automatic when shuffle is off and it continues an
  album run with the track before it or the one after it in play order. Two tracks continue a run
  when both carry the same `album_id` and the later doesn't step back: a known lower disc, or a
  known lower track on the same disc, breaks it, and a missing number doesn't. Either neighbour
  counts, so a run's first and last tracks get album levels too.
- **Why order and shuffle both.** The album gain exists to keep an album's levels as sequenced;
  out of sequence that context is gone, and a quiet interlude reads as a level drop. Shuffle alone
  misreads singles played in order; neighbours alone misread a shuffled album.
- **Neighbours** are the queue's rows either side in play order (`QueueState::neighbours`),
  wrapping under either repeat mode as the window does, repeat-one's next being the playing row,
  their records from the `TrackWindow` (two behind, three ahead), read under the state lock. The
  second one behind is there for Previous: the row it lands on starts at once, and its own earlier
  neighbour has to be held already.
- **Decided once per start.** A start (`play_track_inner`, the crossfade) and the late gapless
  preload (`staged_next`, inside `evaluate_playing_tick`) decide through
  `PlayerState::automatic_pair_at`, and every bake goes through `TrackReplayGain::new`, which takes
  the pair. A seek and a resume (`resume_track`: a replay after a released pause, a replace's undo)
  re-bake the pair the track started with (`SeatedStart.automatic_pair`), and `StagedTrack`
  carries the staged one to the gapless advance. A queue edit or a shuffle toggle mid-song reaches
  the next track, never the playing one: a level step mid-song is worse than one track at the
  other level.
- **A jump fetches its neighbours.** `queue_skip_to_index` fetches the records of the window
  around the picked row (`QueueState::window_ids_around`) before it starts, so a row far from the
  playing one still finds its neighbours.
- **The shape.** `RgMode::Automatic`, settings token `"auto"`, chip index 2. `TrackReplayGain`
  carries the pair Automatic takes for its track, an enum naming the pair rather than a `bool`,
  Track where no queue context exists (a station). `compute_linear_gain` resolves the mode to a
  pair through one method on `RgMode`, the fallback to the other pair unchanged. The mode stays
  the shared control and the pair the baked value, the split ADR 10 argues.

### Where the music ends and starts

- **The measure.** 100 ms blocks of mean square per channel, the loudest channel deciding: a mono
  mix cancels antiphase content and would read it as silence.
- **The floor.** The lower of an absolute −55 dBFS and 42 dB under the track's own loudness,
  where its ReplayGain track gain gives one (the −18 LUFS reference less the gain). The absolute
  floor lets hiss and room tone on a loud master count as silence; the relative one keeps a quiet
  recording's pianissimo above the floor. Compared in the mean-square domain, so no logarithm per
  block.
- **Long enough.** The quiet stretch at an end counts only from `MIN_SILENCE` (500 ms to start);
  anything shorter answers `None`, which is today's timing.
- **Conservative bounds.** The music ends at the end of the last audible block and starts at the
  start of the first: a bound can only leave silence in, never cut music.
- **Bounded spans.** The end scan decodes the last `SCAN_SPAN` (30 s to start) before the decoded
  end; the start scan reads from the top and stops at its first audible block or at `SCAN_SPAN`.
  A span quiet throughout answers `None`: the music's edge lies outside it, and a guess could cut
  a quiet passage.
- **The timeline.** Both scans open through `FileDecoder::open_track`, trimmed and cue-relative,
  the deck's own clock, and the end scan seeks with `try_seek` (`file_decode.rs:453`) before any
  `DecodeAhead`, which refuses a seek (`decode_ahead.rs:158-159`). No stated length
  (`total_duration`, `:449`) answers `None`.
- **The starting values held** against 227 library tracks at the end of Phase 3 (see its
  record); each constant's doc says what it guards, not its value.

### When and where the scan runs

- **Asked by the monitor ahead of the exec lock, the poll after a crossfade turns eligible.**
  `evaluate_playing_tick` already decides eligibility under the lock, so `PlayingTick::fade_tracks`
  hands out the playing and the next record while a crossfade between them is eligible, and the
  `Monitor` keeps them for the next poll's asks as it keeps `staged`: eligibility is derived once
  and the asks read no state of their own. A key a cell doesn't hold starts a job and answers "not
  yet"; the next polls read it once it lands.
- **One cell per end**, each keyed on the `TrackAudio` it measured (path and cue span): the
  playing track's end (Phase 2), the next track's start (Phase 3). Nothing else is kept.
- **A detached named thread per job, `silence-scan`**, as `DecodeAhead` spawns its feeder
  (`decode_ahead.rs:94-95`). Not the loudness pool, which runs at background priority and may be
  mid-album while a fade waits; not `spawn_blocking`, the work being a CPU-bound decode. A newer
  ask flips the running job's stop flag, read per block as `loudness::read` reads its own.
- **Not ready in time is today's timing**, never a wait: a seek to near the end, a slow disk.
- **A `debug!` line per scan**, naming the file, what it found and its wall time, for the by-ear
  pass and for a slow-disk report.
- **Memory**: one decoder and one block buffer per running job, at most one per end, nothing per
  track after it.

### Timing the fade (Phase 2)

- **`crossfade::fade_end`** is the one home of which end a fade is timed against: the music's end
  where the scan found one and the play head hasn't passed it by `MIN_FADE_MS`, the track's
  duration otherwise, so a seek into a silent tail plays it out as today.
- **`should_crossfade` keeps its signature**, handed that end; `BackendSnapshot` carries the scan's
  answer, so `evaluate_playing_tick` stays pure. `build_crossfade_actions` re-verifies as now.
- **The answer carries the track id it was asked for** (`MusicEnd`), used only while that track
  still plays: the ask is about the last poll's record, and a start since would otherwise time a
  fade on another track's end.

### Starting the next track past its silence (Phase 3)

- **`CrossfadeDecision` carries the start with the track id it was measured for**
  (`incoming_start: Option<MusicStart>`); `build_crossfade_actions` keeps it only while `peek_next`
  is still that id, else the next starts from the top. `MusicStart` lives in `crossfade.rs` with
  the decision, and `MusicEnd` moved beside it.
- **`begin_track(.., Some(start))`**, so the state's position, the bar and the scrobbler read from
  the skip; its clamp to 500 ms before the end holds. `SeatedStart.music_start_ms` keeps the
  skip, so Previous counts its restart window from it rather than from the file's top. A resume
  carries it as it carries the pair (`resume_track`, a replace's undo); a seek or a restart clears
  it, everything before the skip being in reach again.
- **The start reaches the deck**: `PlayerAction::BeginCrossfade` and `begin_crossfade` carry it in
  the `TrackStart` `play_media` takes; both open through `PlaybackEngine::open_from`,
  which seeks before `DecodeAhead::start`, a refused seek logging and starting from the top.
  `Entry::Fade` carries where the source stands to `start_track`, whose blocked-fade fallback cuts
  at that same start, and `Decks::crossfade_to` anchors the incoming clock at it.

### The switch (Phase 4)

- **`CrossfadeFlags.crossfade_skip_silence`**, default `true` through the struct's `Default`, so a
  `settings.json` without the key reads on.
- **The same path as `crossfade_skip_same_album`**: a `CrossfadeShared` atomic and snapshot field,
  the engine and `library::playback` setters, the persist setter in `library/settings/crossfade.rs`,
  the boot seed in `state/mod.rs:386-390`, the `settings.slint` property and callback, the seed and
  `toggle_binding` in `playback_settings.rs`, and a `SettingRow` under "Except on the same album"
  whose label and description are declared once and read by `row-visible`.
- **Off means no scan**: the gate sits ahead of the ask, so fades time and start as today and no
  thread is spawned.
- **Icon** `content_cut`, already in `scripts/icons.txt`.

---

## Structure

| File | Owns |
|---|---|
| `melodia-audio/src/silence.rs` (new) | Where a file's music ends and starts: the bounded decode, the blocks, the floor, the minimum, `music_end` and `music_start` |
| `melodia-engine/.../engine/silence_scan.rs` (new) | The two cells, their keys, the job thread and its stop flag, the asks the monitor makes |
| `crossfade.rs` | `fade_end`, `MusicEnd` and `MusicStart`, `CrossfadeDecision.incoming_start`; `CrossfadeShared` grows the switch |
| `handlers.rs` | `PlayingTick::fade_tracks`, asking, and handing the answers to `evaluate_playing_tick` through `BackendSnapshot` |
| `transport.rs`, `backend/mod.rs`, `decks.rs` | The incoming start, from the decision to the deck clock |
| `replaygain.rs` | `RgMode::Automatic`, `GainPair`, `TrackReplayGain::new`, the album-order rule (`PlayOrder`) |
| `transport.rs` | The pair's one decision (`automatic_pair_at`), the seated pair a seek or a resume re-bakes, `StagedTrack` |
| `queue/mod.rs` | The rows either side of a slot in play order, the window around a row a jump lands on |
| `TrackSummary` + `queries/track/columns.rs` + `rows/track.rs` | `album_id`, projected and decoded |

**Collapsed first, in the phase that needs it:**

- **The three gain bakes** go through `TrackReplayGain::new(track, pair)` in place of the
  `From<&TrackSummary>`, so none can skip the pair (Phase 1).
- **`loudness::fill_block`** became `FileDecoder::fill_block`, taking the frame count, before the
  scan was its second caller (Phase 2).
- **`music_end`'s block loop** became `silence.rs`'s `Blocks` reader before `music_start` walked
  it too (Phase 3).
- **`play_media`'s open-and-seek** became `PlaybackEngine::open_from` before `begin_crossfade`
  called it too (Phase 3).
- **The seated pair and music start** became `SeatedStart`, and three copies each of the
  next-record lookup and the length clamp became `PlayerState::next_record` and `duration_ms_of`
  (after Phase 4).
- **The deck start's five values** became `TrackStart`, taken by `play_media`, `begin_crossfade`
  and both start actions, in place of a positional list each spelled in its own order (after
  Phase 4).

**Grown files**, all staying under 800: `backend/mod.rs` (674, the tightest), `settings.slint`
(643), `handlers.rs` (637), `transport.rs` (502), `file_decode.rs` (474), `crossfade.rs` (383),
`replaygain.rs` (303), `state/mod.rs` (282), `decks.rs` (211), `playback-section.slint` (155),
`playback_settings.rs` (139).

---

## Phases

Each phase runs `cargo fmt --all`, `cargo clippy --all-targets --locked --workspace -- -D
warnings` and `cargo test --locked --workspace`, fixes in the same phase any test the change
breaks (a signature, a `TrackSummary` literal), and audits its comments against
`.claude/rules/code-style.md` before it is reported done. A phase with a new `@tr` string runs
`scripts/update-translations.py` and fills all 15 catalogs, no empty `msgstr` and no `#, fuzzy`.

### Phase 1: Automatic ReplayGain ✅ done

- `TrackSummary.album_id`, projected in `TRACK_SUMMARY` and decoded in `by_name!`; every literal
  the compiler names.
- The gain-baking helper, then `RgMode::Automatic`, its token, index, pair and rule as Decisions
  state, and the neighbour read in `queue/mod.rs`. The late preload bakes inside
  `evaluate_playing_tick`, under the lock, and hands the gain out with the record.
- `RgModePicker`'s third chip `@tr("Automatic")`; `ReplayGainText.mode-desc` ("Automatic uses
  album levels while an album plays in order, and track levels for everything else") on the
  Settings row; the dialog gains the chip only.
- Docs it makes wrong: `RgMode`'s variant docs, the index comment on `set-mode` in
  `globals/audio.slint` and in `melodia-views/src/ui/replaygain/mod.rs`, `README.md:130`.
- **Hand test**: an album whose tracks' album and track gains differ by a few dB, on Automatic:
  in order it plays at album levels (the quiet track stays quiet); with shuffle on, at track
  levels; a playlist of singles from different albums, at track levels; a compilation in order,
  at album levels. Track and Album as before. The dialog's three chips fit its width.

### Phase 2: The fade ends where the music ends ✅ done

- Move `fill_block`, then `silence.rs` with `music_end`, then `silence_scan.rs` with the end cell,
  the thread and the ask, then `fade_end` and the `BackendSnapshot` field.
- Docs it makes wrong: `crossfade.rs`'s `//!` and `should_crossfade`'s doc ("lands on the track
  end"), `handlers.rs`' notes on the window. ADR 9 stays: its argument, a ramp counting media
  samples lands where it was timed, holds.
- **Hand-checked** through `cargo mcp` into a null sink, Crossfade on at 5 s, on sine fixtures
  read back per tone: a tone ending in 8 s of −71 dBFS noise faded out onto its 20 s music end,
  the two tones summing to 1 throughout and the noise never heard; a tone with no tail, and a
  hidden-track file (tone, 15 s of zero, tone), faded on the file's end as before; a seek to
  21 s into a noise tail played it out and faded on the file's end. The log named 20 s for both
  tails and no tail for the rest, each scan under 70 ms.

### Phase 3: The next track starts where its music starts ✅ done

- `music_start`, the start cell, the decision's start and its id check, and the start carried
  through `begin_track`, `BeginCrossfade`, `begin_crossfade`, `Entry::Fade` and `crossfade_to`.
- Docs it makes wrong: `decks.rs:168-169` and `:188` ("From the top"), `backend/mod.rs:263` and
  `begin_crossfade`'s doc, `build_crossfade_actions`' doc.
- **Hand-checked** through `cargo mcp` into a null sink, Crossfade on at 5 s, on sine fixtures
  read back per tone:
  - A tone after 8 s of −71 dBFS noise started under the fade at its first note, the two tones
    summing to 1. MPRIS read 8.000 s at the swap and the bar 0:10 2.6 s on.
  - From the top as before: a tone with no lead, one after 300 ms of zero (under the minimum),
    one after 32 s of zero (past the span).
  - A −65 dBFS intro was kept on a track whose +15 dB track gain sinks its floor, and skipped,
    6 s, on the same audio untagged: the absolute floor reads it as silence.
  - A Play Next onto the noise-lead track mid-song scanned it on the next poll and faded in from
    8 s. A manual crossfade into it started from the top.
  - The edit landing inside the last poll before the fade was not hit by hand; it is the id
    check's to pin in Tests.
- **Settled against the library** instead of by ear: 227 tracks stepped through, both ends
  scanned, median 22 ms and slowest 129 ms in a debug build. 67 leads and 146 tails were found,
  and ffmpeg put no skipped 100 ms block above the −55 dBFS floor. The long spans near the floor
  are digital zero, hiss or room tone; the tonal ones are the first seconds of a fade-in or the
  last of a fade-out, under a ramp's low gain during the fade. No constant moved.

### Phase 4: The switch ✅ done

- The flag, the engine gate, the Settings row and its strings, as Decisions state.
- Docs: the README's crossfade bullet (`README.md:126`) gains the skip.
- **Hand-checked** through `cargo mcp` into a null sink, Crossfade on at 5 s, the switch flipped
  by MCP clicks, on the Phase 2 noise-tail tone into the Phase 3 noise-lead one:
  - A `settings.json` without the key painted the row on, and the click wrote the key.
  - Off: the first tone ran its 20 s, 11.2 s passed with no tone, and the second came in from
    its top, MPRIS reading it 6.4 s in, 6.4 s after the swap. No scan was logged.
  - On: the tones overlapped 4.8 s summing to 1, the fade logged "from 8000ms" and both scans.
  - "silence" and "begins", the latter only in the description, each brought up the Crossfade
    cluster, and "begins" dropped every row outside it.

### Phase 5: Tests

---

## Verification, end to end

- The gates above, green on every phase. The pinned crossfade fingerprint and the allocation test
  pass untouched from Phase 2 on: a crossfade without silence is byte-for-byte today's, and the
  audio thread gains nothing.
- `scripts/check-icons.py` clean after Phase 4 (no new glyph is expected).
- The hand tests above, on your machine with `cargo mcp`; I stop at the static gates and name
  what to look at.
