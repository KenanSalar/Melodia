# Gapless continuity through the effects, a live device row, and a re-registered device keeping its settings (#220)

**Status:** Phases 1 to 4 done. Phases 1 and 2 hand-checked on Linux and Windows, Phases 3 and 4
on Windows, all but the twin check, which waits for a second UMC22. Phase 4's Linux checks next,
then Phase 5.

## What you hear and see today, and after

**Today.**

- A gapless track change through a headphone correction or a boosted equalizer thumps at the seam,
  loudest with a low boost. With both off, or with a flat curve, the seam is clean.
- Settings ▸ Effects names the device each card's settings are kept for: the Headphones card's
  first row, the Equalizer card's and the equalizer dialog's.
  - Unplug that device with one of them on screen, and it still reads as connected after playback
    has moved to another output.
  - Plug it back, and it still reads "(not connected)" after playback is back on it.
  - Opening the page again puts it right.
- On Windows, a USB device with no serial number plugged into another port comes back under a new
  id. Melodia stays on the stand-in and lists the device a second time. Picked there, it has no
  correction, no crossfeed and a copied curve. Its own stay in `eq.json` and `settings.json` under
  the old id.

**After Phase 1.** A gapless seam sounds as continuous through the correction, the equalizer and
the crossfeed as it does with all three off. A cut, a seek and a crossfade start from rest, as now.

**After Phase 2.** The three device rows follow the device leaving and coming back while they are
on screen.

**After Phase 4.** On Windows, the chosen device moved to another port plays again as soon as it is
listed, with its correction, crossfeed and curves. A device picked under a new id takes the
settings it had under the old one, and moved back, it takes them back. One moved while Melodia was
closed is taken back at the next launch.

**What keeps working:**

- Every effect fingerprint, and a crossfade between tracks.
- Bit-perfect output with every effect off.
- Per-device settings for devices that keep their id, and System default's.
- Two identical devices plugged in at once, each keeping its own settings.
- The Output card's picks, Make Bit-Perfect, and the reclaim of a device that returns under its
  own id.

## Is the issue right?

Its three causes hold. The second and third reach further than it says.

1. **The thump: correct, and wider.**
   - A gapless successor is a new `EqSource` (`backend/mod.rs:640`, built at `:431`). Its correction
     and equalizer stages start at rest (`dsp_chain.rs:57-58`, `filters/stage.rs:67-80`).
   - The crossfeed's one-pole state and the limiter's gain restart too (`dsp_chain.rs:60`, `:64`;
     `crossfeed.rs:73-82`, `limiter.rs:13-16`). The issue measured with crossfeed off.
   - **The seam to fix it at already exists.** The voice hands a same-shape successor the outgoing
     converter, so the seam converts as one stream (`voice.rs:499-516`). Every source end passes
     through it, since a converter starves before it can be done (`convert.rs:299-304`). A cut, a
     seek and a crossfade never reach it, so they keep starting from rest with nothing added.
   - **"Where both play the same curve" holds by construction.** Both sources poll the same shared
     sets (`backend/mod.rs:431`). A set published while the successor waits reaches the carried
     stage through its sequence count, as it would reach one source.
   - **A ReplayGain change between tracks takes the step a change within one does.** `rebuild`
     carries a gain step ahead of the filters into their state (`dsp_chain.rs:107-114`), so carried
     state takes the new track's gain as a clean step. The crossfeed's state joined in Phase 1.
2. **The device row: correct about the cause, too narrow about where.**
   - The row is named on mount (`heard-device-row.slint:26`, `equalizer-body.slint:21`) and on
     `output_changed` (`device_settings.rs:40-46`), which only the choice bumps
     (`playback.rs:568-571`).
   - **A stand-in starts and ends in more places than `recover` and `reclaim_if_returned`.** Any open
     of a named device that isn't connected stands in (`output/mod.rs:331-336`), a track start's
     reopen included. Every one writes `OutputStatus::awaiting_device`, which the engine reads
     lock-free (`backend/output.rs:213-215`). Watching that flag covers them all.
   - **Not reachable from the engine:** giving an exclusive claim back on stop parks the output and
     clears the flag (`backend/output.rs:474-480`, `output/mod.rs:444-447`). An unplug then reaches
     nothing until the next open. A mount still names it right, because naming lists the devices
     (`heard_device.rs:32-36`).
   - **An unplugged device is named by its correction's stored name** (`heard_device.rs:37-40`). So
     one with only a curve or a crossfeed reads "Not connected" with no name, as #190 decided.
     Phase 2 makes that show live, and this plan leaves it.
