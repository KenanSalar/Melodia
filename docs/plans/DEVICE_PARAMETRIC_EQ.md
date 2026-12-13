# Equalizer per device, with a parametric mode (#190)

**Status:** Phases 1, 2 and 3 done and hand-checked on Linux and Windows; Phase 4 not started.

## What you see today, and after

**Today.** Settings ▸ Effects has three cards: Headphones, then Equalizer, then ReplayGain.

- The Equalizer card has a switch, a preset dropdown with Reset, a preamp slider and ten band
  sliders. The player bar's overflow menu opens the same controls in a dialog.
- There is one curve. Picking another device in Settings ▸ Output leaves it as it is.
- Headphone correction and crossfeed change with the device. The Headphones card's first row names
  that device.

**After Phase 1.** Each device picked in the Output card keeps its own curve.

- The Equalizer card and the dialog name the device the curve belongs to, the same way the
  Headphones card's first row does.
- The first time a device is picked, it starts from the curve that was playing.
- After the update, the curve you have now is where every device starts.
- The switch stays one switch for every device.

**After Phase 3.** A chip pair, **Ten bands** / **Parametric**, sits above the controls. Parametric
replaces the preset row and the sliders with a list of bands:

- Each band row has a type (peak, low shelf, high shelf), a frequency, a gain, a Q and a remove
  button.
- Below the list are **Add band**, **Import** and **Reset**. Import takes the same file or paste
  the headphone correction takes.
- Switching modes keeps both curves.
- A parametric curve turns the level down by its loudest boost, so a boost can't clip.

**What keeps working:**

- The ten bands, presets, Reset and its Undo, and the preamp.
- The overflow menu's On/Off, and the signal path listing "Equalizer".
- Make Bit-Perfect, headphone correction and crossfeed.
- Bit-perfect output with every effect off.
- Every fingerprint #185 pinned. Nothing in Phases 1 and 2 changes a sample, except a correction
  filter within 0.05 dB of flat, which now sits out.

## Is the issue right?

Mostly. Its claims hold, but the device limit is wider than it says, and it leaves some gaps.

1. **"Ten bands at fixed frequencies and one fixed width": correct.** `BAND_FREQS` and `BAND_Q`
   are constants (`melodia-core/src/entities/equalizer.rs:14-18`).
2. **"Headphone correction already plays exactly these filters from a file": correct, for the
   files it reads.**
   - The correction runs the RBJ peak, low shelf and high shelf
     (`entities/parametric.rs:24-28`, `filters/stage.rs:285-295`).
   - The parser takes `PK`/`PEQ`/`Modal`, `LSC` and `HSC` (`library/parametric.rs:22,170-178`).
   - Equalizer APO's corner-frequency `LS`/`HS` are skipped as unsupported. So "imports straight
     in" means the files the correction already takes, and the equalizer reads with the same parser.
3. **"Remembered per device as correction and crossfeed are, the equalizer isn't": correct.**
   - The per-device settings sit in `HeadphoneControls` (`backend/headphones.rs:16-22`).
   - The equalizer is the one `EqShared` cell `DspControls::default` builds (`equalizer.rs:200-208`).
4. **"The level comes down by the curve's loudest boost, as it already does while a headphone
   correction plays": correct, and narrower than the README implies.**
   - The headroom is computed over the correction and the bands together, but only while a
     correction runs. A correction bank with no filters keeps 1.0 (`filters/stage.rs:249-253`).
   - So today a ten-band boost with no correction gets only the preamp and the limiter, which
     README.md:129 doesn't say.
   - The issue keeps the ten bands as they are. So the parametric curve levels itself, and the ten
     bands level only beside a correction.
5. **"The signal path lists it among the effects, as it does the ten bands": already true.**
   - `eq_on` is the equalizer's switch (`backend/output.rs:258`), and both modes sit behind it.
   - Nothing to build.
