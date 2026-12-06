# Plan: a song change keeps one reader, now-playing waits for a listen, a pause trims the heap

Status: **proposed** · Owner: Kenan · Created: 2026-12-06 · Issue #213

> **Validated 2026-12-06** against `e76279cd`, the measurement of 2026-12-05 (0.24.0, installed
> release build, pids 7829 and 17323), three read-only code traces (every database read and write
> a song change causes; the lane, its tests and every doc restating it; prior art) and the sources
> of libsqlite3-sys 0.40.0 (SQLite 3.54.1) and sqlx-core 0.9.0.

Working doc. Tick a step in the change that lands it; delete the doc when Phase 7 lands.

## Context

**What you see today.**

- Memory climbs while you skip through songs and stays higher afterwards, even replaying the same
  queue. Two causes, measured 2026-12-05:
  - NVIDIA's egl-wayland2 1.0.2 keeps one Wayland event per frame drawn under explicit sync, with
    no bound: 8,048 events (1.75 MiB) after the runs and some fast clicking. Not Melodia's, and out
    of scope: fixed upstream in 6235dd8, unreleased on 2026-12-06.
  - Each song change opens extra database readers, which stay open while songs keep changing and
    close a minute after the last change; glibc keeps what they free. With the driver's part off
    (`__NV_DISABLE_EXPLICIT_SYNC=1`) the skip run ended 2.3 MiB above where it began (31.8 to
    34.1 MiB Anonymous), 0.49 MiB live and 1.69 MiB freed but kept. Bounded: it plateaus after
    about ten skips, and a 50-skip burst added nothing.
- Last.fm and ListenBrainz show "now playing" for every song you skip past, the instant it starts.
  A 50-skip burst is up to 50 row reads and up to 100 requests, detached and never cancelled, each
  allowed 10 s to connect and a minute per read (`melodia-net/src/services/net/mod.rs:26-27`).
- With the lyrics panel showing and the automatic lookup on, every song you skip past that has no
  sheet of its own or stored answer starts a lookup of one or two requests that nothing cancels.
  They queue behind the lyrics pacer's 350 ms floor, and the song you land on waits behind them.
- At `e76279cd`, the note in `crates/melodia-app/src/tasks/heap_trim.rs:5-7` blamed the
  long-session climb on Wayland closures piling up under Melodia's repaint rate with Now Playing
  open.

**Why.**