3. **The lost settings: correct, and the output choice is lost with them.**
   - Every per-device map is keyed by `OutputDevice::id` (`device_map.rs:13`), whose doc called it
     "Stable across reboots and replugs" (`request.rs:114`). On Windows that fails for a USB device
     with no serial number.
   - **The output choice is keyed by the same id.** The reclaim looks for the old one
     (`backend/output.rs:237-241`) and never finds it, so Melodia stays on the stand-in until the
     device is picked again. Recognizing the device has to re-point the choice too, or its settings
     would follow a device nobody picked.
   - **`wasapi` 0.25 can't read the hardware.** It lists active endpoints only. It exposes an
     endpoint's name, its interface name (`PKEY_DeviceInterface_FriendlyName`) and its description
     (`PKEY_Device_DeviceDesc`), but has no property getter and keeps its `IMMDevice` private. The
     USB hardware behind an endpoint needs a COM read of our own, which `endpoint_com.rs` holds
     beside the volume control's activation.
   - **Linux and macOS are unaffected.** On Linux the id is the card's name (`alsa.rs:107`), the same
     on any port, and macOS lists no devices. Recognition matters on Windows only and does nothing
     elsewhere.
4. **The issue's paths check out on this branch**, and 0.25.0 builds the per-track source at
   `backend/mod.rs:429`.

## Prior art

None of the sibling checkouts recognizes a device under a new id.

- sonora keys an output by its WASAPI endpoint id (`sound/src/output/mod.rs:231`) and calls the id
  stable (`:399`).
- fooyin matches a profile by its output and device strings
  (`src/gui/output/outputprofilemanager.cpp:121`).
- The model for Phase 1 is Melodia's own converter swap at the seam (`voice.rs:507`).

## Decisions

### The gapless seam

- **The filter chain moves whole.** `EqSource`'s per-sample state becomes one non-generic
  `DspChain`:
  - the two filter stages, and the equalizer switch as last read
  - the crossfeed stage and the limiter
  - the gains applied ahead of the filters, and the silence counter
  - the f64 frame the stages run on, and the `DspControls` the state follows

  At the seam the successor swaps its chain, still at rest, for the outgoing source's, as the
  converter swap does. The outgoing source leaves with the rested chain and is retired off the
  callback, as now, so the seam allocates and frees nothing.
- **The successor still rebuilds on its first read.** Its own ReplayGain lands as a step carried
  into the state. Its fade and its generation polls stay its own, and its bypass reads the chain's
  passthrough, which the rebuild sets.
- **The voice reaches the chain through `AudioSource`.**
  - Two defaulted methods: one hands out a source's carried state as `&mut dyn Any`, and one takes
    over from a predecessor.
  - `VisualizerTap` forwards both, and `EqSource` downcasts to `DspChain`.
  - This is how `release_claims` already works (`audio.rs:145-149`).
- **Not a per-deck cell beside `fade`** (`decks.rs:25`). Every end path would have to publish to it,
  and a cut would have to clear what a source left behind. The seam already knows which source
  follows which.

### The device row

- **A signal of its own, `stand_in_changed`.**
  - `tasks::audio_health` bumps it when its device tick (`audio_health.rs:120-138`) sees
    `awaiting_disconnected_device` flip.
  - It skips a tick while a reopen runs, since a reopen clears the flag at its start
    (`output/mod.rs:298`).
- **`output_changed` keeps meaning a new choice.** `equalizer_follow` reads it that way, and its
  doc names the one function that bumps it (`contexts.rs:30-31`).
- **`device_settings::install` follows both signals into the same refresh.** The naming lists the
  devices as now, so the flag only says when to look.

### Recognizing a re-registered device