6. **"On Linux under System default the equalizer stays one curve": the limit is wider.**
   - **What picks the curve.** The device whose settings play is the one picked in the Output card,
     not where the OS routes the sound (`OutputChoice::heard_device`, `backend/output.rs:54-61`).
   - **Which outputs can name a device.** Shared output names one only on Windows
     (`output/wasapi.rs:63`). Linux shared output (`output/alsa.rs:49`) and every output on macOS
     (`output/unsupported.rs:16`) are always System default.
   - **What nothing does.** Nothing listens for the OS default device changing. No
     `OnDefaultDeviceChanged` appears in the tree, while the Windows audio code that would host it
     (`IMMDeviceEnumerator`, `output/endpoint_volume.rs:21`) is there.
   - **What that means.** Under System default, plugging headphones in keeps System default's
     curve, on every OS. A per-device curve reaches:
     - any device picked on Windows
     - an exclusive claim on Linux
     - nothing on macOS

     Correction and crossfeed have the same limit. The issue's hand test "moving from speakers to
     headphones" means picking the device in the Output card.
7. **"This waits for #185": done.** #185 closed on 2026-11-29.
   - Its fingerprints hash every output sample with blake3 (`melodia/tests/effect_fingerprints.rs:113-123`).
   - That makes Phase 2 provable: every existing pin must hold, bit for bit.
8. **"Settle `eq.json`'s shape once, before Phase 1": agreed.** The shape is settled below. Each
   device keeps a struct from Phase 1 on, so Phase 3's fields arrive under `#[serde(default)]` with
   no second migration.
9. **"A device seen for the first time starts from the curve in use": nothing does this today.**
   - An unknown device plays no correction and no crossfeed.
   - This is new mechanism, decided below.
10. **Gaps the issue leaves, each decided below:**
    - whether the on/off switch is per device
    - whether the preamp is per mode
    - what Reset does in parametric mode
    - Reset's Undo across devices: `absorb` merges any two equalizer holds
      (`ui/undo/removal.rs:58-59`)
    - which device a write lands on: nothing names one until the Headphones card mounts
      (`ui/headphones.rs:23-42`), and the overflow dialog can open first
    - the dialog's height: the equalizer isn't among the kinds whose body scrolls
      (`components/dialog/dialog.slint:83-92`)
    - band order
    - typed numbers in every locale (`smart-playlist-editor-body.slint:76-77`)
11. **GraphicEQ: left out.**
    - A `GraphicEQ:` line is a dense curve, so it would need a fitting step to become twenty
      filters or fewer.
    - nori does it with a least-squares fit (`nori/crates/player/src/eqfit.rs:1-7`). That is an
      optimizer in the tree for a format nobody has asked for.
    - The import's review already lists the line as unreadable, so the user sees why.

## Prior art

Read in the sibling checkouts. Strawberry, fooyin and termusic have no parametric EQ. Of the
players, only sonora's EQ is close to this design.

**sonora**

- Copy:
  - **Twenty filters at most, in fixed atomic slots behind a sequence count** (`sound/src/equalizer/mod.rs:20`,
    `shared.rs:1-3,171-210`). This is `FilterSetShared` already.
  - **An unchanged filter keeps its slot**, so it keeps its state (`shared.rs:150-169`).
  - **An automatic preamp from the curve's true peak** (`mod.rs:333-340`). This is
    `ResponseGrid::headroom` already.
  - **An unknown device leaves what plays alone** (`state/src/equalizer.rs:541-549`).
- Don't copy:
  - Its glide redesigns coefficients every frame (`stage.rs:317-335`).
  - After a skipped `Channel: L` line, the next block still lands on both ears (`apo.rs:114-116`).
    Melodia refuses a one-ear file whole.
  - It has no limiter.

**nori**

- Copy: an edit crossfades from the old chain to the new (`crates/player/src/dsp.rs:938-954`).
- Don't copy:
  - The band list has no bound (`crates/settings/src/settings.rs:2147-2157`).
  - The auto preamp is minus the largest gain, which misses overlapping boosts
    (`player/src/dsp.rs:1261-1263`).
  - Its import drops lines silently, and the last `Preamp` wins (`settings.rs:2970-3008`).

