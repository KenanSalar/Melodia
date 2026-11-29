//! The pulling thread neither allocates nor frees. A free counts as much as an allocation: it takes
//! the allocator's lock too, which is why the voice hands spent sources back (`voice::Loaded`).
//!
//! Counted per thread around what the output paths share: `MixerPull::fill`, `MixerPull::service`,
//! and `BlockEncoder::encode` in each `DeviceFormat`. Control ops stay outside the count, as they
//! run off the audio thread in the app. Out of reach: `Feed::fill` and the shared integer path's
//! staging, dither and conversion, the staging growing once when a host hands a larger block than
//! asked for; the writers' device I/O and hardware volume; WASAPI's `restart()` silence; anything a
//! C library allocates.

use std::fmt;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use allocation_counter::AllocationInfo;
use melodia_audio::player::source::audio::{Sample, SampleRate, Shape, frames_in};
use melodia_core::entities::correction::{
    Correction, CorrectionFilter, CorrectionFilters, CorrectionOrigin, FilterKind,
};
use melodia_core::entities::crossfeed::{CrossfeedSetting, CrossfeedStrength};
use melodia_core::entities::device_map::DeviceMap;
use melodia_core::entities::loudness::GainOrigin;
use melodia_core::entities::track::TrackAudio;
use melodia_engine::player::engine::backend::{PlaybackCheck, PlaybackEngine};
use melodia_engine::player::engine::fixtures::whole_file;
use melodia_playback::player::playback::decks::DECK_COUNT;
use melodia_playback::player::playback::equalizer::NUM_BANDS;
use melodia_playback::player::playback::output::convert::Resampler;
use melodia_playback::player::playback::output::encode::{BlockEncoder, DeviceFormat};
use melodia_playback::player::playback::output::mixer::{self, MixerPull};
use melodia_playback::player::playback::replaygain::{RgMode, TrackReplayGain};

mod common;
#[path = "common/land.rs"]
mod land;
#[path = "common/wav.rs"]
mod wav;

use common::shape;
use wav::write_wav;

const CHANNELS: u16 = 2;
const FILE_RATE: u32 = 44_100;
const FIXTURE: Duration = Duration::from_secs(1);

/// Deeper than the fixture, so it decodes whole before it mounts and no deck holds.
const DECODE_AHEAD: Duration = FIXTURE.saturating_add(Duration::from_secs(1));

/// A host's block, not a whole number of lockstep steps, so the short last step is counted too.
const CALLBACK_FRAMES: usize = 1_000;

const FORMATS: [DeviceFormat; 6] = [
    DeviceFormat::S16,
    DeviceFormat::S24Packed,
    DeviceFormat::S24Low,
    DeviceFormat::S24High,
    DeviceFormat::S32,
    DeviceFormat::F32,
];

/// Played before a change, so it lands on a deck already running.
const LEAD_IN: Duration = Duration::from_millis(200);

/// Played after a change: past every stage's ramp, so the whole landing is counted.
const SETTLE: Duration = Duration::from_millis(300);

const PAST_THE_END: Duration = FIXTURE.saturating_add(Duration::from_millis(500));

/// Past where a track skipped after [`LEAD_IN`] would have ended, short of its successor's end.
const PAST_THE_SKIPPED_END: Duration = FIXTURE.saturating_sub(Duration::from_millis(100));

/// Past what [`LEAD_IN`] and [`SETTLE`] play together, so only a landed seek reaches it.
const SEEK_TO_MS: u64 = 600;

const CROSSFADE_MS: u64 = 300;

const FASTER: f64 = 1.25;
const SLOWER: f64 = 0.8;

const EQ_GAINS: [f32; NUM_BANDS] = [5.0, 3.0, 1.5, -1.0, -2.0, 1.0, 2.0, -1.5, 3.0, 6.0];
const EQ_PREAMP_DB: f32 = 6.0;

/// Track and album gains apart, so a mode change moves the level.
const BAKED_GAIN: TrackReplayGain = TrackReplayGain {
    track_gain: Some(-3.0),
    track_peak: Some(0.45),
    album_gain: Some(2.0),
    album_peak: Some(0.5),
    origin: GainOrigin::Tagged,
};
const RG_PREAMP_DB: f32 = 4.0;