- **The hardware key is read on Windows for a USB device, and is `None` everywhere else.**
  - **The key, fixed by Phase 3's evidence:** the id of the connector the endpoint's topology meets
    on the adapter (`GetConnectorIdConnectedTo`), which is the adapter's device interface path and
    the pin. The path's `{2}.\\?\` prefix and its instance segment are dropped, and it is
    lowercased. The UMC22 reads `usb#vid_08bb&pid_2902&mi_00#{6994ad04-…}\global/00010002` on both
    ports.
  - **One USB adapter's endpoints differ by pin**, on its one `\global` filter, and the key keeps the
    pin. The ALC897's differ by filter (`singlelineouttopo`, `secondarylineouttopo`, …), on the same
    pin `00010001`, and read `None`, being HD Audio. The form factor adds nothing.
  - **Names are no key.** On one port the UMC22's interface name carries Windows' "2- " numbering,
    and on the other it doesn't. The description is the user's to rename: one of its endpoints
    reads "Beyerdynamic DT 990 PRO".
  - **One rule fixes the key:** equal across ports for one endpoint, and distinct between endpoints.
    It held across all 34 render endpoints on the test machine: the one key two of them share is the
    UMC22's, on two ports. Six endpoints whose driver is gone answer "Element not found" and read
    `None`.
  - **Only USB keeps a key**, since off USB the instance segment can be all that tells two devices
    apart. The test machine's three Bluetooth hands-free devices
    all register `BTHHFENUM#BthHFPAudio#<instance>` under the one reference string `Wave`, and the
    soundcore's A2DP path names only its chip vendor (`_LOCALMFG&005d`). With the segment dropped,
    one headset's settings could pair onto another. A device on any other bus keeps today's
    behaviour.
- **A record per device in `eq.json`:**
  `"devices": { "<OutputDevice id>": { "hardware": "…" } }`. It is a struct, so a later field comes
  in under `#[serde(default)]`.
  - **Who is recorded:** a listed device with a key that is the chosen one, keeps an entry in any
    per-device map, or is listed beside another device with its key. Recorded beside its twin, a
    device can't later be taken for the twin moved. Any other device stays unrecorded, so an
    identical one moving can still pair. A device whose hardware reads `None` gets none, since
    nothing could pair with it.
  - **When:** at launch, on an aim at a device with no record, and on each reclaim poll while
    standing in. An aim at a recorded device skips the listing, and off Windows
    (`DEVICE_HARDWARE_SUPPORTED`) nothing lists for it.
  - **The limits:**
    - A device unplugged since before the update has no record, and isn't recognized until it is
      listed once.
    - A device that kept settings under both ports' ids before the update keeps both: neither
      moves, and each port plays its own, as before. Its next move to a third port carries the
      settings of the port it was last listed on.
    - A twin plugged in mid-session, never listed beside the other by a recognition, is taken for
      it when the other is pulled while playing.
    - Two identical devices once listed together stay recorded for good. While either is away, the
      other moved to another port finds two absent and takes nothing along.
  - **Windows isn't asked about an absent endpoint.** Phase 3 found it answers one's key too, for as
    long as it keeps the endpoint (NOTPRESENT) and the adapter's driver is installed. But it no
    longer lists the id the dev `eq.json` keys its correction under (`{c6b12172-…}`), so the record
    is needed anyway, and asking Windows would only add the pre-update devices it kept.
- **The pairing rule.** Within one hardware key, an absent device with a record pairs with a listed
  device without one only when each is the only one of its kind.
  - Two identical devices plugged in together are both listed, so neither is absent and nothing
    pairs.
  - With two absent and one back, the match is ambiguous and nothing moves.
  - A pair where both ids keep an entry in one map moves nothing, so a move never overwrites. The
    old id's record goes all the same, so the key names one device again and the next move pairs.
    A half-finished move still completes, its new id holding only what has moved already.
- **Adopting moves the settings, never copies them.**
  - Every entry under the old id moves to the new one: the equalizer curves, the correction and the
    crossfeed, through `DeviceMap::rekey`. The old record goes, and the recording that follows
    names the new id.
  - Moved back to its first port, the device pairs the other way.
- **One recognition, three callers.** It pairs first, then records, so a device about to take an
  old id's settings is never recorded ahead of the pair, which would block it for good.
  - **An aim at an unrecorded device** recognizes inside the choice's apply, before the engine is
    aimed. The engine and every card see the moved settings from their first paint, with no race
    against `output_changed`'s subscribers.
  - **The reclaim poll** recognizes while standing in. Where the chosen id moved, the choice is
    re-pointed through the same apply, which reopens.
  - **Launch** recognizes once, since an exclusive choice stays parked until the first play and no
    stand-in starts the poll.