**rox**

- Ten bands whose frequency and Q move, retuned in place with no ramp
  (`crates/rox-playback/src/eq.rs:229-245`).
- Don't copy:
  - Each field is its own atomic, so a band can be read half written.
  - Its AutoEq import folds every filter onto the nearest octave band
    (`crates/rox-net/src/sources/autoeq.rs:220-294`).

**fooyin**

- Keeps a DSP preset per output profile, and an unknown device falls back to the global chain
  (`src/gui/output/outputprofilemanager.cpp:186-190`).
- Don't copy: it rebuilds and allocates on the audio thread (`supereq/supereq.h:236-295`).

## Decisions

### Data

- **The switch stays global.** The issue says "its mode and its curve", so that is what each device
  keeps.
  - A device that wants no EQ keeps a flat curve, which is bit-identical.
  - Make Bit-Perfect, the overflow row and the signal path keep reading one switch.
- **`eq.json`'s settled shape.** Phase 1 lands `ten_band`; Phase 3 adds `mode` and `parametric`.

  ```json
  {
    "curves": {
      "system_default": {
        "mode": "ten_band",
        "ten_band": { "gains": [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], "preset": "Flat", "preamp": 0.0 },
        "parametric": { "filters": [{ "kind": "low_shelf", "freq_hz": 105.0, "gain_db": 4.0, "q": 0.7 }], "preamp": 0.0 }
      },
      "devices": { "<OutputDevice id>": { } }
    },
    "corrections": { }
  }
  ```

  - **`mode` is a key string**, and an unknown one reads as `ten_band`.
  - **The preamp belongs to each mode.** A ten-band preamp set against boosts would otherwise cut a
    parametric curve that already levels itself.
  - **The old top-level `band_gains`, `preset` and `preamp` become a read-once legacy.**
    - They are written only while set, as `LegacyEq` is (`services/settings/playback.rs:57-70`).
    - Boot moves them into the entry of the device about to play, ahead of the engine's seed, in
      the same write that drops them. Boot already runs `move_legacy_eq` there
      (`services/settings/eq.rs:61-70`).
- **First sight copies the curve in use.**
  - The engine keeps playing what it plays for an aim with no entry, and answers it as
    `playing_eq`. That curve is the copy a device with no entry is given, so nothing changes in
    sound while it is written. A lender tracked in the app could copy the wrong curve when
    `output_changed`, a coalescing tick, folds two quick picks into one.
  - The copy is taken by one function, `library::equalizer`'s private `own`, so a drag on a device
    that has no entry yet takes the same path as `follow_heard`.
  - Entries are never pruned, as with corrections and crossfeed: one per device ever picked.

### Parametric

- **One range for the parametric curve: the correction's.** Up to 20 filters, 10 Hz–24 kHz,
  ±30 dB, Q 0.05–20 (`entities/parametric.rs:9-19`).
  - An import must take whatever a correction takes.
  - The ten bands keep ±12 dB.
- **Typed values.** A typed value outside its range is held to the range's end. One that won't
  parse puts the field back.
- **Decimal mark.** Rust parses either `.` or `,` as the decimal mark, since `InputType.decimal`
  takes the locale's.
- **Bands keep the order they were added in.** A slot keeps its filter, so an edit can stay in
  place.
- **A new band** is a 1 kHz peak at 0 dB with the ten bands' Q, so it is silent until its gain
  moves.
- **Reset follows the mode.**
  - Ten bands: Flat, as today.
  - Parametric: no bands and a 0 dB preamp.
  - Either offers Undo for the device it reset.
- **Import fills the device's parametric curve and switches it to parametric.**
  - The file's `Preamp:` is ignored, because the curve levels itself. The correction does the
    same (`library/parametric.rs:103-105`).
  - Replacing bands already there offers Undo, through the same restore as Reset.

### DSP

- **One filter stage, two mounts.**
  - The correction's two-bank stage (`correction/bank.rs`) becomes a generic `FilterStage`.
    `EqSource` runs one for the correction and one for the equalizer.
  - That deletes `EqSource`'s own ten-band bank.
