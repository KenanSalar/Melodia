# Plan: Playback regression checks (an allocation-free audio thread, effect fingerprints, build-to-build cost)

Status: **in progress** (phases 0 and 1 done on Linux, phase 2 waiting on its first CI run and
phase 3 on its hand check, every Windows hand check open) · Owner: Kenan · Created: 2026-11-29 ·
Issue #185, branch `chore/playback-regression-checks`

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

- **Unchanged:** everything the app does; `bit_perfect.rs`'s three tests and what they assert.
- **Changed:** blake3, 1.8.7 to 1.8.8. It is the one change here that reaches the release binary,
  release jobs building neither test binaries nor examples, and it computes every hash as before.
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
   - It is blake3 (already a workspace dependency) over the mixer's f32 output as little-endian bytes.
   - There is one case per effect, with the hashes as hex literals in one table, each beside its
     case's level and peak to two decimals, so a failure shows what moved.
   - There is no tolerance on the hash: it would pass the small changes the check exists to catch.
   - A case Windows hashes differently gets a `cfg_select!` pair, each value exact.
5. **Determinism is by construction.**
   - **No decks hold:** decode-ahead runs deeper than the fixture, as at `crossfade.rs:46`, so no
     feeder runs.
   - **Blocking ops** land through `service` with no audio passing.
   - **Non-blocking ops** are issued from the pulling thread between pulls, at fixed frame counts,
     so each lands where the last pull ended.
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
| `crates/melodia/tests/common/signal.rs` (new, P2) | the seeded test signal (sawtooths and noise, channels that differ, a non-zero first frame) written to a `Fixture` in `MATCHING`'s shape, and `DECODE_AHEAD`, deep enough to decode it whole; moved out of `audio_thread_allocations.rs` |
| `crates/melodia/tests/common/device.rs` (new, P3) | the `Device` (rate and resampler), `MATCHING`, `CONVERTING`, and `engine(decode_ahead)`, which builds a device-free engine; moved out of `signal.rs`, since the example plays music rather than the signal |
| `crates/melodia/tests/common/effects.rs` (new, P2) | how each effect is set on a `PlaybackEngine`, its settings and `every_effect`, moved out of `audio_thread_allocations.rs`. Each suite holds its own crossfade length since P3, the example making no transition |
| `crates/melodia/tests/common/cases.rs` (new, P3) | `Case` (name, device, speed, settings) and the ten cases besides the crossfade, moved out of `effect_fingerprints.rs` when the example became their second reader. Each binary lists its cases itself, since a list here would be dead in the suite |
| `crates/melodia/tests/audio_thread_allocations.rs` (new, P1) | the only binary with the per-thread counter, and the scenarios |
| `crates/melodia/tests/effect_fingerprints.rs` (new, P2) | the pinned fingerprints (level, peak and hash), each case's run, and the crossfade case |
| `crates/melodia/examples/playback_cost.rs` (new, P3) | the only binary with the process-wide counter, its case list (the shared ten plus every effect off), the gapless play loop and the JSON line |
| `scripts/compare-playback.py` (new, P3) | builds both revisions, runs them, reports |

**How the rig is mounted.** Each binary mounts the `common/` files it uses with `#[path]`, the
example through `../tests/common/`. An item a binary leaves unused is a `dead_code` warning, which
the gate fails.

**Duplication collapsed first (P0):**

- `bit_perfect.rs`'s writer and its start loop.
- `crossfade.rs`'s header writing: `write_dc_wav` keeps building its DC samples and hands them to
  `write_wav`.

**Not collapsed:**

- `crossfade.rs`'s paced `drive_until`/`pull_until`. Some of its cases wait on audio playing out,
  such as a faded stop's deferred clear (`crossfade.rs:608-636`), and `land` deliberately plays
  none.
- The suite's `hash_of` and the example's streamed blake3. The suite keeps its output for level
  and peak, and the example's is minutes long.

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
- [ ] Phase 0's Windows hand check (Verification).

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
- [ ] Phase 1's Windows hand check (Verification).

## Phase 2: Pinned fingerprints with each effect on

- [x] Add `blake3` as a dev-dependency of `melodia`, inheriting the workspace's version, which this
      branch bumps to 1.8.8. The store's build pins the blake3 of 14 shipped migrations and still
      builds, and the 48 kHz fingerprints match across both versions.
- [x] Move `write_signal` and the effect setters (`equalizer`, `replaygain`, `correction`,
      `crossfeed` and their map builders) out of `audio_thread_allocations.rs` into
      `common/signal.rs` and `common/effects.rs`. The case table stays in the suite, its only
      reader until P3. Two settings were retuned so each single-effect case stays under the
      limiter's knee (−3 dBFS; the signal peaks at −7.55):
  - the EQ preamp is a cut;
  - the tags overstate the track peak, so clipping prevention binds.