- **A record is written only beside the maps it keys:** the crossfeed into `settings.json` first,
  then one `eq.json` write of the curves, the corrections and the records, skipped if the first
  failed. So a failed write leaves the old record on disk, and the next launch pairs again and
  finishes the move. Moving a map again changes nothing.
- **Make Bit-Perfect switches the crossfeed off after the adoption**, inside its task, since the
  adoption can bring one along.
- **The output choice gets a second writer, so it gets one shadow.**
  - The choice leaves the Output card's `Picked` for `AppState::output_choice`, which `Picked`
    holds a handle to, and its apply and Make Bit-Perfect's move into `library::output_choice`.
  - The card, Make Bit-Perfect and the reclaim all apply through it. The card keeps its listing.
- **Out, as the issue says:** System default following Windows' default device, and which device's
  settings play under a stand-in.

## Structure

### Duplication collapsed first, in the phase that brings the second user

1. **Phase 1: the chain leaves `EqSource`** before anything carries it. Nothing changes in sound:
   every fingerprint and `playback/tests/equalizer_tests.rs` hold unedited.
2. **Phase 3: the endpoint's COM activation leaves `endpoint_volume.rs`** (`activate`),
   made generic over the interface. The hardware read and the volume control then share one
   `CoCreateInstance`, `GetDevice` and `Activate`.
3. **Phase 4: the output choice's shadow and apply leave the Output card**, since the reclaim
   becomes their second writer.
4. **Phase 4: `DeviceMap::rekey`** in `melodia-core`, the one move every map takes.

### Which file owns what

| Where | Owns |
|---|---|
| `melodia-audio/src/player/source/audio.rs` | `AudioSource`'s two defaulted methods for carried state (P1) |
| `melodia-playback/.../dsp_chain.rs` (new, P1) | `DspChain`: the stages, crossfeed, limiter, gains ahead, silence settle and controls; the rebuild and the passthrough it sets, a frame's run, a seek's reset, the takeover |
| `melodia-playback/.../equalizer.rs` | `EqShared`, `DspControls`, and `EqSource` over the chain: input, track gain, generation polls, fade, framing, the bypass paths |
| `melodia-playback/.../visualizer.rs` | `VisualizerTap` forwarding both methods (P1) |
| `melodia-playback/.../output/voice.rs` | The seam handing the chain over beside the converter (P1) |
| `melodia-app/src/tasks/audio_health.rs` | The flag watch and its bump (P2); the launch recognition, and the reclaim listing once and recognizing a new id (P4) |
| `melodia-app/src/state/mod.rs` | `stand_in_changed` (P2); the `output_choice` and `device_records` shadows (P4) |
| `melodia-engine/.../backend/output.rs` | `disconnected_device_returned` taking the caller's listing (P4) |
| `melodia-views/src/ui/device_settings.rs` | Following both signals (P2) |
| `melodia-playback/.../output/request.rs` | `OutputDevice::hardware` (P3) |
| `melodia-playback/.../output/endpoint_com.rs` (new, P3) | Reaching an endpoint's COM interfaces by id, and reading its hardware key |
| `melodia-playback/.../output/wasapi.rs` | Filling the key in `endpoints` and `resolve` (P3) |
| `melodia-playback/.../output/mod.rs` and each backend | `DEVICE_HARDWARE_SUPPORTED`, which the recognition's listings skip on (P4) |
| `melodia-core/src/entities/device_map.rs` | `DeviceMap::rekey` (P4) |
| `melodia-app/src/services/settings/eq.rs` | `DeviceRecord`, and `EqData::devices`, the records (P4) |
| `melodia-app/src/library/settings/equalizer.rs` | The one `eq.json` write of the curves, the corrections and the records (P4) |
| `melodia-app/src/library/device_identity.rs` (new, P4) | Recording the hardware and twins listed together, the pairing and the pairs it drops, the move across every map, and its write |
| `melodia-app/src/library/output_choice.rs` (new, P4) | The choice's apply for the card and the reclaim, and Make Bit-Perfect's, adopting before each aims; the recognition that re-points the choice |
| `melodia-views/src/ui/settings/output_settings.rs` | The listing and the pickers, editing `AppState::output_choice` and applying through `library::output_choice` (P4) |

`equalizer.rs` (566 lines) shrinks, and every touched file stays well under 800.