- **When the stage swaps in place, and when it crossfades.** Each mount says which it takes, as a
  `Retune` given to its stage.
  - The equalizer's swaps in place only for a glide of the ten bands: the same count, each slot
    keeping its kind, frequency and Q, and no gain moving more than 1 dB. That covers a drag.
  - It crossfades any other change over the correction's 50 ms. That covers every typed value, a
    preset pick, a mode switch, adding or removing a band, a change of type, an import, and a
    device change between unlike curves.
  - A parametric curve never glides. It levels itself, so in place its headroom would step the
    output; a crossfade eases each bank's level instead.
  - Phase 3's hand test is why. A typed value or a preset retuned in place clicked (−19 to
    −31 dBFS remainders on a two-tone test), a slot coming back from rest at full gain or a filter
    leaving at once stepping the signal. The preset click predates this branch.
  - The correction's crossfades every change.
- **Slots and idling.**
  - A slot within 0.05 dB of unity, or past Nyquist, sits out, a correction's filter included.
  - A slot coming back starts from rest.
  - Ten-band mode always publishes all ten bands, so its shape never changes. The engine publishes
    them flat before any source reads them.
  - A correction with no filters, which `eq.json` can now hold, plays as none.
- **Headroom stays per bank, on one stage at a time.**
  - A published set carries its `Levelling` under the sequence count: a correction and a parametric
    curve level themselves, the ten bands don't. It rides the set rather than `EqShared`, since a
    mode switch's two banks differ in it and a cell outside the count can be read a frame apart
    from its set.
  - A bank's headroom is computed over its own curve and the other stage's playing curve together,
    wherever either one runs and levels itself; otherwise it is 1.0.
  - One stage carries it: the one crossfading, and at rest the correction while it plays,
    otherwise the equalizer. The other plays at unity. Both compute the same level at a handover,
    and every path Phase 2 pinned computes what it did.
  - **A gain that steps ahead of a stage is carried into that stage's filter state.** A recursive
    filter's state holds its past input; a gain stepping in front of it leaves that state at the
    old level, and the filter rings. Phase 3's hand test caught it: moving the level from after the
    equalizer to the correction ahead of it spiked a +12 dB shelf's 100 Hz tone from −11.5 to
    +4.9 dBFS for 5 ms. Scaling the state by the same step makes the filter behave as if the new
    gain had always been there, so the step reaches the output as a level change and nothing
    rings. That covers a handover, the correction's level moving under an equalizer edit, the
    preamp and `ReplayGain`.
    - The stage runs its own Direct Form 1, `biquad`'s arithmetic in `biquad`'s order, since
      `biquad` keeps its state private. Every pinned sample holds.
    - One gain ramped in one place, with fades sequenced around it, was the other way considered.
      It would still step the equalizer's input, only slower, and it costs a fade's length again.
  - Through a crossfade each bank is weighted by its share times its own headroom, so the mix
    never passes either curve's peak. Every sample, crossfades included, is the one `main` writes,
    a correction filter within 0.05 dB of flat excepted.
  - One gain gliding across the swap was built first and failed the hand test. The output is a
    blend of the two curves times a moving gain, which overshoots mid-fade at the boost: +0.5 dB at
    a 6 dB correction's peak, growing with the boost.
  - Only one stage fades at a time: each stage's poll waits out the other's fade, so a device
    change between unlike curves fades the correction, then the equalizer.
- **The switch stays an instant gate.**
  - A crossfade on the equalizer's stage while the switch is off lands at once, since nothing steps
    it.
- **Nothing new runs on the audio thread.**
  - A set is read onto the stack under the sequence count.
  - Banks and the response grid are built with the source, on the control thread.
  - The ten-band path costs what it costs today.

### Device naming

- **Every write targets the device as named for the display.**
- The naming leaves the Headphones card's module, because a second card reads it.
- Each equalizer surface names the device on mount, as the Headphones card's first row does
  (`headphones-section.slint:44-49`). Its controls wait while the name is pending. The preset
  `Dropdown` has no disabled state, so a pick in that window writes nothing, and the naming's paint
  puts the dropdown back.