const CORRECTION: [CorrectionFilter; 2] = [
    CorrectionFilter { kind: FilterKind::LowShelf, freq_hz: 105.0, gain_db: 4.0, q: 0.7 },
    CorrectionFilter { kind: FilterKind::Peaking, freq_hz: 3_000.0, gain_db: -3.5, q: 1.4 },
];
const OTHER_CORRECTION: [CorrectionFilter; 1] =
    [CorrectionFilter { kind: FilterKind::HighShelf, freq_hz: 8_000.0, gain_db: -5.0, q: 0.7 }];

const OTHER_CROSSFEED_STRENGTH: f32 = 0.3;

/// Each channel's two sawtooth periods in frames, primes so neither channel repeats the other.
const SAW_PERIODS: [[i64; 2]; 2] = [[101, 449], [167, 733]];
const SAW_PEAK: i64 = 6_000;
const NOISE_SEED: i32 = 0x2545_F491;

#[derive(Clone, Copy)]
struct Device {
    rate: u32,
    resampler: Resampler,
}

/// The file's rate, so nothing converts.
const MATCHING: Device = Device { rate: FILE_RATE, resampler: Resampler::Linear };

/// Above the file's rate through the band-limited kernel, as Linux plays by default.
const CONVERTING: Device = Device { rate: 48_000, resampler: Resampler::BandLimited };

#[derive(Clone, Copy)]
enum Call {
    Fill,
    Service,
    Encode(DeviceFormat),
}

impl fmt::Display for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fill => write!(f, "`MixerPull::fill` of {CALLBACK_FRAMES} frames"),
            Self::Service => f.write_str("`MixerPull::service`"),
            Self::Encode(format) => {
                write!(f, "`BlockEncoder::encode` of {CALLBACK_FRAMES} frames into {format}")
            }
        }
    }
}

/// Where in a scenario a counted call runs.
#[derive(Clone, Copy)]
struct Moment {
    scenario: &'static str,
    frame: u64,
}

impl Moment {
    fn count(self, call: Call, run: impl FnOnce()) {
        let counted = allocation_counter::measure(run);
        assert_eq!(
            counted,
            AllocationInfo::default(),
            "{}: {call} at output frame {} reached the allocator on the pulling thread",
            self.scenario,
            self.frame
        );
    }
}

/// One exclusive writer's encoder, with the copy of the block it dithers in place.
struct Encoding {
    format: DeviceFormat,
    encoder: BlockEncoder,
    block: Vec<Sample>,
}

/// The test standing in for the output's thread. Everything it touches is allocated up front.
struct AudioThread {
    pull: MixerPull,
    rate: SampleRate,
    block: Vec<Sample>,
    encodings: [Encoding; FORMATS.len()],
    moment: Moment,
}

impl AudioThread {
    fn new(scenario: &'static str, pull: MixerPull, device: Shape) -> Self {
        let samples = CALLBACK_FRAMES * usize::from(device.channels.get());
        let encodings = FORMATS.map(|format| Encoding {
            format,
            encoder: BlockEncoder::new(format, samples),
            block: vec![0.0; samples],
        });
        Self {
            pull,
            rate: device.rate,
            block: vec![0.0; samples],
            encodings,
            moment: Moment { scenario, frame: 0 },
        }
    }

    fn play(&mut self, span: Duration) {
        let callbacks = frames_in(span, self.rate).div_ceil(CALLBACK_FRAMES as u64);
        for _ in 0..callbacks {
            self.callback();
        }
    }

    /// What an exclusive writer does with each block, in every format.
    fn callback(&mut self) {
        let Self { pull, block, encodings, moment, .. } = self;
        moment.count(Call::Fill, || pull.fill(block));
        for Encoding { format, encoder, block: copy } in encodings {
            copy.copy_from_slice(block);
            moment.count(Call::Encode(*format), || {
                encoder.encode(copy);
            });
        }
        moment.frame += CALLBACK_FRAMES as u64;
    }

