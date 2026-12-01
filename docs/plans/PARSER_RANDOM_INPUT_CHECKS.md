# Plan: Parser random-input checks (no file or station panics a parser)

Status: **in progress** · Owner: Kenan · Created: 2026-11-30 · Issue #187, branch `chore/parser-random-input-checks`

> **Validated 2026-11-30** against `ef7075ee` (the branch head, equal to `main`): read-only traces of
> every parser that reads a file or a stream, the test tooling, CI and the lint posture; nori's
> random and corrupt-input tests, Symphonia's and termusic's; and the sources of `icy-metadata`
> 0.6.0 and 0.6.1, `stream-download` 0.24.4, `serde-saphyr` 2.2.0 and `rand` 0.10.4 as published.

Working doc. Delete when the last phase lands.

## Context

**What you see today.**

- **One crash.** A station whose stream ends cleanly just after a title block can close Melodia
  (correction 1).
- **Nothing else visible.** The remaining work is about what a pull request can catch:
  - Lyrics, cue sheets, playlists, station lists and correction files are tested with hand-picked
    examples only.
  - The same holds for what a station sends: pointer playlists, HLS playlists and segments, and
    stream titles.

A release build aborts on any panic, on any thread (`Cargo.toml:395`, ADR 25), so a parser panic
closes the whole app.

**Why now.** Past parser panics were each found one at a time, by a user or by reading:

- `0f580211`, an LRC minute field that overflowed;
- `1b54026e`, `#EXT-X-TARGETDURATION:inf`;
- `18728735`, a title cut inside a character, on the UI thread.

Each was one sample of a class a sweep reaches.

**What you will see after.**

- **Unchanged:** every file and stream that reads today reads the same way. That includes every
  station's titles and audio across the `icy-metadata` bump: it changes only what happens on a
  short read.
- **Fixed:**
  - the stream-end crash;
  - a lyrics line stamped thousands of times, which kept a copy of the whole line per stamp: a
    256 KiB lrclib answer can hold 26,214 stamps ahead of 128 KiB of text, some 3.4 GB of copies;
  - anything a sweep finds becomes whatever its parser already does with other bad input.
- **Added:** one testkit module, one sweep per parser that earns one (Decision 6) beside its
  existing tests, and a kept case for each panic found.

## Is #187 right?

Yes, and its Notes are right: `StdRng` documents itself as non-portable
(`rand-0.10.4/src/rngs/std.rs:23-24`). Seven points need correcting or sharpening.

**What holds:**

- Every parser it names exists, and each has a pure entry point a unit test can call (the tables in
  phases 1 and 2).
- Nothing feeds generated input to any parser. The nearest are fixed truncation loops:
  `aac_config_tests.rs:63`, `cue/embedded/tests/embedded_tests.rs:189-193` and
  `opus_tests.rs:285-292`.
- `rand` has no seeded use anywhere: every call is `rand::rng()`.

**What needs correcting:**

1. **A station can already crash Melodia, inside a dependency.** `icy-metadata` 0.6.0 strips the
   title blocks out of the audio. After a block it reads the next stretch of audio. When that read
   comes back short, it loops and slices `buf[..next_metadata]` with the whole interval as the end
   (`icy-metadata-0.6.0/src/reader.rs:120`).
   - **When a read comes back short:** `stream-download` 0.24.4 returns one only at the end of a
     stream. It waits for the whole span (`src/lib.rs:577`), and its bounded reader hands back
     what is there (`src/storage/bounded.rs:161-184`).
   - **Who it hits:** Melodia caps every read at 4096 bytes (`stream_decode.rs:19,28`). Any
     `icy-metaint` above that panics when the stream ends inside the stretch a read takes past a
     block.
   - **A clean end is routine:** the feed thread reads it as "reconnect"
     (`stream_decode.rs:49-50`).
   - **Upstream fixed it in 0.6.1** (`1fa45480`, released 2026-11-25):
     - every read is sized `next_metadata.min(buf.len() - written)`;
     - the release changes only `src/reader.rs` and adds tests;
     - its runtime dependencies are unchanged.