- A device with only an equalizer, unplugged, reads "Not connected" with no name. A crossfeed-only
  device does the same today.

## Structure

### Duplication collapsed first, in the phase that brings the second mount

1. **Phase 1: the device naming leaves the Headphones card.** `Card`'s naming and paint fan-out
   (`melodia-views/src/ui/headphones.rs:44-103`) becomes `ui/device_settings.rs`. The correction,
   crossfeed and equalizer each paint from it.
2. **Phase 1: the ten-band constants move to `melodia-core`.** `NUM_BANDS`, `BAND_FREQS`, `BAND_Q`,
   the gain and preamp ranges, the clamps and `PRESETS` go to a new `entities/equalizer.rs`.
   - The engine's per-device map needs them, and the engine names `melodia-core`, not the DSP's
     constants.
   - `library::settings::EqCurve` collapses into the entity's `TenBandCurve`.
3. **Phase 2: the filter types leave the correction.**
   - These types move from `entities/correction.rs` to `entities/parametric.rs`:
     - the filter as `ParametricFilter`, with `FilterKind`
     - the set as `FilterSet`, holding 0–20 filters
     - the ranges and their errors
     - `ParsedProfile`, `SkippedLine`, `SkipReason` and `ProfileRefusal`
   - The parser refuses an empty file itself, since an empty set is now valid (a parametric curve
     with no bands).
   - `Correction`, `CorrectionOrigin` and `AutoEqEntry` stay. On disk nothing moves, since serde
     names fields, not types.
4. **Phase 2: the parser and the import read become `library::parametric`.** That is
   `library/correction/parametric.rs`, with `import_file`, `import_paste` and the size cap from
   `apply.rs:17-99`.
   - `library::correction` keeps three production files, so `correction_facade.rs`'s floor drops
     to two to stay loose.
   - It keeps every `AutoEq` path.
5. **Phase 2: `correction/{bank,shared,response}.rs` become `filters/{stage,shared,response}.rs`.**
   `CorrectionStage` becomes `FilterStage`, and `CorrectionWriter`/`CorrectionShared` become
   `FilterSetWriter`/`FilterSetShared`.
6. **Phase 3: the import dialog takes a destination.**
   - The `CorrectionImport` global, `correction-import-body.slint` and `ui/correction/import.rs`
     become `ParametricImport`, `parametric-import-body.slint` and `ui/parametric_import.rs`.
   - The dialog applies to the correction or the equalizer.
   - The one-ear refusal's text drops "correction".

### Which file owns what