- Four tasks read the database the moment the playing song changes (Now Playing closed, the
  measured settings; [Evidence](#reads-and-writes-on-a-song-change)). They wake on the same
  view-model send on different runtime threads, and the reader lane opens a connection whenever a
  call finds none idle (`melodia-store/src/database/pool/lane.rs:135`), up to the band of four
  (`database/mod.rs:72-74`). Skipping every few seconds reuses all four before any reaches the
  minute's idle timeout. Each costs its schema, statement cache, a 48,000 B lookaside and an
  87,360 B page-cache block: x2 to x6 and x1 to x5 of those chunks while skipping.
- The scrobble detector emits now-playing at a play's start (`scrobble/detector.rs:73`), and the
  service spawns one request per provider for each (`scrobble/mod.rs:322,335`).
- The lyrics reseed drops the abort handle `spawn_landing` answers (`now_playing/lyrics/sheet.rs:68`),
  so a lookup a newer song overtook runs to its end and its answer is thrown away on landing.
- The heap-trim note predated finding the driver's queue.

**What you'll see after.**

- A skip run, a natural song end and a page load keep one reader open; a second opens only for a
  read that is still running after a short wait. Memory after a skip run ends near where it began,
  less the sub-page fragments glibc can't return (0.7 to 0.9 MiB in these runs).
- Now-playing reaches the providers five seconds into a song you stay on. A burst of skips ends in
  one request per provider, for the song you land on, and skipped songs read no row.
- Skipping with the lyrics panel showing looks up the song you land on at the pacer's next slot; a
  skipped song's lookup stops while it waits its turn, before it sends.
- Pausing or stopping for 76 s hands back whatever was freed by then (a manual `malloc_trim` on
  the running app returned 1.06 MiB on 2026-12-05).

**What keeps working**, unchanged: every list, view and the bar as they load today; scrobbles
(threshold, timestamp, queue, retries); radio's now-playing; Discord presence and its four-second
throttle; lyrics for a song you stay on, as fast as today; the lyrics finder; the lyrics pacer and
its `Retry-After` stop; startup's two trims and every trim after a view or dialog lets go; the writer lane;
gapless and crossfade; idle memory.

## Decisions settled here

1. **The pool fixes the burst, not its callers.** The four reads live in two crates with nothing
   to coordinate them, the notes' own list of them was wrong once, and the next task reading on a
   song change would undo a caller-side fix. Lowering the band instead would make one slow read
   hold up every other.
   - **Rule:** a call that finds no idle reader while another call holds one waits up to
     `CHECK_IN_GRACE` for a check-in before opening a connection.
   - **Decided on the async side, under the idle lock,** beside a count of checked-out
     connections. Counted on the blocking thread, two calls woken by one send would both see
     nothing checked out and both open, which is exactly this burst.
   - **`CHECK_IN_GRACE` is sized from Phase 0's measured cost of opening a reader**, so a waiting
     call is never slower than an open would have been unless the read it waits on is slow too.
     It is 3 ms: an open took a 1.6 ms median (2.4 ms p90), 2.5 ms with its first statement's
     schema load, and a song-change read holds its connection 0.22 ms at most
     ([Before column](#before-column)).
   - A capacity-1 lane (the writer, the in-memory test pool) can never wait: the caller holding
     the only permit always finds nothing checked out.
   - Prior art: sqlx-core 0.9.0 opens at once whenever it is below its maximum
     (`pool/inner.rs:275-292`), which is today's behaviour. This is a deliberate departure, argued
     at `CHECK_IN_GRACE`'s doc comment.
2. **Now-playing waits for five seconds of played time, counted in the detector.**
   `DetectorState` already sums real playback from the 500 ms position ticks
   (`detector.rs:79-102`), so the wait is a threshold on it: no timer in the task, a pause holds
   it, a seek adds nothing, a restart waits again, and it is tested where the detector is.
   - Five seconds is a choice, not a measurement: under the shortest scrobble threshold (15 s for a
     30,001 ms track, `model_tests.rs:88`), so every scrobbled play has sent its now-playing first.
     A track shorter than five seconds never sends one; tracks of 30 s or less never scrobble
     anyway.
   - Prior art: fooyin, rox, nori and Strawberry's Last.fm path send at once. Strawberry's
     ListenBrainz path keeps only the newest pending now-playing and sends it on a zero-delay
     timer, held back while the server rate-limits (`listenbrainzscrobbler.cpp:409-423,550,600-616`),
     the closest precedent. The departure is argued at the constant: the burst above.
   - Radio stays as it is: `LiveDetector` gets no position ticks and reads no row.
3. **One trim per pause, edge-triggered, owned by `heap_trim.rs`.** It arms when the status leaves
   playing or loading for paused or stopped, fires `IDLE_CONNECTIONS_CLOSED_WITHIN` +
   `AFTER_POOL_CLOSES` (76 s) later, and disarms if playback resumes or the app quits. An edge, not
   a level: a launch restores idle, stopped (`PlayerState::default`,
   `melodia-engine/src/player/engine/state/mod.rs:90`) or paused for a station (`restore_station`,
   `state/persistence.rs:55`), with startup's second trim already due at that moment. The delay
   counts from the pause, so reads made while browsing paused can still be open when it fires;
   those wait for the next pause.
4. **The view model carries `PlaybackStatus`, not its string.** Five files compared
   `vm.status` against string literals at `e76279cd` (`bridge.rs:297`, `tray_bridge.rs:329`,
   `live_detector.rs:65`, `detector.rs:52`, `discord/model.rs:155-164`), and Phases 4 and 5 add
   readers. Collapsed first, so a renamed status fails to compile at every reader and a new one
   at every exhaustive match. `MediaControlsSync::sync` and `Published::{changes, record}`, which
   took the enum beside the view model for want of it there, read it off the view model.
5. **A newer song cancels the lyrics lookup it overtakes; nothing delays one.** A sheet's first
   line can come within seconds of the start, so a wait like now-playing's would draw lyrics late
   on every song.
   - `LyricsUi` keeps the `AbortHandle` `spawn_landing` already answers (`ui/landing.rs:18`), and
     both places a claim ends abort it: a new claim (`mark_loading`) and a release (`release`, on
     Now Playing closing or lyrics switching off).
   - A skipped song's lookup then stops while it waits on the pacer. An aborted one lands as
     `None`, read as nothing found, so the landing checks a ticket that moves wherever a claim
     ends, not the track id: closing and reopening Now Playing, a lookup switch turned on, lyrics
     off and on, and a finder pick each claim the same song again mid-lookup.
   - The cost: a lookup aborted mid-request stores no answer, so that song asks again when it next
     plays.
   - The automatic lookup only: the finder's search is asked for, and runs to its end.
6. **Out:** the driver workaround (precedent if 1.0.3 slips: `prepare_process`'s `set_var`,
   `crates/melodia/src/main.rs:168`); lowering the band; radio's now-playing; carrying track links
   on `TrackSummary` (the pool makes it unneeded); the sub-page fragments; fetching the next queued
   song's lyrics ahead of its start.

## Structure (who owns what afterwards)

| File | Owns |
|---|---|
| `melodia-store/src/database/pool/lane.rs` | the burst rule: the checked-out count beside the idle stack, `CHECK_IN_GRACE`, wait-then-open |
| `melodia-store/src/database/mod.rs` (`init_database`) | the band, now the ceiling for reads still running past the grace |
| `melodia-engine/src/player/engine/state/view_model.rs` | `PlayerViewModelLight::status: PlaybackStatus` |
| `melodia-engine/src/player/engine/types.rs` | `PlaybackStatus::is_idle`, read by the play/pause toggle and the idle trim |
| `melodia-views/src/ui/shell/bridge.rs` | the one `as_str()` left, for Slint's `status` |
| `melodia-integrations/.../scrobble/detector.rs` | `NOW_PLAYING_AFTER_MS` and when now-playing fires |
| `melodia-views/src/ui/now_playing/lyrics/{mod.rs,sheet.rs}` | the in-flight lookup's abort handle and the claim's ticket, both moved wherever a claim ends |
| `melodia-app/src/tasks/heap_trim.rs` | every scheduled trim: startup's two and the idle one |
| `melodia/src/boot/tasks.rs` | hands `heap_trim::spawn` the state it watches |

## Every phase

- `cargo fmt --all`, `cargo clippy --all-targets --locked --workspace -- -D warnings`,
  `cargo test --locked --workspace`; a phase touching only markdown runs none.
- Comments audited against `code-style.md`'s "Auditing a change"; `/doc-style` loaded first.
- The docs a phase makes wrong change in that phase (listed per phase).
- No file nears 800 lines: `lane.rs` 251, `detector.rs` 144, `heap_trim.rs` 45, the lyrics panel's
  `mod.rs` 351 and `sheet.rs` 230, `view_model.rs` and the five status readers well under.
- A test the phase breaks is fixed in the phase; new tests wait for Phase 7.
- Every run launches only on Kenan's ask: fresh release builds of the commits either side in
  detached worktrees (`cmp` before measuring), `Melodia-dev` with backup and restore, Last.fm,
  ListenBrainz and Discord off, `__NV_DISABLE_EXPLICIT_SYNC=1`, transport over MPRIS, quit from
  the tray. With those integrations off a song change makes two reads, so today opens two readers
  where the notes' settings opened four; the rule shows the same way (two to one).

## Phase 0: before

- [x] Before column: the notes' skip test (25 Next 6 s apart twice, then 50 at 0.25 s) on a build
  of `main`: Anonymous and heap census before and after, the 48,016 B and 87,376 B chunk counts,
  open fds, and launch to the first library page, timed by the probe below since `main` logs no
  line there ([Before column](#before-column)).
- [x] Size `CHECK_IN_GRACE`: a throwaway build (never committed) logging how long each reader open
  takes and how long each song-change read holds its connection. The patch is kept as
  `target/song-change/lane-probe.patch` for Phase 3's timing.
- [x] Pin down the 0.57 MiB run 1 kept: censuses either side of a natural song end and its preload
  kept nothing. The step is `image_decode`'s per-thread resizer scratch, live by design and bounded
  by `RESIZER_SCRATCH_CAP` ([Before column](#before-column)).

## Phase 1: the heap-trim note

- [x] `heap_trim.rs:5-8` names the source: egl-wayland2 1.0.2 never dispatching the queue it puts
  the window's buffers on under explicit sync, growing with frames drawn in any view, live memory
  `malloc_trim` can't return, fixed upstream in 6235dd8. "Must not become periodic" stays.

## Phase 2: the view model carries the status enum

- [x] `PlayerViewModelLight::status` becomes `PlaybackStatus`; `to_view_model_light` stops calling
  `as_str()`; the five readers match the enum and `bridge.rs:296` converts for Slint;
  `MediaControlsSync::sync` and `Published::{changes, record}` drop their status parameter.
- [x] Fixtures (`melodia-engine/.../fixtures.rs:92`) and every test building a view model from a
  string take the enum.

## Phase 3: a burst of reads shares one reader

- [x] `lane.rs`: the checked-out count beside the idle stack, the wait-then-open decision in
  `run` before the blocking hop (the popped connection travelling into it), `check_in` waking
  every waiter (a `notify_one` nobody waits for keeps a permit, ending the next burst's wait at
  once), `closing` re-checked after a wait. The reaper and `close` keep their shape.
- [x] Docs: `lane.rs`'s `//!` and `Lane::file`'s doc ("opened on first use"),
  `init_database`'s band comment (`database/mod.rs:70-74`).
- [x] After column against Phase 0's build: one reader through the skip run and the 50-skip burst,
  the chunk counts at their idle values, Anonymous after the run, and launch-to-first-page within
  noise of the before column. Launch timing applies the same probe patch to the after commit, and
  Anonymous is compared net of the resizer's 593,904 B scratch chunk, which comes and goes with the
  blocking thread holding it.

## Phase 4: now-playing after five seconds of play

- [x] `detector.rs`: `NOW_PLAYING_AFTER_MS`, held under the shortest scrobble threshold by a const
  assertion, and now-playing emitted from `on_position` on the tick whose played time crosses it,
  after a track change and a restart alike. The accumulator only grows within a play, so the
  crossing fires once per play with no flag to reset.
- [x] A play's played time counts from the view model's position at its start, not from 0. The
  hand check found it: a launch's restored track resumed at its saved 3.9 s, and the jump there
  counted as played time under `SEEK_GUARD_MS`, so its now-playing went out 1.6 s after Play.
- [x] The detector tests asserting now-playing at a play's start (`detector_tests.rs`, ten of its
  twelve) assert that a play's start sends none, and three of them that the tick crossing the
  threshold sends it.
- [x] Docs: `detector.rs:5` ("once at each play's start"), `Effect::NowPlaying`'s doc (`:24`),
  `on_view_model`'s doc (`:46-47`).
- [x] By hand with a provider connected (Kenan's account, his call): a burst of skips shows one
  now-playing on the profile, for the song landed on.
  - Run on 2026-12-06 on a `cargo mcp` build: play the restored song, 12 `Next`s a second apart,
    stay 12 s, stop. Audio went to a null sink, Discord was off, and the scrobble queue was emptied
    for the run, then restored.
  - ListenBrainz's public playing-now, polled every 0.5 s, showed the played song about 5.5 s after
    Play and kept it through all 12 skips. The landed song appeared about 5.6 s after its `Next`.
    None of the 11 skipped songs appeared, and no listen was recorded.
  - Last.fm is checked from the app's side only: its `user.getrecenttracks` needs a Pro key, and
    the profile page sits behind a bot challenge. Its request goes out from the same
    `update_now_playing` call, and no `Last.fm now-playing failed` line was logged.

## Phase 5: a trim once playback goes idle

- [x] `heap_trim::spawn` takes the view-model receiver; the idle trim per Decision 3, logged at
  debug when it fires; `boot/tasks.rs:42` passes it.
- [x] `PlaybackStatus::is_idle` holds the playing-or-loading against paused-or-stopped split, which
  `player_toggle_play_pause` matched on alone before the idle trim needed it too.
- [x] Docs: `heap_trim.rs`'s `//!` ("Two heap trims after startup"),
  `scripts/measure-footprint.py:129-133` ("which no switch triggers": none of the default
  scenarios pauses). ADR 0030's trim bullet
  (`docs/adr/0030-memory-is-a-product-requirement.md:27-29`) gets a dated amendment, the decision
  standing while the fact moved (`docs/adr/README.md:124-126`).
- [x] Check: pause after a skip run, and 76 s later the census shows the freed whole pages
  returned; resume before 76 s and nothing fires ([Final column](#final-column)).
- [x] Final column, the branch's last memory change: Phase 0's skip test on a build of this phase's
  commit, then a pause and a census 76 s later, against the
  [Before column](#before-column) and net of the resizer's scratch chunk. It confirms what
  [Context](#context) promises after: memory ends near where it began, less the sub-page fragments.

## Phase 6: a newer song cancels the lyrics lookup it overtakes

- [x] `LyricsUi` holds the lookup's `AbortHandle` and a claim ticket; `reseed` stores what
  `spawn_landing` answers, and `mark_loading` and `release` move the ticket and abort the one they
  replace, per Decision 5. The landing takes its own handle, which would otherwise keep the
  finished task's allocation until the next claim.
- [x] Docs: the kick's comment in `source_change.rs:101-104` ("drops a result a newer song
  overtook"). The landing's claim check in `sheet.rs` becomes the ticket check, which still catches
  a lookup that finished before its abort.
- [x] By hand, the online and automatic lookups on for the run (Kenan's call, it reaches lrclib),
  on songs with no stored answer: a burst of skips with Now Playing open adds answers to
  `<data>/lyrics/` for the song landed on and any lookup that finished before the next skip, not
  one per song passed; the landed song's sheet draws as quickly as a single change's does today.
  Closing and reopening Now Playing mid-lookup, and a Find lyrics pick applied while the same
  song's automatic lookup runs, show Loading and then the sheet, with no "No lyrics found" between.
  - Run on 2026-12-06 on a `cargo mcp` build, against a debug build of `0b9b6d36` from a detached
    worktree. Audio went to a null sink, Last.fm, ListenBrainz and Discord were off, and
    `Melodia-dev` was restored from a backup after.
  - HTTPS went through a local proxy that logged lrclib's traffic and could hold its answers back.
    The panel's heading was polled through the MCP server about every 15 ms.
  - The queue was twelve vocal tracks from `~/Music/1/`. The burst was six `Next`s 0.15 s apart,
    after one single change.
  - Burst, before against after: 6 requests against 4, and answers stored for 5 skipped songs
    against 3. In the after build two skipped lookups ended on the pacer without sending, and the
    three stored had finished before the next skip.
  - The landed song's answer was stored 338 ms (before) and 337 ms (after) from its `Next`, each one
    pacer slot. The pacer serves its waiters in no set order, so the before build's landed lookup
    took that slot here, and its two skipped lookups still waiting sent after it.
  - Close and reopen, lrclib's answers held 3 s: closing dropped the held request, the reopen sent
    a new one, and the panel went from Loading to the sheet, with the two 0.8 s and 93 ms apart.
  - Finder pick, the automatic lookup's answer held 9 s: applying the pick aborted it, and the panel
    drew the pick 0.1 s later and kept it for the next 20 s, past the aborted lookup's landing.

## Phase 7: Tests

## Evidence

### Reads and writes on a song change

Traced 2026-12-06. Reader lane unless marked.

| Read | Where | Runs |
|---|---|---|
| the queue window's new record (window is current -2 to +3) | `tasks/queue_window.rs:98` | every Next that moves the window onto an unheld id |
| the bar's album, artist and genre links | `ui/track_links.rs:109` | every change, every view |
| the scrobble row | `tasks/scrobble.rs:168` | while a provider is ready (`:120`) |
| the lead artist for Discord's cover | `tasks/discord_presence.rs:184` | armed, artwork on, both tags, not cached, past the 4 s throttle |
| Now Playing's chips | `now_playing/source_change.rs:175` | only while artwork renders (`:77`): Now Playing open, or the miniplayer's large layouts or backdrop |
| Up Next | `now_playing/up_next.rs:327` | Now Playing open or the miniplayer showing (`:59`) |
| play and skip counts (writer) | `tasks/play_count_flusher.rs:121,128` | batched 2 s; a skip counts only before halfway |
| play stats after a play-count flush | `playlists/grid.rs:156` and the open detail | a natural end, while the playlists section is active |
| the credit behind a lyrics lookup | `library/lyrics/online.rs:85` | the lyrics panel drawn, lyrics and both lookup switches on, no sidecar, timed tag or stored answer |

No database access on a change: MPRIS, the tray, gapless and crossfade (window records only), the
playing-row highlight (a Slint binding). `last_position` writes every 30 s of playback.

### Before column

Measured 2026-12-06 under [Every phase](#every-phase)'s conditions, audio to a null sink:

- **Build:** a release build of `main` (`e76279cd`) in a detached worktree at
  `target/song-change/main`.
- **Library:** `Melodia-dev`, 51,025 tracks.
- **Queue:** the 26-song Synthwave playlist on repeat, with its detail open.
- **Skip test:** the notes' sequence, landing on a 233 s song.

| Census (MiB) | Anonymous | Live | Free whole pages | Fragments | 48,016 B | 87,376 B | fds |
|---|---|---|---|---|---|---|---|
| stopped, 90 s after launch | 34.52 | 18.08 | 0.11 | 1.01 | ×1 | ×0 | 81 |
| playing, before skipping | 36.20 | 19.59 | 0.52 | 0.75 | ×2 | ×1 | 85 |
| after loop 1 | 37.53 | 20.35 | 1.47 | 0.34 | ×4 | ×3 | 89 |
| after loop 2 | 37.65 | 20.26 | 1.52 | 0.52 | ×4 | ×3 | 89 |
| after the burst | 37.72 | 20.30 | 1.52 | 0.54 | ×4 | ×3 | 89 |
| after window, readers reaped | 38.30 | 20.28 | 1.74 | 0.94 | ×2 | ×1 | 87 |

The footprint windows read 36.2 MiB Anonymous before skipping and 38.3 MiB after. The +2.10 MiB is
0.57 MiB of resizer scratch (below), 0.12 MiB of other live heap, 1.22 MiB of free whole pages and
0.19 MiB of fragments.

- **Reads per song change:** two, started together:
  - the queue window's `get_track_summaries_by_ids`, held 67–221 µs, median 156;
  - the bar's `get_track_links_by_ids`, held 20–151 µs, median 35.

  With no idle reader, both open, the second while the first still holds its connection. The
  first change opens the two readers the chunk counts gain, and they serve all 100 changes, with
  never more than two reads at once.
- **Opening a reader:** 23 opens took 0.45–3.2 ms, median 1.6 ms, p90 2.4 ms. For the 11 opens
  whose first statement could be separated out, the open plus that statement's schema load took a
  median 2.5 ms, p90 3.5 ms, max 5.0 ms.
- **Launch to the first library page:** measured from "Melodia starting" to the end of the
  playlist detail's first tracks-page read, over five launches of the probe build: 47.5, 49.0,
  49.5, 53.6 and 56.5 ms. Each launch made 53 reads and opened 3 or 4 readers.
- **The rule, replayed** over those launches' logged holds: of the 18 opens at boot, 13 started
  while another call held a connection.

  | Grace | Boot opens avoided | Longest added wait |
  |---|---|---|
  | 1 ms | 3 | 1 ms |
  | 2 ms | 5 | 2 ms |
  | 3 ms | 9 | 3 ms |
  | 5 ms | 9 | 5 ms |
  | 10 ms | 13 | 5.4 ms |

  While skipping, any grace of 1 ms or more keeps the second reader closed.
- **The 0.57 MiB run 1 kept** is a live 593,904 B mmapped chunk holding a 512 × 384 RGB image:
  the Synthwave thumbnail (512 × 512) partway through its resize to the 384 px cover tile.
  - It is the vertical pass's intermediate in `fast_image_resize`'s scratch, which
    `image_decode::RESIZER` keeps per thread.
  - It goes once its blocking thread idles out (tokio's 10 s keep-alive), so it appears at no fixed
    point: 66 s after the burst in one run, by the stopped census in a repeat, 2 s after launch in
    a third, and in none of the probe run's last three censuses.
  - A natural song end and its preload kept nothing: live heap went 20.31 → 20.23 MiB from 18 s
    before the end to 80 s into the next song.

### After column

Measured 2026-12-06 under the same conditions with the same scripts:

- **Build:** a release build of `697509f0` with Phase 3's change applied, in a detached worktree at
  `target/song-change/after`.
- **Compared with:** Phase 0's builds of `e76279cd`.
- **Probe:** the probe build carries `target/song-change/lane-probe-after.patch`. It is Phase 0's
  probe rebased onto the new lane, with each call's wait added.

| Census (MiB) | Anonymous | Live | Free whole pages | Fragments | 48,016 B | 87,376 B | fds |
|---|---|---|---|---|---|---|---|
| stopped, 90 s after launch | 34.34 | 17.41 | 0.12 | 0.92 | ×1 | ×0 | 81 |
| playing, before skipping | 36.19 | 18.74 | 0.68 | 0.85 | ×2 | ×1 | 85 |
| after loop 1 | 38.14 | 19.21 | 2.50 | 0.47 | ×3 | ×2 | 87 |
| after loop 2 | 38.28 | 19.14 | 2.56 | 0.61 | ×3 | ×2 | 87 |
| after the burst | 38.28 | 19.17 | 2.55 | 0.59 | ×3 | ×2 | 87 |
| after window, readers reaped | 38.14 | 19.40 | 1.91 | 0.91 | ×2 | ×1 | 86 |

- **Readers while skipping:** one. A reader is one of each chunk and two fds, so the run sits at
  ×3/×2 and 87 fds, against the before column's ×4/×3 and 89. In the probe run, 1 of the 200
  reads from the first press opened a reader, against 2 before.
- **The waits:** in 72 of the 100 changes, the second read found the first one's connection held.
  None of them opened.
  - They waited a median 1.9 ms (max 5.0 ms), though the holder checked its connection in a
    median 0.16 ms after its call.
  - 68 of the 72 are the bar's links read. It runs on the Slint event loop (`track_links.rs:58`),
    so its wake-up waits until the UI thread finishes handling the song change.
  - A read woken after the grace finds the connection back and takes it.
- **Anonymous:** it grew 1.38 MiB over the run, net of the resizer's scratch chunk. Phase 0's two
  runs of `main` grew 1.53 and 1.40, so the change sits inside their spread. The second reader's
  memory is freed but kept either way, until a trim hands it back (Phase 5).
- **Launch to the first library page:** five launches, alternated with five of Phase 0's probe
  build.
  - After: 49.5, 51.4, 53.4, 54.9 and 56.9 ms.
  - Before: 49.2, 50.0, 50.7, 52.2 and 53.1 ms.
  - The means differ by 2.2 ms. The launches' standard deviations are 2.9 ms after and 1.6 ms
    before, and a permutation test gives p = 0.19, so these launches can't resolve the difference.
  - The first-page read itself never waited.
  - Each launch opened 3 readers, against 3 or 4. Two boot reads per launch, the `search_text`
    backfill and `missing_ids`, waited 3.6–4.3 ms and then opened. That is the grace plus tokio's
    millisecond timer.

### Final column

Measured 2026-12-06 under the same conditions with the same scripts, the debug level on for
`heap_trim`. A KWin script handed focus back from every Melodia window in the control launches, so
no keystroke reached one.

- **Build:** a release build of `30d8795d` with Phase 5's change applied, in a detached worktree at
  `target/song-change/idle-trim`.
- **Compared with:** the [Before column](#before-column).
- **After the skip test:** a pause, censused 60 s and 80 s into it (either side of the trim); a
  resume 40 s into a second pause; a stop, censused 80 s later.

| Census (MiB) | Anonymous | Live | Free whole pages | Fragments | 48,016 B | 87,376 B | fds |
|---|---|---|---|---|---|---|---|
| stopped, 90 s after launch | 35.89 | 17.98 | 0.04 | 2.75 | ×1 | ×0 | 81 |
| playing, before skipping | 37.50 | 19.50 | 0.39 | 2.48 | ×2 | ×1 | 85 |
| after loop 1 | 38.40 | 20.14 | 1.11 | 1.97 | ×3 | ×2 | 87 |
| after loop 2 | 38.35 | 20.02 | 0.97 | 2.15 | ×3 | ×2 | 87 |
| after the burst | 38.43 | 20.06 | 1.04 | 2.12 | ×3 | ×2 | 87 |
| after window, readers reaped | 39.02 | 20.30 | 1.13 | 2.43 | ×2 | ×1 | 86 |
| paused 60 s | 39.02 | 19.96 | 1.26 | 2.64 | ×1 | ×0 | 82 |
| paused 80 s | 37.70 | 19.92 | 0.00 | 2.69 | ×1 | ×0 | 82 |
| stopped 80 s | 36.82 | 18.94 | 0.06 | 2.74 | ×1 | ×0 | 81 |

- **The trim** logged 76.0 s after the pause and 76.0 s after the stop. The resumed second pause
  logged none by 90 s after it.
- **What it handed back:** between the censuses 60 s and 80 s into the pause, free whole pages
  went 1.26 → 0.00 MiB and Anonymous 39.02 → 37.70. Live heap moved 0.04 MiB.
- **Where memory ends:** 80 s into the pause, Anonymous is 37.70 MiB against 37.50 before
  skipping. The resizer's scratch chunk is live at the pause and wasn't before skipping, so net of
  it the run ends 0.37 MiB below where it began. The before column ended its run at 38.30, still
  holding its 1.74 MiB of free whole pages.
- **The fragments** sat at 1.97–2.75 MiB from this launch's first census, against about 1 MiB in
  Phases 0 and 3. The step is in the main `[heap]`, 14.1 MiB against 10.9–11.1, with other
  anonymous memory at 10.4 against 12.0–12.1: where the boot's allocations landed, not the trim,
  which can't fire before a pause.
  - Control: six launches alternating Phase 3's after build and this one, censused stopped 90 s
    after launch with nothing played.
  - Phase 3's build: 34.2, 34.4 and 35.8 MiB Anonymous; fragments 0.80, 0.85 and 2.00.
  - This build: 34.0, 34.1 and 34.8; fragments 0.58, 0.48 and 1.26.

### What the 2026-12-05 notes got right and wrong

| Claim | Verdict |
|---|---|
| Four extra connections, +1.85 MiB live, closed 60 s after the last use | Right: band of 4, `IDLE_TIMEOUT` 1 min (`lane.rs:24`), lookaside `1200,40` (`sqlite3.c:24346`), page-cache initial 20 pages (`:15941`), 87,360 B consistent with 20 x (4,096 + overhead) |
| The four reads include Now Playing's chips | Wrong for the measured runs: gated on artwork rendering. The fourth is the bar's links |
| Running them one after another, or batching, keeps one reader | No place to do it: four independent subscribers in two crates (Decision 1) |
| Discord already collapses bursts the same way | Partly: its throttle sends the first change at once (`discord_presence.rs:65`) and merges only what follows within 4 s |
| Radio can take the same gate | No position ticks reach `LiveDetector`, and it reads no row |
| Trim only if freed-but-kept memory still grows after step 2 | Can't fire: bounded by construction. The trim is done regardless (Decision 3) |
| The trim waits `IDLE_CONNECTIONS_CLOSED_WITHIN` + 15 s, as startup's second does | Right; it counts from the pause |
| A launch restores without playing | Right: status `stopped`, no now-playing sent at launch |
| The driver workaround needs a new `unsafe` site in melodia-platform | Wrong: `prepare_process` already sets `PIPEWIRE_ALSA` (`main.rs:168`) |
| melodia-store can't call the trim | Right: it depends on core, artwork and audio only |
| The gapless preload added 0.57 MiB that stayed | Wrong: the preload stages 1.5 s before the end (`PRELOAD_LEAD_MS`) and kept nothing; the step is the resizer's scratch ([Before column](#before-column)) |
| Melodia already trims in many places | Right: views' leaves, dialogs, Now Playing's cache, the loudness pass, scan reconcile |

## Risks

- A read colliding with a slow one waits up to `CHECK_IN_GRACE` before getting its own
  connection, and the boot's burst serialises its fast reads. Measured, two boot reads per launch
  wait 3.6–4.3 ms and then open. The first page lands at 49.5–56.9 ms against 49.2–53.1, which
  five launches can't resolve ([After column](#after-column)).
- Now-playing reaches the providers five seconds later on every song.
- An idle trim walks the arenas under their locks; nothing is playing when it runs.
- A lyrics lookup aborted mid-request stores nothing, so that song asks lrclib again on its next
  play.

## Follow-ups (not in this plan)

- The driver workaround, if egl-wayland2 1.0.3 isn't packaged when this lands.
- Fetching the next queued song's lyrics a while into the current one, while the panel shows, so
  a natural change reads them from the store with no request.