2. **`.asx` belongs with what a station sends, not with files.** Melodia reads `.asx` only behind a
   station URL (`quoted_href`, `stream_source.rs:529`). `.pls` and `.m3u` are three parsers, one
   per caller:
   - the library's playlist import, `m3u::parse` (`playlist_files/m3u.rs:114`), which zip import
     also reaches (`archive.rs:108`);
   - the station-list import, `radio_files::parse` (`radio_files.rs:271`);
   - a station's pointer playlist, `first_stream_url` (`stream_source.rs:512`).
3. **Stream titles are parsed by a dependency; segments by Melodia.**
   - **Titles:** a sweep drives `IcyMetadataReader` the way `connect` builds it
     (`stream_source.rs:366-373`), under `LiveSource`'s read cap.
   - **Segments:** Melodia's own TS/PES/ID3/ADTS walker (`hls/segment.rs:43`). The audio inside
     goes to Symphonia, which is out of scope.
4. **The issue's own criterion covers parsers it doesn't name**: hand-written code over bytes or
   text from outside.
   - **From a station or a service:**
     - the station homepage's icon scan (`logo_discovery.rs:60`);
     - lrclib's Lyricsfile YAML (`lyricsfile.rs:40`);
     - the AutoEQ index (`autoeq/list.rs:15`);
     - the HE-AAC config read from fMP4 (`aac_config.rs:52`).
   - **From a file:**
     - cue text decoding (`cue/text.rs`);
     - the cue sheet inside a FLAC (`embedded/block.rs:19`, `overrides.rs:40`);
     - romanization of lyric text (`romanize/mod.rs:28`);
     - the container walkers beside the audio: `aac_trim.rs`, `mkv_trim.rs`, `opus.rs`,
       `iff_repair.rs` and `metadata.rs:81`.

   A broken file in a library is most often a broken media file, and these walkers are the part of
   its handling Melodia wrote itself.
5. **"Never panic" means different things in test and release builds.** Test builds check overflow
   and release builds wrap; `Cargo.toml:392-398` sets no `overflow-checks`. An overflow a sweep
   finds is a release bug too: a wrapped value read as nonsense, or reaching a slice later. It is
   fixed with a checked or saturating operation.
   - Reading found three overflows outside any parser: `(duration_ms + 500)` at `lrclib.rs:244` and
     `m3u.rs:60`, and the duplicate finder's reach at `matcher.rs:75`.
   - All three are reached by a length the ingest saturated to `i64::MAX`. So are every `SUM` over
     lengths, which SQLite fails, and the stored totals (`queries/stats.rs:16`), which a trigger
     turns REAL and an `i64` field then refuses.
   - The ingest takes no length past `MAX_DURATION_MS` (`metadata.rs`), and
     `20261130000000_forget_misread_lengths.sql` forgets the ones already stored and sums the totals
     afresh. The three saturating sums stay as a second guard.
6. **"Plausible to absurd" needs a shape.** Random bytes die at the first token. The sweep first
   walks every prefix of each valid document, then mutates those documents using the format's own
   tokens.
7. **Stations come first.** Any station in the directory can send anything, while a file is the
   user's own, and the one live crash is on the station side. The issue's two phases swap.

## Prior art

**nori** has no random-input test of any parser. Its one seeded random test feeds database rows to
its AutoMix planner (`crates/player/src/automix/plan_fuzz.rs`), which is where the issue's
"plausible to absurd" comes from.

**Take:**

- **Graded tiers, with the boundary values listed** (`plan_fuzz.rs:14-22`, `:27-36`).
- **Panics grouped by message**, keeping the first input of each and reporting them all in one
  failure (`plan_fuzz.rs:102-111`).
- **Every prefix of a valid input** (`crates/player/src/automix/checkpoint.rs:547-550`).
- **Structure planted in noise**, as fake sync words (`crates/engine/tests/radio.rs:61-76`).
- **Its one real lyrics crash as a seed:** a Lyricsfile nested 100,000 deep (`9a54a8a4`,
  `crates/lyrics/src/formats.rs:629`). Melodia's parser is already bounded here. `options!` keeps
  serde-saphyr's default budget (`serde-saphyr-2.2.0/src/de/options.rs:768`) and its depth cap
  (`src/de/budget.rs:292`), so the seed pins that limit rather than fixing anything.

**Leave:**

- **Found crashes left for the seed to find again**, never kept as cases. A generator change
  (`be327d05`) loses them.