## Phases

Each phase ticks itself done in its own change and updates the docs it makes wrong in that same
phase. The gates follow the files edited:

- `cargo fmt --all` and `cargo clippy --all-targets --locked --workspace -- -D warnings`
- `cargo test --locked --workspace`, fixing any test the phase broke
- the comment audit in `code-style.md`

No phase adds, changes or removes a `@tr` string.

Hand checks are listed per phase, and go through MCP where its tools are loaded and `cargo mcp`
runs. Phases 3 and 4 are built on Windows, the only platform where a device changes id between
ports. The others are built on Linux. Each is hand-checked wherever its list says.

### Phase 1: the filter chain carried across a gapless seam

- **Deduplication first:** item 1. Every fingerprint (`melodia/tests/effect_fingerprints.rs`) and
  `playback/tests/equalizer_tests.rs` hold unedited; a moved one means the sound changed.
- **The seam:**
  - the two `AudioSource` methods, with `VisualizerTap` forwarding them
  - `EqSource` taking over a predecessor's chain
  - `hand_over_or_drain` (`voice.rs:501-516`) calling it in its same-shape branch
- `audio_thread_allocations.rs` passes: the swap moves the chain, and the rested chain is retired
  with its source.
- **Found by the hand checks:** a gain step ahead of the filters is carried into the crossfeed's
  state too, as into the correction's and the bands'. Without it, a ReplayGain step under the
  crossfeed left a few milliseconds' blip, at a seam and within a track alike.
- **Docs:**
  - `.claude/rules/unsafe-rust.md:155` and `:164` name `EqSource::settle_on_silence` and
    `EqSource::next_active`, which move with the chain.
  - README.md:138 says the conversion carries across a gapless change. The effects now do too, and
    README.md:126 or :138 says so.
  - Re-read `CrossfeedStage::new`'s doc (`crossfeed.rs:85`) on a gapless successor: one of the same
    shape now takes the carried stage instead.

Hand checks, on Linux and on Windows, each against a `main` build. Both passed. On Windows the
loopback readings were taken on the ALC897, shared, and the live album was heard clean by ear:

- **The seams.** `main` bursts at every seam: −16.4 dB under the correction, −24.2 dB under Bass
  Boost, −14.5 dB under both, −44 to −46 dB under crossfeed alone. The branch reads the floor at every
  point of the loop, the seam included, in all four.
- **The ReplayGain step.** `main` rings 10–200 ms after each step, at −21 to −27 dB. The branch reads
  −61 dB there, against −65 dB before the step, as a step with every effect off does.
- **Crossfade, cut and seek.** Each matches `main`: the same peak to 0.1 dB, and lengths within a
  few blocks.
- **A preset picked near a seam** shows once, when it lands. The level holds across the seams that
  follow.

The checks:

- Loop a seamless 100 Hz + 1 kHz file gaplessly under a bass-heavy correction, then Bass Boost,
  then both, then with crossfeed: no burst at the seam. On Windows, repeat the issue's loopback
  reading: the seam's residual should match the blocks between seams.
- Play a gapless live album through the same settings.
- Cross a seam between two tracks with different gains, ReplayGain in track mode: a clean step.
- Crossfade, cut and seek: each starts as on `main`.
- Pick a preset just before a seam.

### Phase 2: the device row following its device

- `stand_in_changed`, its watch in `audio_health.rs` beside `StallWatch` (`:70-86`), and
  `device_settings::install` following it.
- **Docs:**
  - `heard-device-row.slint:20` and `globals/audio.slint:79`, `:87`, `:95-96`, which said an
    output change names the device. What names it is `device_settings.rs`'s alone.
  - `device_settings.rs:4-6`, which says the naming follows output changes.
  - The new signal's doc in `state/mod.rs`, beside `output_changed`'s (`:85-87`).

Hand checks. Both passed through MCP: on Linux with an exclusive claim on the PCM2902, on Windows
with a shared pick of the UMC22 and the give-back case exclusive:

- **Windows:** pick a USB headset in Settings ▸ Output, then unplug it with the Headphones card on
  screen, then the Equalizer card, then the equalizer dialog. Each row turns "(not connected)" once
  playback has moved. Plug it back in: each row turns connected once playback is back on it.