| Where | Owns |
|---|---|
| `melodia-core/src/entities/equalizer.rs` (new, P1) | `TenBandCurve`, `EqSetting`, the ten-band constants and presets; P2 adds `TenBandCurve::filters`, the ten peaks the engine publishes; P3 adds `EqMode` and `ParametricCurve` |
| `melodia-core/src/entities/parametric.rs` (new, P2) | `ParametricFilter`, `FilterKind`, `FilterSet`, ranges, the parse result types; P3 adds `set_or_none`, how `eq.json` reads a curve's or a correction's set |
| `melodia-playback/.../filters/{stage,shared,response}.rs` (P2) | The generic two-bank stage and each bank's headroom, its sequence-counted set, the response grid; P3 adds `direct_form.rs`, the Direct Form 1 whose state a gain step is carried into |
| `melodia-playback/.../equalizer.rs` | `EqSource` with two stages and the headroom's carrier, `EqShared` (switch, preamp, the published set and its `Levelling`) |
| `melodia-engine/.../backend/device_settings.rs` (renamed from `headphones.rs`, P1) | `DeviceSettings`: the heard device, and the correction, crossfeed and new `EqControl` it aims |
| `melodia-engine/.../backend/equalizer.rs` (new, P1) | `EqControl`: every device's `EqSetting`, publishing the heard device's and keeping what plays for an aim with no entry, which `playing_eq` answers |
| `melodia-app/src/services/settings/eq.rs` | `EqData` (`curves`, `corrections`, the read-once legacy curve) and its boot move |
| `melodia-app/src/library/equalizer.rs` (new, P1) | Modelled on `library::crossfeed`: `setting_for`, previews, commits, `reset`/`restore`, `follow_heard`, and the private `own` over `DeviceMap::get_or_insert_with` |
| `melodia-app/src/tasks/equalizer_follow.rs` (new, P1) | Follows `output_changed` into `library::equalizer::follow_heard`, as `queue_prune` follows `library_changed` |
| `melodia-app/src/library/parametric.rs` (new, P2) | The parser and the file and paste reads, for both destinations |
| `melodia-app/src/library/headphones.rs` → `heard_device.rs` (P1) | The heard device's naming. Nothing in it is about headphones |
| `melodia-app/src/state/mod.rs` | `eq_curves: Arc<Shadowed<DeviceMap<EqSetting>>>` beside `corrections`/`crossfeed`, and the seed |
| `melodia-views/src/ui/device_settings.rs` (new, P1) | `DeviceSettings`: the naming and paint fan-out from `ui/headphones.rs` |
| `melodia-views/src/ui/equalizer.rs` (P1), split into `ui/equalizer/{mod,ten_band,parametric}.rs` (P3) | The global's wiring per mode; `CurveUndo { device, before }` |
| `melodia-views/src/ui/parametric_import.rs` (P3) | The import dialog, for either destination |
| `melodia-views/src/ui/undo/removal.rs` | `absorb` merging two equalizer holds only for one device |
| `melodia-ui/ui/globals/audio.slint` | `Headphones` becomes `HeardDeviceUi`, read by every per-device surface (P1); `Equalizer` gains `mode`, `bands` and the band callbacks (P3) |
| `melodia-ui/ui/components/settings/heard-device-row.slint` (new, P1) | `HeardDeviceText` and `HeardDeviceRow`, the device row both cards mount |
| `melodia-ui/ui/components/settings/parametric-bands.slint` (new, P3) | The band row and list, shared by the card and the dialog |
| `views/settings/equalizer-section.slint`, `components/dialog/equalizer-body.slint` | The device row (P1); the mode chips and the band list (P3); the dialog joins `body-scrolls` with its own scroller |

`equalizer.rs` shrinks from 602 to 530 lines in Phase 2, and `filters/stage.rs` is 300.
`app-window.slint` (753 lines) gains only export lines. Each new file stays well under 800.

## Phases

Each phase ticks itself done in its own change, and updates the docs it makes wrong in that same
phase. The gates follow the files edited:

- `cargo fmt --all` and `cargo clippy --all-targets --locked --workspace -- -D warnings`
- `cargo test --locked --workspace`, fixing any test the phase broke
- `scripts/update-translations.py` with all fifteen catalogs filled, for new strings
- the comment audit in `code-style.md`

Hand checks are listed per phase. With the `melodia-ui` MCP tools loaded and `cargo mcp` running,
they are done through MCP.

On Windows all three phases' hand checks ran, the shared device switches among them. A click was
read off a loopback capture of a two-tone file rather than heard, and "sounds as on `main`" rests
on the effect fingerprints holding there.

### Phase 1: the equalizer per device (done)

- **Deduplication first:** items 1 and 2 of the list above, and the two renames in the table.
- **Data:**
  - the `eq.json` shape with `ten_band` only
  - the legacy move into the boot device's entry
  - the `eq_curves` shadow
  - `library::equalizer`
  - `equalizer_follow`
- **Engine:**
  - `EqControl` publishes the heard device's ten gains and preamp through today's `EqShared`.
  - `set_eq_curves` replaces `set_eq_band`, `set_eq_gains` and `set_eq_preamp`, and the
    `player_set_eq_*` wrappers go with them.
  - Tests that drove those setters move to System default's entry: `common/effects.rs`,
    `audio_thread_allocations.rs`, `bit_perfect.rs`, `crossfade.rs`.
  - Every fingerprint holds.
