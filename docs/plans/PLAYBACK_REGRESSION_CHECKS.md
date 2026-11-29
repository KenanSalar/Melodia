# Plan: Playback regression checks (an allocation-free audio thread, effect fingerprints, build-to-build cost)

Status: **in progress** (phases 0 and 1 done) · Owner: Kenan · Created: 2026-11-29 · Issue #185, branch `chore/playback-regression-checks`

> **Validated 2026-11-29** against `8d1f17d1` (the branch head, equal to `main`): read-only traces of
> Melodia's output path, its tooling, CI and lint policy, and nori's player and engine tests, plus
> the sources of `allocation-counter` 0.8.1, `assert_no_alloc` 1.1.2, `stats_alloc` 0.1.10 and
> `dhat` 0.3.3 as published.

Working doc. Delete when the last phase lands.

## Context

**What you see today.** Nothing in the app changes; this is about what a pull request can catch.
With every effect off, `crates/melodia/tests/bit_perfect.rs` proves an exclusive writer gets the
file's own samples. Three things nothing checks:

- **The sound with an effect on.** Each stage's unit suite pins its own maths; nothing pins what
  the whole chain plays.
- **No allocation on the thread feeding the card.** ADR 34 states the property and review alone
  holds it. No `#[global_allocator]` exists anywhere in the tree, tests included.
- **What a playback change costs.** `scripts/measure-footprint.py` measures one running app with
  scenarios switched by hand (`:109-127`) and compares nothing.

**Why now.** #188, #189 and #190 change the sound, and each wants its effect pinned as it lands.

**What you will see after.**

- **Unchanged:** everything the app does; `bit_perfect.rs`'s three tests and what they assert; the
  release binary, since release jobs build neither test binaries nor examples.
- **Added:** two integration binaries, one example, one script, two dev-dependencies and the shared
  rig files they mount.
- **Removed:** `bit_perfect.rs`'s own WAV writer and start loop, and `crossfade.rs`'s copy of the
  header writer, all moved into the rig.

## Is #185 right?

Yes. These are the right three checks and the issue's premises hold. Seven points need correcting
or sharpening before phase 1.

**What holds:**

- **The bit-perfect test:** `bit_perfect.rs:114-128`, with its negative control at `:130`.
- **Per-effect suites:** `playback/tests/{equalizer,limiter,replaygain,crossfeed,crossfade}_tests.rs`,
  `correction/tests/bank_tests.rs` and `output/tests/convert_tests.rs`, plus the integration
  binaries `crossfade.rs`, `sample_rate_conversion.rs` and `stream_rate.rs`.
- **Nothing counts allocations:** none of the counting crates appears in `Cargo.lock`.
- **The fixed dither seed:** `output/dither.rs:20`.
- **The platform maths:** `dsp.rs:106` (`powf`), biquad's `from_params` (`sin`, `cos`, `powf`,
  `sqrt`, `tan`), `correction/response.rs:92` (`sin`) and the limiter's per-frame `log10` inside
  its knee (`limiter.rs:65`). All go through std into the platform's libm.

**What needs correcting:**