- **A failure message without the seed and the tier.**
- **Every tier in one `#[test]`** (`a3e19625`), which runs the whole sweep on one thread.
- **Runtime `catch_unwind` nets** (`crates/engine/src/demux.rs:571`, `source.rs:1158`). Under
  `panic = "abort"` nothing unwinds, so a parser that doesn't panic is the only defence.
- **xorshift**, which sticks at zero from a zero seed.

**Symphonia** fuzzes its demuxers and decoders with cargo-fuzz (`symphonia/fuzz/`, 15 targets). It
commits no corpus, and its CI only type-checks the fuzz crate (`.github/workflows/ci.yml:34-35`).
**termusic** has example tests only.

## Decisions settled here

1. **One generator, SplitMix64, in `melodia-testkit`.**
   - It is a named algorithm with a published reference, uses only integer arithmetic, and works
     from any seed.
   - A known-answer test against the reference output proves that Linux and Windows draw the same
     sequence.
   - It needs no dependency, so testkit stays a leaf (`melodia-testkit/Cargo.toml:14-18`).
2. **Each parser's inputs come in this order:**
   - every prefix of every seed document: at character boundaries for text, at every byte for
     binary input;
   - then mutated documents, graded by how many mutations stack, from one (plausible) to many
     (absurd).

   How the mutations are built:
   - **The mutations:** cut, delete a span, duplicate a span, swap lines, insert a format token,
     insert a hostile value, swap a run of digits for an absurd number, repeat a token. An absurd
     number inserted beside digits merges into them and fails to parse, so only the swap reaches
     the arithmetic behind a numeric field. Byte input also has a field beside a token overwritten,
     since an insertion would shift the field rather than fill it.
   - **Shared hostile values live once, in testkit:**
     - absurd numbers: `-1`, `0`, the largest `u32`, `i64` and `u64` and one past each, `NaN`,
       `inf`, `1e309`;
     - hostile characters: `İ` (which grows when lowercased), NUL, a lone CR, a BOM, a combining
       mark, a four-byte character, U+FFFD;
     - for byte input, invalid UTF-8 too: a lone continuation byte, a cut-off lead byte, an
       encoded surrogate, `0xFF`;
     - for a binary field, at widths 1, 2, 4 and 8: zero, one, the largest signed value and all
       ones.
   - **Each parser's table** holds only its seed documents and its format's tokens.
3. **Inputs stay under the cap the caller enforces**: 64 KiB for a pointer playlist
   (`stream_source.rs:66-67`), 256 KiB for a cue sheet (`cue/text.rs:15`), and so on. A larger input
   never reaches the parser.
   - Several callers cap nothing: the bare `.m3u` import (`playlist_files.rs:222`), the station-list
     import (`radio_files.rs:161`), a sidecar `.lrc` (`sidecar.rs:20`), and a cue sheet in a tag.
     Their sweeps take testkit's `UNCAPPED`, which bounds only the sweep's own run.
   - No cap is added to production for this: the user picks those files.
4. **The check is "no panic".** The ICY sweep also checks that the audio read out equals the audio
   planted, which is the property 0.6.0 broke. The generator knows exactly what it planted, and no
   other parser has an oracle that cheap.
5. **The runner catches each panic and groups them by location.** An index message carries the
   values, so grouping by message would split one bug across its inputs. It fails once, printing
   the seed and, for each location, its count, its message and its shortest input as a Rust
   literal ready to paste.
6. **One sweep per parser that earns one, in that parser's existing `tests/<name>_tests.rs`.**
   - **Earns one:** the issue names its input, or Melodia's own slicing, indexing or arithmetic
     over outside input is safe only by an invariant held elsewhere.
   - **Earns none:**
     - every operation guards itself (`get`, `split_at_checked`, a checked sum);
     - the parsing is a dependency's;
     - another sweep already runs the parser underneath;
     - the generator can't reach the risk. It splices whole pieces, so it makes no `char` beyond its
       seeds, its tokens and the shared hostile values.
   - Private entry points are reachable there.
   - libtest runs the sweeps in parallel (`.cargo/config.toml:10`).
   - `cargo test -p <crate>` still tests only that crate.
7. **A panic found is fixed where it happens and kept.** It gets its own test, in the same file,
   using the smallest input that still panics. The fix makes that input do what the parser already
   does with other bad input.