    /// Lands a blocking op, counting each service call it waits on.
    fn land<T: Send + 'static>(
        &mut self,
        op: impl FnOnce() -> T + Send + 'static,
    ) -> io::Result<T> {
        let Self { pull, moment, .. } = self;
        land::land(|| moment.count(Call::Service, || pull.service()), op)
    }
}

struct Rig {
    engine: Arc<PlaybackEngine>,
    track: TrackAudio,
    thread: AudioThread,
    _fixture: tempfile::TempDir,
}

impl Rig {
    fn start(&self) -> io::Result<()> {
        self.engine.play_media(&self.track, 1.0, 1.0, None, BAKED_GAIN).map_err(io::Error::other)
    }

    /// A track start onto a deck already playing, which waits for its clear.
    fn land_start(&mut self) -> io::Result<()> {
        let engine = Arc::clone(&self.engine);
        let track = self.track.clone();
        self.thread
            .land(move || engine.play_media(&track, 1.0, 1.0, None, BAKED_GAIN))?
            .map_err(io::Error::other)
    }

    fn land_seek(&mut self, position_ms: u64) -> io::Result<()> {
        let engine = Arc::clone(&self.engine);
        let track = self.track.clone();
        self.thread.land(move || engine.seek(&track, position_ms, BAKED_GAIN))
    }

    /// Every counted callback carried the track, a change's landing included.
    fn assert_still_playing(&self) {
        assert!(self.engine.holds_source(), "the track ran out before its last counted callback");
    }
}

/// Runs `body` against a fresh engine on a runtime thread that may block.
fn run(
    scenario: &'static str,
    device: Device,
    body: impl FnOnce(&mut Rig) -> io::Result<()>,
) -> io::Result<()> {
    tokio::task::block_in_place(|| body(&mut rig(scenario, device)?))
}

fn rig(scenario: &'static str, device: Device) -> io::Result<Rig> {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("signal.wav");
    write_signal(&path)?;

    let device_shape = shape(CHANNELS, device.rate);
    let (mixer, pull) = mixer::pair(DECK_COUNT, device_shape);
    let engine = PlaybackEngine::new(&mixer, tokio::runtime::Handle::current(), DECODE_AHEAD)
        .map(Arc::new)
        .map_err(io::Error::other)?;
    engine.set_resampler(device.resampler);

    Ok(Rig {
        engine,
        track: whole_file(&path.to_string_lossy()),
        thread: AudioThread::new(scenario, pull, device_shape),
        _fixture: fixture,
    })
}

/// [`FIXTURE`] of two sawtooths per channel under seeded noise, the channels different and the
/// first frame not zero. Integers alone, so the bytes are the same on every platform.
fn write_signal(path: &Path) -> io::Result<()> {
    let shape = shape(CHANNELS, FILE_RATE);
    let frames = i64::try_from(frames_in(FIXTURE, shape.rate)).map_err(io::Error::other)?;
    let mut noise = NOISE_SEED;
    let mut pcm = Vec::new();
    for frame in 0..frames {
        for [low, high] in SAW_PERIODS {
            noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let level = saw(frame, low) + saw(frame, high) + i64::from(noise >> 20);
            pcm.extend_from_slice(&i16::try_from(level).map_err(io::Error::other)?.to_le_bytes());
        }
    }
    write_wav(path, shape, 16, &pcm)
}

/// Starts at its trough, which keeps the first frame off zero.
fn saw(frame: i64, period: i64) -> i64 {
    -SAW_PEAK + 2 * SAW_PEAK * frame.rem_euclid(period) / period
}

fn equalizer(engine: &PlaybackEngine) {
    engine.set_eq_enabled(true);
    engine.set_eq_gains(&EQ_GAINS);
    engine.set_eq_preamp(EQ_PREAMP_DB);
}

fn replaygain(engine: &PlaybackEngine) {
    engine.set_replaygain_enabled(true);
    engine.set_replaygain_mode(RgMode::Track);
    engine.set_replaygain_preamp(RG_PREAMP_DB);
    engine.set_replaygain_prevent_clipping(true);
}