1. **"The thread feeding the sound card" is three threads:** the cpal callback in shared mode,
   `alsa-out` and `wasapi-out`. A device-free test reaches what the three share, not each one's
   own wrapper.
   - **Reached:** `MixerPull::fill` (`output/mixer.rs:57`) and everything under it,
     `MixerPull::service` (`:91`) and `BlockEncoder::encode` (`output/encode.rs:109`).
   - **Not reached:**
     - `Feed::fill` (`output/device.rs:202`, `pub(super)`).
     - The shared integer path's staging, dither and conversion (`device.rs:478-512`).
     - The writers' device I/O and hardware volume.
     - Anything a C library allocates (alsa-lib, PipeWire's ALSA plugin, COM).
   - **Two allocations already sit outside that reach:**
     - `staging.resize` (`device.rs:496-498`) grows once if a host hands a larger block than it
       asked for.
     - WASAPI's `restart()` allocates its priming silence (`output/wasapi.rs:514`).
2. **A free is as much a hazard as an allocation.** It takes glibc's arena lock, and there are two
   arenas (`allocator.rs:20-29`). It can also trim. The voice already hands spent sources back to
   be freed on the monitor's tick for this reason (`voice.rs:543-550`, `backend/mod.rs:653`). The
   test asserts nothing allocated and nothing freed.
3. **The allocator question settles on the dev-dependency, and there are two counting needs, not
   one.**
   - **The test:** `allocation-counter` 0.8.1 counts per thread. It has no dependencies and is
     MIT/Apache-2.0. It returns counts instead of aborting: `assert_no_alloc` 1.1.2 aborts the
     whole binary, which hides which case failed.
   - **The comparison:** its "memory it allocates" figure needs a process-wide count. The
     decode-ahead feeder allocates on its own thread, which per-thread counting can't see.
     `stats_alloc` 0.1.10 (no dependencies, MIT) covers it, installed in the example only.
4. **Two platform traps the Notes don't name.**
   - **The resampler default differs by platform.** `Resampler::default()` is band-limited except
     on Windows (`output/convert.rs:31-33`), and a fresh voice starts linear (`voice.rs:562`). A
     case that doesn't set the resampler hashes a different chain on each OS.
   - **Local and CI run different glibc versions:** Fedora locally, Ubuntu in CI. The first CI run
     checks that pair as well as Linux against Windows.

   Two more fingerprint choices follow from the same concern:
   - **Fixtures are WAV.** MP3, AAC, Vorbis and Opus bring Symphonia's own MDCT `sin`/`cos`
     tables in.
   - **Dither never enters the hash.** The hash covers the mixer's f32 output, before any encoder.
     Dither decides per block (`dither.rs:45`), so a hash taken after it would also pin the block
     size.
5. **The "line saying why" goes in the commit message.** A note beside the hash would be a
   changelog in code, which `code-style.md` forbids.
6. **Docs land in every phase**, so the issue's phase 4 dissolves. A phase 0 comes first instead:
   the new suites and the example are the third to fifth users of `bit_perfect.rs`'s rig.
7. **Seek, skip and settings changes are feasible, not just desirable.**
   - Sources are built on the control thread and swapped in by the voice's service
     (`voice.rs:421-444`).
   - `MixerPull::service` takes pending ops without playing anything. A blocking op can therefore
     land on the same output frame every run, and no simulated clock is needed.

## Prior art: nori

**Take:**

- **Count per thread and assert zero around the pull** (`crates/engine/src/no_alloc.rs:18-22`,
  `:50-54`).
- **Exact output hashes as inline literals**, with level and peak in the failure message
  (`crates/player/tests/pipeline/golden.rs:33-34`).
- **One OS-keyed constant** where an OS's libm disagrees (`golden.rs:44`).
- **Seeded, generated signals** (`crates/player/tests/pipeline/common.rs:24-100`).
- **The other revision in a detached worktree**, with a digest beside the cost figures
  (`tools/perf-host.sh:17-20`).

**Leave:**

- **The hand-written `unsafe impl GlobalAlloc`** (`no_alloc.rs:29-48`): unsafe outside FFI.
- **Frees left uncounted** (`no_alloc.rs:42-44`).
- **Counting only the steady state.** Seek, skip, settings and song changes fall outside its counted
  windows (`no_alloc.rs:108`; `crates/player/src/no_alloc.rs:147-148`, `:165-167`).
- **A header claiming the device's thread** (`no_alloc.rs:1-2`) for a guard that never runs the
  real callback (`crates/output-cpal/src/lib.rs:209-221`).
- **Three hashes for the whole chain, on Linux CI only**, so a failure can't say which stage moved.
- **A simulated clock** (`crates/player/src/sim.rs`). Melodia's time is sample counts, and
  `service()` lands ops on a fixed frame without one.
- **Several perf-host weaknesses:**
  - It back-ports the bench into an older revision by patching its files (`perf-host.sh:22-37`).
  - "Wakes" are counted on the virtual clock (`crates/engine/src/testing.rs:98-118`).
  - CPU figures come with no spread.
  - The digest can't tell its own instability from a real change.

## Decisions settled here

1. **Two dev-dependencies of `melodia`, and no `unsafe` of our own.**
   - `allocation-counter` serves the suite and `stats_alloc` the example.
   - Each installs its allocator only in the binary that names it. Every other suite keeps the
     system allocator, which phase 1 proves on a built binary.
   - Both get `[workspace.dependencies]` entries, the `glob` and `skrifa` precedent.
2. **The suite measures the pulling thread's own calls.**
   - What is measured: `fill`, `service`, and `encode` for every `DeviceFormat` (S16, S24Packed,
     S24Low, S24High, S32, F32).
   - Control ops run outside the count: setters between callbacks, blocking ops on `land`'s
     thread.
   - `collect_spent` runs after each transition, as the monitor's tick does.
3. **No exemptions.** The first run is the measurement.
   - Each allocation or free it finds is fixed at its site in phase 1.
   - A site too large for that gets its own phase, never an `opt_out`.
4. **A fingerprint is exact.**
   - It is blake3 (already `blake3 = "1.8.7"`) over the mixer's f32 output as little-endian bytes.
   - There is one case per effect, with the hashes as hex literals in one table.
   - There is no tolerance: it would pass the small changes the check exists to catch.
   - A case Windows hashes differently gets a `cfg_select!` pair, each value exact.
5. **Determinism is by construction.**
   - **No decks hold:** decode-ahead runs deeper than the fixture, as at `crossfade.rs:46`, so no
     feeder runs.
   - **Blocking ops** land through `service` with no audio passing.
   - **Non-blocking ops** are issued from the pulling thread at fixed frame counts. Every pull is a
     whole number of `LOCKSTEP_FRAMES` (`mixer.rs:18`).
   - **Each case sets the resampler**, and fills the correction and crossfeed entry that a
     device-free engine (`heard = None`) resolves through `DeviceMap::for_device`.
6. **The comparison is an example plus a script, Linux only.**
   - The example touches no output backend, so a second OS adds nothing to what it compares.
   - CPU time and peak RSS come from `os.wait4` in the script, which keeps `libc` out of Rust
     (only `allocator.rs` names it).
   - The base revision must already carry the example: the script refuses an older one rather
     than patching it in.
7. **Zero Cargo features stays zero (ADR 18).** A test binary and an example need none.

## Structure

| File | Owns |
|---|---|
| `crates/melodia/tests/common/mod.rs` | `shape`; its header names every binary that mounts the rig |
| `crates/melodia/tests/common/pull.rs` (new, P1) | `pull`, moved out of `mod.rs`: the allocation suite and the example fill a block of their own, so they don't mount it |
| `crates/melodia/tests/common/wav.rs` (new, P0) | `write_wav`, moved from `bit_perfect.rs` |
| `crates/melodia/tests/common/land.rs` (new, P0) | `land`: runs a blocking op on another thread while this one calls the `service` closure it is handed (a closure since P1, so the allocation suite counts each call), moved from `bit_perfect.rs`'s `play_through` |
| `crates/melodia/tests/common/signal.rs` (new, P2) | the seeded test signal: partials and noise, channels that differ, a non-zero first frame; moved out of `audio_thread_allocations.rs` |
| `crates/melodia/tests/common/effects.rs` (new, P2) | how each effect is set on a `PlaybackEngine`, moved out of `audio_thread_allocations.rs`, and the case table: name, mixer rate and setter; read by the fingerprint suite and the example |
| `crates/melodia/tests/audio_thread_allocations.rs` (new, P1) | the only binary with the per-thread counter, and the scenarios |
| `crates/melodia/tests/effect_fingerprints.rs` (new, P2) | the expected hashes and each case's run |
| `crates/melodia/examples/playback_cost.rs` (new, P3) | the only binary with the process-wide counter; plays music per case and prints JSON |
| `scripts/compare-playback.py` (new, P3) | builds both revisions, runs them, reports |

**How the rig is mounted.** Each binary mounts the `common/` files it uses with `#[path]`. An item a
binary leaves unused is a `dead_code` warning, which the gate fails.

**Duplication collapsed first (P0):**

- `bit_perfect.rs`'s writer and its start loop.
- `crossfade.rs`'s header writing: `write_dc_wav` keeps building its DC samples and hands them to
  `write_wav`.

**Not collapsed:** `crossfade.rs`'s paced `drive_until`/`pull_until`. Some of its cases wait on
audio playing out, such as a faded stop's deferred clear (`crossfade.rs:608-636`), and `land`
deliberately plays none.

## Every phase

- **Gates:**
  - `cargo fmt --all`
  - `cargo clippy --all-targets --locked --workspace -- -D warnings`
  - `cargo test --locked --workspace`
- **Comment audit:** every comment line a phase adds passes `code-style.md`'s "Auditing a change".
- **Docs:** a phase updates the docs it makes wrong, in that phase.
- **Ticking off:** each phase is ticked done in its own change, with no commit hash.
- **Line cap:** the example sits under `crates/` but outside `tests/`, so the 800-line cap
  applies to it.

## Phase 0: One rig for the device-free suites

- [x] Move `write_wav` into `common/wav.rs`. `bit_perfect.rs` and `crossfade.rs`'s `write_dc_wav`
      call it.
- [x] Move the start loop into `common/land.rs` as `land`, and have `bit_perfect.rs`'s
      `play_through` call it. Its three tests and their assertions stay as they are: `find` is
      position-independent, so a start that lands with no audio passing changes nothing they check.
- [x] Rewrite `common/mod.rs`'s header for every binary that mounts the rig.
- [x] Gates. `bit_perfect.rs` and `crossfade.rs` stay green.

## Phase 1: An allocation or free on the audio thread fails a test

- [x] Add `allocation-counter = "0.8.1"`, with one manifest line saying why a crate and not our
      own `GlobalAlloc`.
- [x] Split `pull` into `common/pull.rs`, and have `land` take the service call as a closure.
- [x] One measured pull, asserting that `count_total` and `count_current` are both zero, with the
      scenario named in the message. Spelled as `AllocationInfo::default()`, which is the same
      condition: the crate has no `realloc`, so the default's alloc and free are both counted.
- [x] One test per scenario:
  - a track playing through with every effect off;
  - a track playing through with every effect on: EQ bands and preamp, ReplayGain, correction,
    crossfeed, 44.1 kHz into 48 kHz band-limited, and speed 1.25;
  - a seek;
  - a skip over a playing deck;
  - a gapless handover;
  - a crossfade through its overlap and the outgoing deck's drain;
  - a speed change mid-track;
  - one test for each settings change mid-track: EQ band, preamp, correction set and switch,
    crossfeed amount, ReplayGain mode, resampler, volume.
- [x] Fix what the first run finds, at its site (decision 3). It found nothing: all 15 green.
- [x] Break it on purpose and check that exactly the scenarios reaching the break fail, then
      revert. Two breaks: a push onto a `Vec` in `EqSource::next_active`, and dropping a spent
      source in `retire` instead of queueing it. The first failed exactly the 7 with a DSP stage
      engaged, the second exactly the 6 that retire a source; the seek's failure was frees alone.
- [x] Check that the counter stays in its binary: `nm` on another suite's binary finds no
      `allocation_counter` symbol. None in `bit_perfect`; the suite's own carries them.
- [x] Read cpal 0.18.2 for a bound on the block size a host hands over. **Unbounded:** WASAPI
      hands `max_frames_in_buffer - GetCurrentPadding()` frames, and ALSA's `Default` rung takes
      the device's own period.
  - **Bounded:** `staging` (`device.rs:496-498`) is sized to the bound at open, and the grow goes.
  - **Unbounded:** the suite's header names the grow among what it can't see.
  - WASAPI's `restart()` allocation stays either way: it sits in a recovery path that already
    restarts the stream.
- [x] Docs:
  - The suite's `//!` header: which calls it measures, what it can't reach, and why frees count.
  - One line in `testing.md`'s toolbox: allocation counting is `allocation-counter`, in that one
    binary.

## Phase 2: Pinned fingerprints with each effect on

- [ ] Add `blake3` as a dev-dependency of `melodia`.
- [ ] Move `write_signal` and the effect setters (`equalizer`, `replaygain`, `correction`,
      `crossfeed` and their map builders) out of `audio_thread_allocations.rs` into
      `common/signal.rs` and `common/effects.rs`, then add the case table. Every binary mounting
      `effects.rs` must use all of it, so the table goes where the allocation suite reads it or in
      a file only its readers mount.
- [ ] One test per case:
  - equalizer, bands and preamp;
  - limiter, driven by a boost;
  - ReplayGain: track gain, preamp and clipping prevention;
  - headphone correction;
  - crossfeed;
  - crossfade between two tracks;
  - sample-rate conversion, 44.1 kHz into 48 kHz, band-limited and linear;
  - speed above and below 1×;
  - every effect at once.
- [ ] A failure prints the case, the hash it got, and the output's level and peak. It also says
      that an intended change pastes the new hash and gives the why in its commit message.
- [ ] Prove it repeats: run the suite 20 times locally under the default test threads, every run
      green.
- [ ] Prove each case can fail: nudge one parameter per case (a band by 0.01 dB, the crossfeed
      amount, the speed by 0.001), check that only that case fails, then revert.
- [ ] Platforms, read from the first CI run after you push:
  - **A case Windows hashes differently:** it gets its `cfg_select!` pair.
  - **CI's Linux hashes differ from local Linux:** stop. Exact hashes can't hold across two glibc
    versions, so phase 2 is re-planned before anything is pinned.
- [ ] Docs:
  - The suite's header: the update protocol, why the fixtures are WAV, and why the hash comes
    before the encoder.
  - One line in `player/playback/mod.rs`'s stage-order doc (`:3-6`): every stage has a case in this
    suite.
  - A bullet under `CONTRIBUTING.md`'s "Pull requests": a change that alters the sound updates its
    fingerprint and gives the why in the commit.

## Phase 3: Build-to-build cost with no window

- [ ] Add `stats_alloc = "0.1.10"`.
- [ ] `playback_cost.rs --case <name> <files…>`:
  - Plays the files back to back, gapless, through the rig at the case's settings.
  - Pulls one lockstep step at a time. A step the deck held (`PlaybackEngine::held_steps`,
    `backend/reads.rs:58`) is counted and left out of the digest.
  - Prints one JSON line: minutes of music, allocations, bytes allocated, held steps and a blake3
    digest.
  - Writes through a locked stdout, since `print_stdout` fails the gate.
- [ ] `compare-playback.py --music DIR [--base REV] [--runs N]`, where the base defaults to the
      merge base with `main`.
  - **Build:**
    - The base goes in a detached worktree under `target/`.
    - Both build with `cargo build --release --locked -p melodia --example playback_cost` into one
      shared target directory, so dependencies build once. Each binary is copied out after its
      build.
    - The two binaries are compared with `cmp` first. Identical binaries are reported, and the
      script stops.
    - A base without the example is refused.
  - **Run:** base and head alternate, one process per case and run.
  - **Report**, per case:
    - median and range of CPU milliseconds per minute of music;
    - allocations and KiB allocated per minute;
    - peak RSS;
    - output **identical**, **differs**, or **unstable** (a side disagrees with itself, or a run
      held);
    - the run's wall time.
- [ ] Run base against base once to show the noise floor. The figures go in the PR.
- [ ] Add a deliberate cost (the EQ run twice per sample) and check two things: the CPU column
      rises above the base-against-base spread, and the output reads **differs**. Revert.
- [ ] Docs:
  - The script's docstring is its usage, as `measure-footprint.py`'s is.
  - A bullet under `CONTRIBUTING.md`'s "Pull requests": a PR touching playback runs the comparison
    and puts its table in the description.
  - `CLAUDE.md` gains nothing: it is already past its 200-line budget.

## Phase 4: Tests

- [ ] Whatever the hand checks and validation show is worth pinning beyond the suites themselves,
      on your go.

## Verification

- **Phase 1 hand check:** you read one deliberate failure's message and judge whether it says
  where to look. Done: three planted allocations (the correction bank's design, the converter's
  weighing, one encoder format) were each found from the messages and the set of failing tests
  alone. The message now gives the block's frame count, so a count reads as per frame or not.
- **Phase 2 hand check:** one deliberate failure, plus the update protocol followed once end to
  end.
- **Phase 3 hand check:** you run `python3 scripts/compare-playback.py --music <dir>` on your own
  music, base against base first.
- **Before the PR:** `/validate-changes` on the branch, `/code-review`, then `/doc-style branch`.