8. **One default case count**, set from the first sweep measured and the same on every platform.
9. **No new framework.**
   - **proptest:** adopting it is a workspace-wide decision (`testing.md`'s toolbox section). It
     would add shrinking and strategies this harness doesn't need.
   - **cargo-fuzz:** it runs through `cargo fuzz run`, outside the `cargo test` that both CI test
     jobs run.

## Structure

| File | Owns |
|---|---|
| `crates/melodia-testkit/src/random_input.rs` (new, P0) | SplitMix64, the shared hostile values, text and byte input generation, the panic-collecting runner |
| `crates/melodia-testkit/src/tests/random_input_tests.rs` (new, P0) | the SplitMix64 known-answer test |
| each parser's existing `tests/<name>_tests.rs` | its seed documents, its tokens, its sweep and its kept cases |
| `crates/melodia-audio/src/player/source/stream_source.rs` (P1) | the title callback, lifted out of `connect` into a named function so the sweep runs the same code `connect` does |
| `crates/melodia-store/src/media/cue/text.rs` (P2) | `EncodedSheet::from_bytes`, lifted out of `read` so the sweep runs the code `read` runs past the file |

**Duplication collapsed first (P0):** two test generators switch to SplitMix64:

- `crates/melodia/tests/bit_perfect.rs:48-62`, a copy of the dither's LCG constants;
- `crates/melodia-store/src/media/ingest/tests/cover_embed_tests.rs:147-155`, a xorshift32
  closure.

**Not collapsed:**

- **`crates/melodia/tests/common/signal.rs`:** `effect_fingerprints.rs`'s hashes pin its exact
  sequence.
- **`output/dither.rs` and `ui/aurora/dither.rs`:** production code, which can't depend on testkit.
- **The engine tests' `rand::rng()` calls:** they pass a `rand::Rng` to production functions that
  take one.

## Every phase

- **Gates:**
  - `cargo fmt --all`
  - `cargo clippy --all-targets --locked --workspace -- -D warnings`
  - `cargo test --locked --workspace`
- **Each sweep is shown able to fail:**
  - Where the parser has a guard the sweep exists for, the guard is broken: a fixed bug
    reintroduced, a checked operation made unchecked, or a bound moved by one.
  - Elsewhere, an unchecked slice planted in one malformed-input branch shows the sweep reaches it.
  - Either fails that sweep and no other sweep. Example tests already covering the branch may fail
    beside it.
  - The mutation is then reverted by hand.
- **Comment audit:** every comment line a phase adds passes `code-style.md`'s "Auditing a change".
- **Docs:** each phase updates, in that phase, the docs it makes wrong.
- **Ticking off:** each phase is ticked done in its own change, with no commit hash.

## Phase 0: One generator and one runner

- [x] Add `random_input.rs`, holding SplitMix64, the hostile values, the input generators and the
      runner, and export it from `lib.rs`.
- [x] The known-answer test.
- [x] `bit_perfect.rs` and `cover_embed_tests.rs` draw from it, and both stay green.
- [x] `testing.md`:
  - the toolbox section names `random_input` as the workspace's source of random input and says
    `rand` is not used for it;
  - "Seed anything random" points to it.
- [x] Gates.
- [x] The hand check (Verification).

## Phase 1: What a station sends

- [x] **Titles first.** Lift the callback out of `connect`. Sweep a generated stream through
      `LiveSource(IcyMetadataReader::new(..))`:
  - `icy-metaint` of 1, 16, 4095, 4096, 4097, and well above;
  - blocks from empty up to 255 × 16 bytes, holding mutated `StreamTitle='…';` documents, with
    invalid UTF-8 and Windows-1252 bytes among them;
  - the stream cut anywhere, including inside a block and exactly at a block's end;
  - read with sizes drawn up to Symphonia's 32 KiB refill (`stream_decode.rs:16-18`) until it ends
    or errors.
- [x] Run it on 0.6.0 and watch it fail at `reader.rs:120`, which shows the sweep reaches the
      crash. How long that run takes sets the default case count (Decision 8).
- [x] Bump `icy-metadata` to `0.6.1` in `[workspace.dependencies]` and the lock, and the sweep
      passes.
  - Keep the case as its own test: `icy-metaint` 16000, 16000 audio bytes, an empty block, then the
    end of the stream, read through `LiveSource`.
- [x] Sweeps:

| Parser | Entry | Seeds and tokens |
|---|---|---|
| HLS playlist | `parse`, `pick_variant`, `is_hls` (`hls/playlist.rs:61-80`) | master and media playlists; `#EXT-X-*` tags, attributes, quoted commas, relative and absolute URIs |
| HLS segments | `SegmentReader::append` (`hls/segment.rs:43`), one to three segments through one reader | TS with PAT, PMT and PES over ADTS; packed audio behind ID3; fMP4; sync bytes, PIDs, size fields |
| Pointer playlists | `first_stream_url`, `is_playlist_content_type`, `codec_from_mime` (`stream_source.rs:433-529`) | `.pls`, `.m3u`, `.asx`; `FileN=`, `<ref href=`, both quote marks |
| Station homepage | `icon_href` (`logo_discovery.rs:60`) | page heads with icon links; `<link`, `rel=`, `href=`, quotes, comments |
| HE-AAC config | `core_layer_config` (`aac_config.rs:52`) | its existing fixture, mutated, beside the prefix loop at `aac_config_tests.rs:63` |

- [x] Each sweep is shown able to fail.
- [x] Docs: none expected. The manifest's comment on `icy-metadata` still holds.
- [x] The hand check (Verification).

## Phase 2: What a file holds

- [x] `lrc::parse` charges each repeat's copy against one sheet-wide budget (`REPEAT_BUDGET`), the
      line itself going to its first stamp. Checked once with a temporary test, not kept: the
      256 KiB worst case stays within the budget.
- [x] `lrclib.rs:244` and `m3u.rs:60` round with `saturating_add`, and `matcher.rs:75` reaches
      with it.
- [x] A header's length past `MAX_DURATION_MS` is asked of the decoder, and stored as unknown where
      that is past it too, as a sheet track's span is (`merge.rs`). A migration forgets the ones
      stored, unstamps their files and sums every total afresh. Checked once against a planted
      library, not kept.
- [x] Testkit: `UNCAPPED`, the digit-run swap, and the largest `u32`, `i64` and `u64` among the
      absurd numbers (Decision 2). Phase 1's sweeps pass under them.
- [x] Sweeps:

| Parser | Entry | Seeds and tokens |
|---|---|---|
| Library playlists | `m3u::parse` (`m3u.rs:114`) | extended M3U, and an export of it; `#EXTINF:`, `#PLAYLIST:`, `#MELODIA-*`, paths, URLs |
| Station lists | `radio_files::parse` (`radio_files.rs:271`) | an export with `#MELODIA-STATION:` JSON, and `.pls` |
| LRC | `lrc::parse` and `is_timed` (`lrc.rs:22`), `carries_gloss` | timed, enhanced and glossed LRC; `[mm:ss.xx]`, `<mm:ss.xx>`, offsets. Most seeds carry word stamps, which reach `place`'s slice |
| Cue text | `EncodedSheet::from_bytes`, its lines, and `encode` with a new line | a sheet down each route `detect` takes: a BOM, NULs, UTF-8, a codepage |
| Cue sheets | `parse` (both `Files`), `statements`, then `layout::lay_out` | `FILE`, `TRACK nn AUDIO`, `INDEX`, `PREGAP`, `REM`, quotes |
| Correction | `import_paste` (`apply.rs:68`) | an Equalizer APO profile with every kind of line; `Preamp:`, `Filter N: ON PK Fc`, `GraphicEQ:` |

- **Not swept** (Decision 6):
  - **`archive::read`:** the container is `zip`'s to parse. Melodia's loop guards itself, and the
    text inside goes to the swept `m3u::parse`.
  - **`best_tag_entry`:** `lrc::parse` per entry, then a comparison.
  - **`enhanced_lrc`:** serde-saphyr parses the document. nori's depth inputs are a plain test's to
    pin, not a sweep's.
  - **`romanize::apply`:** the sweep never made a Hangul syllable outside its seeds, so a wrong
    table index went unseen. Past that it runs kakasi and uroman.
  - **`block::sheet`, `override_key`, `parse_list`:** every operation guards itself. The one
    hazard, `block.rs:51`'s division, is the caller's to keep at bay (`chain.rs:108`).
- [x] Each sweep is shown able to fail:
  - **LRC:** `stamp_ms` made unchecked again (`0f580211`) fails it at both multiplications.
  - **Cue sheets:** `parse_time`'s minutes made unchecked.
  - **Correction:** `is_filter_command`'s `get` made a plain slice.
  - **Cue text:** the BOM's length moved by one.
  - **Station lists:** `indexed_key`'s `split_at_checked` made `split_at`.
  - **Library playlists:** a slice planted in `parse_extinf`'s comma-less branch.
  - **Caught by the sweep alone:** the cue sheets and correction mutations. No example test
    noticed them.
- [x] The hand check (Verification).

## Phase 3: What a media file carries beside its audio

This goes beyond the issue's list (correction 4). The tag repair's walk takes a `File`, so its sweep
rewrites one temp file for each case, and no production signature changes for a test.

- [x] Testkit: byte sweeps also overwrite a field beside a token with one of `ABSURD_FIELDS`
      (Decision 2). Text sweeps keep their mutations, so they draw what they drew before. Phase 1's
      and Phase 2's byte sweeps pass under it. An assert planted on a chunk size of all ones fails
      the repair sweep, which passes once the overwrite is left out.
- [x] Sweeps:

| Parser | Entry | Seeds and tokens |
|---|---|---|
| WAV and AIFF tag repair | `diagnose_file`, then `Damage::mend` on a damaged verdict (`iff_repair.rs`) | a whole WAV and AIFF, and each damaged shape the repair tests build; chunk ids, an `ID3v2` header, the cut id, `I`, `\0` |
| Role credits | `split_detail` (`role_tags.rs:112`) | performer values with and without a detail; both parentheses, fullwidth ones too |

- **Not swept** (Decision 6):
  - **`aac_trim::edit_lists`, `parse_smpb`:** every read is `read_at(..).ok()?` or `get`, and
    every size is checked. The plain sums, `pos + 8` and `pos + 16`, can't overflow: `walk` keeps
    `pos` 8 short of its parent's end, which lies inside the file.
  - **`iff_repair::include_final_pad`:** `Container::read` at fixed offsets, and a `checked_add` on
    the stated size.
  - **`mkv_trim::discard_padding`, `vint`:** `get` and `checked_*`, and each width subtraction
    sits under the check right above it.
  - **`opus::Head::read` and the rest of the header path:** `get` at fixed offsets.
  - **`opus_channel_count`:** `get` and `strip_prefix`. Its one sum is at most 27 + 255.
- [x] Each sweep is shown able to fail:
  - **Role credits:** the guard taking a fullwidth `）` too splits a character at `role_tags.rs:121`.
  - **Tag repair:** a slice planted in `mend`, and another in `cut_chunk`'s landed-early branch.
    The repair's example tests fail beside each.
- [x] The repair sweep keeps the default case count: on Windows too, rewriting its file for each
      case costs no time worth cutting cases for.

## Phase 4: Tests

- [ ] Whatever the hand checks and validation show is worth pinning, beyond the sweeps and their
      kept cases, on your go.

## Not in this plan

- **Dependencies' own formats:** Symphonia on a station's audio, lofty on tags, `zip`'s reader,
  `image`, `serde_json`. Their upstreams own them, and Symphonia fuzzes its own. `icy-metadata` is
  in only because it is the stream-title parser the issue names. A station's malformed audio wants
  an issue of its own.
- **The updater manifest:** its signature is checked before it is parsed (`github.rs:66-72`).
- **The single-instance and Discord IPC frames:** both come over local sockets, and both are
  already capped.
- **A deeper run, or a CI change:** every PR already runs every sweep on Linux and Windows.

## Verification

- **Phase 0 hand check:** read one deliberate failure's message and judge whether the seed and the
  printed literal are enough to reproduce it.
- **Phase 1 hand check:**
  - the 0.6.0 run's failure, then the 0.6.1 pass;
  - play a station you know through a reconnect, and check that its titles still change.
- **Phase 2 hand check:** a song whose `.lrc` stamps a chorus line several times lights every
  repeat.
- **Each phase:** what the sweeps add to the wall time of `cargo test --locked --workspace`,
  locally and on both CI jobs, goes in the PR.
- **Before the PR:** `/validate-changes`, `/code-review`, `/security-review` (parsers handle
  outside input), then `/doc-style branch`.