- **Linux:** the same with an exclusive claim on a USB DAC.
- Stop with an exclusive claim set to be given back, then unplug: the row stays as it was until the
  next play or the next mount, as decided. On both, the next play's reopen turned it.

### Phase 3: the hardware key (Windows)

The key and the evidence that fixed it are in Decisions ▸ Recognizing a re-registered device.

- **The evidence first.**
  - Print every candidate for the UMC22 on two ports and for every endpoint of the ALC897: the
    topology path, the connector, the interface name, the description and the form factor.
  - Fix the key by the rule in Decisions. A key that fails it sends this plan back before any of
    the code below.
- **Deduplication:** item 2.
- **`OutputDevice::hardware`**, filled in `endpoints` and `resolve` and `None` from ALSA and in the
  Output card's test helper (`output_settings_tests.rs:26-27`). Nothing reads it until Phase 4.
- **Docs:**
  - `request.rs:114`: the id holds across replugs on one port, and on Windows a USB device with no
    serial number gets a new one on another port.
  - `.claude/rules/unsafe-rust.md`'s table and its four counts.
  - `endpoint_volume.rs`'s `//!`: "every call is made on `wasapi-out`" no longer covers the shared
    activation, which the listing also calls inside its own COM apartment (`wasapi.rs:116`).

Hand check, passed: both ports and the ALC897 log the keys the evidence step predicted. The UMC22
claims on its second port under a new id with the key it had on the first.

Re-check of the USB-only key, passed with Phase 4's: the UMC22 claims under the same `usb#…` key
from every port, and the ALC897 logs `hardware unknown`. No Bluetooth headset was connected, so
its `hardware unknown` is still to see.

### Phase 4: a re-registered device keeping its settings

- **Deduplication first:** items 3 and 4.
- **Data:** the records in `eq.json`, written beside the maps they key.
- **Recognition:**
  - the pairing and the move, in `library::device_identity`
  - adoption inside the choice's apply
  - the reclaim and the launch re-pointing the choice
- **Tests this phase broke and fixed:** `output_settings_tests.rs`, for the `Picked` shape and the
  walk's floor, now the two applies the card keeps. `eq_tests.rs` and `audio_health_tests.rs` held
  unedited.
- **Docs:**
  - README.md:469, the `eq.json` row: the hardware each output device was seen as.
  - `output_settings.rs`'s `//!` (`:8-12`) on the shadow, which moves to `AppState`.
  - `audio_health.rs`'s `//!` (`:7-11`) and `RECLAIM_POLL`'s doc (`:35-38`): the reclaim also takes
    a device back under a new id.

Hand checks, on Windows, with the UMC22 carrying a correction, a crossfeed and a parametric curve.
All passed through MCP, shared, the endpoint meters showing where the tone played, the collision
check after the review's fixes, from a seeded pre-update `eq.json`. The second identical device
wasn't to hand. Make Bit-Perfect passed on Windows too: the crossfeed it moved onto the UMC22 went
off, and the claim read bit-perfect.

- Move it to another port while it is chosen and playing. Melodia plays through it again within
  the reclaim's poll, and all three cards show its settings.
- Move it back to the first port: the same, with the settings following.
- Unplug it, pick System default, plug it into a third port, then pick it: the settings follow.
- Close Melodia, move it, then launch: it plays under its new id with its settings.
- If a second identical device is to hand, never picked, launch with both plugged in, then unplug
  the used one while it plays. It stays on the stand-in, the other takes none of its settings, and
  plugged back it plays with them.
- With `eq.json` and `settings.json` keeping settings under both of the UMC22's port ids, launch on
  one port, then move it to the other. Melodia stays on the stand-in, and picked, that port plays
  its own settings. `eq.json` keeps both entries and records only the second port. Moved on to a
  third port, it takes the second port's settings along.
- Restart after each: everything stays where it landed.

Hand checks on Linux, for what the moved output choice must keep doing on every platform:

- Pick a device in the Output card, then System default: each plays through the pick, and the cards
  show its settings.
- Make Bit-Perfect: it plays bit-perfect, as on `main`.
- Unplug a chosen USB DAC carrying settings, then plug it back: the reclaim takes it back under its
  own id, with its settings.
- `eq.json` gains no record for a device whose hardware reads `None`. Restart: every setting stays
  where it was.

### Phase 5: Tests

Waits for the hand checks above and a go that names the tests.