- **UI:**
  - The card and the dialog show the device row and paint per device.
  - `CurveUndo` carries the device, and `absorb` gets a same-device guard.
  - The device row's description, now `HeardDeviceText.device-desc`, names the equalizer.
- **Tests this phase breaks and fixes:**
  - `services/tests/eq_tests.rs` (it spells the old shape)
  - `library/settings/tests/playback_tests.rs` (the bit-perfect reset keeps the curve)
  - the engine's `correction_tests.rs` (the rename)
- **Docs:**
  - README.md:17, :128 and :469: the equalizer per device, and the `eq.json` row
  - the comments `HeadphoneControls` and `Card` carried, moved with them

Hand checks:

- device switches mid-track, picked in the Output card: on Windows, any device; on Linux, an
  exclusive claim
- a device picked for the first time keeps the curve playing, then diverges once edited
- a preset change mid-track
- Reset and Undo on two devices in turn
- a restart keeps every device's curve
- a 0.25.0 `eq.json` updated in place, its curve on the device that played it

### Phase 2: one filter stage for the correction and the equalizer (done)

Nothing anyone hears changes in this phase.

- **The moves:** items 3 to 5 of the list above.
- **The stage:**
  - in place for a set of the same shape
  - crossfade for anything else
  - per-slot idling
- **The ten bands run through a second `FilterStage`.** The engine designs them as ten peaks at
  `BAND_FREQS`.
- **Headroom stays per bank**, computed over both stages' curves.
- **Proof that nothing changed:**
  - Every fingerprint holds unedited. A moved one means the sound changed, not a pin to re-take.
  - The allocation test passes.
  - `scripts/compare-playback.py` against `main` reports identical output and CPU time within its
    noise on every case.
  - Wall time and what the comparison resolves are stated before it runs.
- **Tests this phase breaks and fixes:**
  - `correction/tests/bank_tests.rs`, which pins per-bank headroom
  - `equalizer_tests.rs`, wherever it reaches the deleted bank
- **Docs:**
  - `.claude/rules/unsafe-rust.md:154` and `:164`: the cascades' shape and `next_active`'s loops
  - ADR 0010, re-read: an ADR is never rewritten, and it states nothing this phase falsifies

Hand checks:

- a ten-band drag
- a preset pick
- correction on, off, and switched between devices
- the switch flipped mid-track

Each sounds as it does on `main`.

### Phase 3: the parametric mode (done)

- **Deduplication first:** item 6 of the list above.
- **Data:** `EqMode` and `ParametricCurve` join `EqSetting` under `#[serde(default)]`.
- **Engine:** it publishes the mode's set, the mode's preamp and whether the curve levels itself.
- **UI:**
  - the mode chips
  - `parametric-bands.slint`: a type `Dropdown` (`manual: true`), three `NumberInput`s and a
    `RemoveRowButton`, following `SmartRuleRowView`'s row. A `NumberInput` sends its value on
    Enter or focus loss, so a half-typed number is never heard, and shows Rust's value again
    after, which is how a refused one goes back.
  - **Add band**, **Import** and **Reset**
  - the preset row hidden in parametric mode
  - the dialog's scroller
- **Import:** to either destination, with Undo when it replaces bands.
- **Measure:** a twenty-band parametric curve against the ten bands with `playback_cost`, through a
  scratch case Phase 4 keeps or drops.
- **Docs:**
  - README.md:17, :116, :128 and :129. :129 says where the level comes down, which now includes a
    parametric curve
  - `EqualizerText.enable-desc`
  - `ui-patterns.md`'s catalogue: the band row, and the import dialog's two destinations

Hand checks:

- a narrow parametric cut on a resonance
- a big low-shelf boost near clipping: the level comes down with no limiter pumping
- an AutoEq profile imported, then undone
- modes switched mid-track
- a band added, removed, and its type changed mid-track
- typed values out of range and in a comma locale
- twenty bands in the dialog

Listen for a click at each.

### Phase 4: Tests

Waits for the hand checks above and a go that names the tests.