fn correction(engine: &PlaybackEngine) -> io::Result<()> {
    engine.set_corrections(corrections(&CORRECTION)?);
    engine.set_correction_enabled(true);
    Ok(())
}

fn crossfeed(engine: &PlaybackEngine) {
    engine.set_crossfeed(crossfeed_at(CrossfeedStrength::default()));
}

fn corrections(filters: &[CorrectionFilter]) -> io::Result<DeviceMap<Correction>> {
    let filters = CorrectionFilters::try_from(filters.to_vec()).map_err(io::Error::other)?;
    Ok(system_default(Correction { origin: CorrectionOrigin::Paste, device_name: None, filters }))
}

fn crossfeed_at(strength: CrossfeedStrength) -> DeviceMap<CrossfeedSetting> {
    system_default(CrossfeedSetting { enabled: true, strength })
}

/// System default's entry alone, the one a device-free engine plays.
fn system_default<T>(value: T) -> DeviceMap<T> {
    let mut map = DeviceMap::default();
    map.insert(None, value);
    map
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_track_with_every_effect_off_plays_through_without_reaching_the_allocator()
-> io::Result<()> {
    run("every effect off", MATCHING, |rig| {
        rig.start()?;
        rig.thread.play(PAST_THE_END);

        assert!(!rig.engine.holds_source(), "the track never ran out, so its end went uncounted");
        Ok(())
    })
}

/// The visualizer is armed too: its tap writes on the pulling thread only while Now Playing shows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_track_with_every_effect_on_plays_through_without_reaching_the_allocator()
-> io::Result<()> {
    run("every effect on", CONVERTING, |rig| {
        equalizer(&rig.engine);
        replaygain(&rig.engine);
        correction(&rig.engine)?;
        crossfeed(&rig.engine);
        rig.engine.set_visualizer_enabled(true);
        rig.start()?;
        rig.engine.set_speed(FASTER);
        rig.thread.play(PAST_THE_END);

        assert!(!rig.engine.holds_source(), "the track never ran out, so its end went uncounted");
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_seek_never_reaches_the_allocator() -> io::Result<()> {
    run("a seek", CONVERTING, |rig| {
        rig.start()?;
        rig.thread.play(LEAD_IN);
        rig.land_seek(SEEK_TO_MS)?;
        rig.engine.collect_spent();
        rig.thread.play(SETTLE);

        assert!(rig.engine.query_position() >= SEEK_TO_MS, "the seek never landed");
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_skip_over_a_playing_deck_never_reaches_the_allocator() -> io::Result<()> {
    run("a skip", CONVERTING, |rig| {
        rig.start()?;
        rig.thread.play(LEAD_IN);
        rig.land_start()?;
        rig.engine.collect_spent();
        rig.thread.play(PAST_THE_SKIPPED_END);

        assert!(rig.engine.holds_source(), "the skipped-to track is not what played on");
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gapless_handover_never_reaches_the_allocator() -> io::Result<()> {
    run("a gapless handover", CONVERTING, |rig| {
        rig.start()?;
        rig.thread.play(LEAD_IN);
        rig.engine.preload_gapless(&rig.track, BAKED_GAIN);
        assert!(rig.engine.is_gapless_preloaded(), "the next track was never staged");
        rig.thread.play(FIXTURE);

        assert_eq!(
            rig.engine.check_playback_state(),
            PlaybackCheck::GaplessTransition,
            "the staged track never took the deck over"
        );
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crossfade_never_reaches_the_allocator_through_its_overlap_and_drain() -> io::Result<()> {
    run("a crossfade", CONVERTING, |rig| {
        rig.start()?;
        rig.thread.play(LEAD_IN);
        rig.engine
            .begin_crossfade(&rig.track, BAKED_GAIN, CROSSFADE_MS, 1.0, 1.0)
            .map_err(io::Error::other)?;
        assert!(rig.engine.is_crossfading(), "the next track cut in rather than fading");
        rig.thread.play(Duration::from_millis(CROSSFADE_MS).saturating_add(SETTLE));

        assert!(!rig.engine.is_crossfading(), "the outgoing deck never drained");
        Ok(())
    })
}

/// Both sides of a step of one, above which the kernel stretches.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_speed_change_never_reaches_the_allocator() -> io::Result<()> {
    run("a speed change", CONVERTING, |rig| {
        rig.start()?;
        rig.thread.play(LEAD_IN);
        rig.engine.set_speed(FASTER);
        rig.thread.play(SETTLE);
        rig.engine.set_speed(SLOWER);
        rig.thread.play(SETTLE);

        rig.assert_still_playing();
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_eq_band_change_never_reaches_the_allocator() -> io::Result<()> {
    run("an EQ band change", CONVERTING, |rig| {
        equalizer(&rig.engine);
        rig.start()?;
        rig.thread.play(LEAD_IN);
        rig.engine.set_eq_band(3, 4.0);
        rig.thread.play(SETTLE);

        rig.assert_still_playing();
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_preamp_change_never_reaches_the_allocator() -> io::Result<()> {
    run("a preamp change", CONVERTING, |rig| {
        equalizer(&rig.engine);
        rig.start()?;
        rig.thread.play(LEAD_IN);
        rig.engine.set_eq_preamp(-3.0);
        rig.thread.play(SETTLE);

        rig.assert_still_playing();
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_correction_set_never_reaches_the_allocator() -> io::Result<()> {
    run("a correction set change", CONVERTING, |rig| {
        correction(&rig.engine)?;
        rig.start()?;
        rig.thread.play(LEAD_IN);
        rig.engine.set_corrections(corrections(&OTHER_CORRECTION)?);
        rig.thread.play(SETTLE);

        rig.assert_still_playing();
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switching_the_correction_off_and_on_never_reaches_the_allocator() -> io::Result<()> {
    run("a correction switch", CONVERTING, |rig| {
        correction(&rig.engine)?;
        rig.start()?;
        rig.thread.play(LEAD_IN);
        rig.engine.set_correction_enabled(false);
        rig.thread.play(SETTLE);
        rig.engine.set_correction_enabled(true);
        rig.thread.play(SETTLE);

        rig.assert_still_playing();
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crossfeed_amount_change_never_reaches_the_allocator() -> io::Result<()> {
    run("a crossfeed amount change", CONVERTING, |rig| {
        crossfeed(&rig.engine);
        rig.start()?;
        rig.thread.play(LEAD_IN);
        let strength =
            CrossfeedStrength::try_from(OTHER_CROSSFEED_STRENGTH).map_err(io::Error::other)?;
        rig.engine.set_crossfeed(crossfeed_at(strength));
        rig.thread.play(SETTLE);

        rig.assert_still_playing();
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replaygain_mode_change_never_reaches_the_allocator() -> io::Result<()> {
    run("a ReplayGain mode change", CONVERTING, |rig| {
        replaygain(&rig.engine);
        rig.start()?;
        rig.thread.play(LEAD_IN);
        rig.engine.set_replaygain_mode(RgMode::Album);
        rig.thread.play(SETTLE);

        rig.assert_still_playing();
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resampler_change_never_reaches_the_allocator() -> io::Result<()> {
    run("a resampler change", CONVERTING, |rig| {
        rig.engine.set_resampler(Resampler::Linear);
        rig.start()?;
        rig.thread.play(LEAD_IN);
        rig.engine.set_resampler(Resampler::BandLimited);
        rig.thread.play(SETTLE);
        rig.engine.set_resampler(Resampler::Linear);
        rig.thread.play(SETTLE);

        rig.assert_still_playing();
        Ok(())
    })
}

/// Off unity and back, the voice short-circuiting at unity.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_volume_change_never_reaches_the_allocator() -> io::Result<()> {
    run("a volume change", CONVERTING, |rig| {
        rig.start()?;
        rig.thread.play(LEAD_IN);
        rig.engine.set_volume(0.5);
        rig.thread.play(SETTLE);
        rig.engine.set_volume(1.0);
        rig.thread.play(SETTLE);

        rig.assert_still_playing();
        Ok(())
    })
}