- [x] One test per case:
  - equalizer, bands and preamp;
  - limiter, driven by a boost: ReplayGain's, uncapped, since the EQ preamp clamps at +6 dB,
    inside the knee;
  - ReplayGain: track gain, preamp and clipping prevention;
  - headphone correction;
  - crossfeed;
  - crossfade between two tracks;
  - sample-rate conversion, 44.1 kHz into 48 kHz, band-limited and linear;
  - speed above and below 1×;
  - every effect at once.
- [x] A failure prints the case, and what it heard (level, peak and hash) against what is pinned.
      It also says that an intended change pastes what it heard and gives the why in its commit
      message. A deck that held fails first, so feeder timing never reads as a changed sound. A
      pinned level left stale beside a new hash fails too.
- [x] Prove it repeats: run the suite 20 times locally under the default test threads, every run
      green.
- [x] Prove each case can fail: nudge one parameter per case (a band by 0.01 dB, the crossfeed
      amount, the speed by 0.001), check that it fails its case, and every effect at once where
      that case shares the setting, then revert. Eleven nudges, each failing exactly that set; the
      limiter's own threshold failed the limiter case alone, so no other case reaches the knee.
- [ ] Platforms, read from the first CI run. `pr-validation.yml` runs only on a PR into `main` or a
      dispatch, so this one is dispatched on the branch once phase 3 is pushed:
  - **A case Windows hashes differently at the pinned level and peak:** that is rounding, and it
    gets its `cfg_select!` pair. A level that moves too is a real difference, to find before
    pinning anything.
  - **CI's Linux hashes differ from local Linux:** stop. Exact hashes can't hold across two glibc
    versions, so phase 2 is re-planned before anything is pinned.
- [x] Docs:
  - The suite's header: the update protocol, why the fixtures are WAV, and why the hash comes
    before the encoder.
  - One line in `player/playback/mod.rs`'s stage-order doc (`:3-6`): a stage that shapes the
    sound has a case in this suite.
  - A bullet under `CONTRIBUTING.md`'s "Pull requests": a change that alters the sound updates its
    fingerprint and gives the why in the commit.
- [ ] Phase 2's Windows hand check (Verification).

## Phase 3: Build-to-build cost with no window

- [x] Split `Device` out of `signal.rs` into `common/device.rs`, its `engine` taking the
      decode-ahead depth, and move `CROSSFADE_MS` out of `effects.rs` into each suite. Mounted
      whole, both files would leave the example items it never uses.
- [x] Move `Case` and its table out of `effect_fingerprints.rs` into `common/cases.rs`, which the
      suite and the example mount. The crossfade case stays in the suite: its test makes the
      transition, which the example's gapless run can't. Every pinned hash held through the move.
- [x] Add `stats_alloc = "0.1.10"`.
- [x] `playback_cost.rs --list | --case <name> <folder>`:
  - Plays the folder's top-level audio (the app's `is_audio_extension`), sorted by name, back to
    back and gapless at the case's settings, `BAKED_GAIN` on every file. After each block it
    advances as the monitor's tick does: claim the handover, `collect_spent`, preload the next.
  - **Each file decodes whole before it mounts**, the depth past the longest file. At the app's
    depth a pull faster than real time drains the ring while its feeder naps for a tenth of that
    depth (`sample_ring.rs:151`, `decode_ahead.rs:57`), and the deck holds. So no feeder thread
    runs, and nothing in the output depends on timing. The cost is peak RSS holding two whole
    files: it compares builds, not the app's footprint.
  - Pulls host-sized blocks and streams them into blake3. Held steps are reported as a guard and
    stay at zero.
  - Its list adds every effect off, the path a default listener plays.
  - Prints one JSON line: music length, allocations (reallocations included), bytes allocated,
    held steps and the digest. Writes through a locked stdout, since `print_stdout` fails the
    gate.
  - Checked by hand:
    - Two runs give one digest and one allocation count.
    - With every effect off, three generated FLACs digest the same as one file holding all three:
      the run is gapless and sample-exact.
- [x] `compare-playback.py --music DIR [--base REV] [--runs N]`, where the base defaults to the
      merge base with `main`.
  - **Build:**
    - The base goes in a detached worktree at `target/compare-playback/base`, kept between runs.
    - Both build with `cargo build --release --locked -p melodia --example playback_cost` into one
      shared target directory, so dependencies build once. Each binary is copied out after its
      build.
    - The two binaries are compared with `cmp` first. Identical binaries are reported, and the
      script stops.
    - A base without the example is refused.
  - **Run:** one process per case and run, reaped with `os.wait4`. Base and head alternate, the
    first of each pair flipping every run. The cases are those both binaries' `--list` names.
  - **Report**, per case:
    - median and range of CPU milliseconds per minute of music;
    - allocations and KiB allocated per minute;
    - peak RSS;
    - output **identical**, **differs**, or **unstable** (a side disagrees with itself, or a run
      held).

    A footer gives the music's length and the build and measuring wall times.
  - Checked: the refusals, and the measuring and report half, with one debug binary as both sides.
- [x] Run with head at the base revision. Base against base stops at the `cmp` guard if two builds
      of one revision come out identical, and each side's range across runs already is the noise
      floor.
  - **Identical binaries:** the guard works.
  - **Different binaries:** the build differs between checkouts, and this run is the noise floor.

  Identical: the worktree's build and the repo's are the same binary, and the script stopped.
- [x] Add a deliberate cost (the EQ run twice per sample) and check three things:
  - the CPU column rises above base's range in the two cases that engage the EQ;
  - their output reads **differs**;
  - every other case reads **identical**.

  Reverted. On three generated minutes, 5 runs each:
  - All three held, the two EQ cases rising far past base's range (the equalizer from 180 to
    290 ms/min).
  - The limiter, ReplayGain and correction cases rose past it too, with output identical. That is
    the plant's own cost: they run `next_active`, where the doubled loop walks the ten inactive
    bands twice per sample. The cases that skip it stayed inside their range.
  - The crossfeed case runs it too (an engaged crossfeed clears `bypass`). Over 21 runs per build
    its median rose by about 2%, and the plant's fastest run was slower than base's median, but
    that median stayed inside base's range, which one slow base run widened. The range rule takes
    more runs to show a shift that small.
  - Each side's range sat within about 1%.
  - Allocations, KiB and peak RSS didn't move.
  - Building both sides took about 5 minutes, since each checkout's workspace crates replace the
    other's in the shared target directory; measuring took about one.
- [x] Docs:
  - The script's docstring is its usage, as `measure-footprint.py`'s is.
  - A bullet under `CONTRIBUTING.md`'s "Pull requests": a PR touching playback runs the comparison
    and puts its table in the description.
  - `testing.md`'s toolbox line names `stats_alloc`, in the example alone.
  - `CLAUDE.md` gains nothing: it is already past its 200-line budget.
- [ ] Phase 3's Windows hand check (Verification).

## Phase 4: Tests

- [ ] Whatever the hand checks and validation show is worth pinning beyond the suites themselves,
      on your go.
- [ ] Phase 4's Windows hand check (Verification).

## Verification

- **Phase 1 hand check:** you read one deliberate failure's message and judge whether it says
  where to look. Done: three planted allocations (the correction bank's design, the converter's
  weighing, one encoder format) were each found from the messages and the set of failing tests
  alone. The message now gives the block's frame count, so a count reads as per frame or not.
- **Phase 2 hand check:** one deliberate failure, plus the update protocol followed once end to
  end. Done:
  - Three planted production changes were each found from the set of failing tests alone: the
    crossfeed's cutoff, a digit swap in the band-limited kernel's window, and an off-by-one in the
    crossfade ramp.
  - Their messages printed a level and peak with nothing to compare against. So the table now
    pins both beside the hash, and a failure prints heard against pinned.
  - The cutoff change, taken as intended, was pasted from its message and ran green, then
    reverted.
- **Phase 3 hand check:** you run `python3 scripts/compare-playback.py --music <dir>` on a folder
  of your own music, and judge whether the table says what a change costs.
- **Before the PR:** `/validate-changes` on the branch, `/code-review`, then `/doc-style branch`.

### Windows hand checks

On your Windows machine, with the branch pulled. CI's `windows-latest` runs the same suites, but
two things it can't settle:

- **Green isn't proof.** CI only shows them green, and a counter that never counts would be green
  too.
- **Its Windows is a server image.** The UCRT that carries Windows' maths ships with the OS, so its
  hashes and yours can disagree, as two glibc versions can.

The checks:

- **Phase 0:** every binary mounting the rig is green.
  `cargo test --locked --workspace --test bit_perfect --test crossfade --test sample_rate_conversion --test stream_rate`
- **Phase 1:**
  - `cargo test --locked --workspace --test audio_thread_allocations`: all 15 green. Windows' std
    reaches the allocator by its own paths, so this is the claim itself on that OS.
  - Plant phase 1's first break again, a push onto a `Vec` in `EqSource::next_active`. The same 7
    scenarios fail, which shows the counter counts there. Revert.
- **Phase 2:** `cargo test --locked --workspace --test effect_fingerprints`, then 20 runs:
  `for ($run = 1; $run -le 20; $run++) { cargo test --locked --workspace --test effect_fingerprints -q; if ($LASTEXITCODE -ne 0) { "run $run failed"; break } }`
  - **All green:** Windows rounds as Linux does, and nothing is pinned.
  - **A case fails at the pinned level and peak:** rounding. Compare its heard hash with CI's
    Windows run. If they agree, that hash gets the case's `cfg_select!` pair. If the two Windows
    disagree, exact Windows pins can't hold across Windows builds: stop and re-plan, as for two
    glibc versions.
  - **A level or peak moves:** a real difference, found before anything is pinned.
- **Phase 3:** the comparison script is Linux only (decision 6), so this checks the example alone.
  Run `cargo run --release --locked -p melodia --example playback_cost -- --case "every effect at once" <folder>`
  twice on the same music. Each run prints one JSON line with no held steps, and both print the
  same digest.
- **Phase 4:** the new tests are green on Windows too.
