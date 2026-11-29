//! What each stage that shapes the sound plays, pinned exactly: blake3 over the mixer's f32 output
//! as little-endian bytes, with no tolerance to pass the small change this exists to catch.
//!
//! A change meant to alter a case pastes what its failure heard into [`pinned`] and gives the why
//! in its commit message. The fixture is integer WAV, since a lossy decoder's transform runs
//! through the platform's maths library. The hash comes before any encoder, whose dither decides
//! per block and would pin the block size too. A case Windows rounds differently holds one
//! fingerprint per OS through `cfg_select!`.

use std::fmt;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use melodia_audio::player::source::audio::{Sample, Shape, frames_in};
use melodia_engine::player::engine::backend::PlaybackEngine;
use melodia_playback::player::playback::decks::DECK_COUNT;
use melodia_playback::player::playback::output::convert::Resampler;
use melodia_playback::player::playback::output::mixer::{LOCKSTEP_FRAMES, MixerPull};
use melodia_playback::player::playback::replaygain::RgMode;

mod common;
#[path = "common/effects.rs"]
mod effects;
#[path = "common/pull.rs"]
mod pull;
#[path = "common/signal.rs"]
mod signal;
#[path = "common/wav.rs"]
mod wav;

use effects::{
    BAKED_GAIN, CROSSFADE_MS, FASTER, SLOWER, correction, crossfeed, equalizer, every_effect,
    replaygain,
};
use signal::{CONVERTING, Device, FILE_RATE, Fixture, MATCHING};

mod pinned {
    use super::Fingerprint;

    pub const EQUALIZER: Fingerprint<'static> = Fingerprint {
        level: -23.99,
        peak: -11.30,
        hash: "76a2be724382ae062a1fe48aa977d6629b1d99ddb41dc6cc6165aea5f0b8d0b2",
    };
    pub const LIMITER: Fingerprint<'static> = Fingerprint {
        level: -9.80,
        peak: 0.00,
        hash: "a39dc0ff9d61e2ebcefd18e9748e61268c47babcde6c462b38f7b023620ac380",
    };
    pub const REPLAYGAIN: Fingerprint<'static> = Fingerprint {
        level: -18.35,
        peak: -6.63,
        hash: "3d8d3d96201516b523e2c458dcfdfd0c73d364558154192252a865122a4252a0",
    };
    pub const CORRECTION: Fingerprint<'static> = Fingerprint {
        level: -22.21,
        peak: -9.60,
        hash: "226ab682ccf9a413f2224571f4d42a528324af97fd91a4e1daade76e7f7723b1",
    };
    pub const CROSSFEED: Fingerprint<'static> = Fingerprint {
        level: -20.91,
        peak: -5.62,
        hash: "3258d53c8ee5b178e433ff0d54f0fdc601e35ea956717a1192741889ebb1edba",
    };
    pub const CROSSFADE: Fingerprint<'static> = Fingerprint {
        level: -18.09,
        peak: -7.55,
        hash: "ba5772c503e0a2a7405c9fe4013a63d315e939fc1c8ec90b9def5b6d27966b82",
    };
    pub const BAND_LIMITED: Fingerprint<'static> = Fingerprint {
        level: -19.29,
        peak: -6.58,
        hash: "31a2296fce7079a551febf441996c6bccc59d01da4fbb06ef45575c3ba6065b5",
    };
    pub const LINEAR: Fingerprint<'static> = Fingerprint {
        level: -19.39,
        peak: -7.58,
        hash: "cdfe2ab3a917e508b710c5467d8f506a8bfd20b5986a9db4a0b52d079b22ac18",
    };
    pub const FASTER: Fingerprint<'static> = Fingerprint {
        level: -20.31,
        peak: -6.70,
        hash: "f49fee8b731dd2887a26a16c0689fd1df80e8ac9d145a665497fe29320dd7967",
    };
    pub const SLOWER: Fingerprint<'static> = Fingerprint {
        level: -18.32,
        peak: -6.55,
        hash: "2c628a74c7af67625dc69d1974fe63cb19bca33e655672f2ae2868c7db614579",
    };
    pub const EVERY_EFFECT: Fingerprint<'static> = Fingerprint {
        level: -33.96,
        peak: -18.84,
        hash: "b247207e51f248ac47da4e8a93a1729ca20f1526fd68bbaa1f18686a95cefc6e",
    };
}

/// A case's sound: blake3 over its samples, and the level (RMS) and peak in dBFS that say what a
/// changed hash changed.
struct Fingerprint<'a> {
    level: f64,
    peak: f64,
    hash: &'a str,
}

/// Wider than the rounding of the two decimals a pinned level is written to.
const LEVEL_TOLERANCE_DB: f64 = 0.01;

impl Fingerprint<'_> {
    /// The levels too, so a hash pasted without them can't leave them stale.
    fn matches(&self, pinned: &Fingerprint<'_>) -> bool {
        self.hash == pinned.hash
            && (self.level - pinned.level).abs() < LEVEL_TOLERANCE_DB
            && (self.peak - pinned.peak).abs() < LEVEL_TOLERANCE_DB
    }
}

/// As a table entry spells it, so a failure's line pastes straight in.
impl fmt::Display for Fingerprint<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "level: {:.2}, peak: {:.2}, hash: \"{}\"", self.level, self.peak, self.hash)
    }
}

/// Past where any case's track ends, so each hash pins its length too.
const SPAN: Duration = Duration::from_secs(2);

/// Mid-track, so both decks carry the signal through the whole overlap.
const CROSSFADE_AT: Duration = Duration::from_millis(400);

/// With the track's gain, carries the signal's peaks past the top of the limiter's knee.
const LIMITER_BOOST_DB: f32 = 12.0;

const CONVERTING_LINEARLY: Device = Device { resampler: Resampler::Linear, ..CONVERTING };

/// The file's rate, so only the speed converts, through the kernel Linux plays by default.
const MATCHING_BAND_LIMITED: Device = Device { rate: FILE_RATE, resampler: Resampler::BandLimited };

struct Case {
    name: &'static str,
    device: Device,
    speed: f64,
    settings: fn(&PlaybackEngine) -> io::Result<()>,
}

const EQUALIZER: Case = Case {
    name: "the equalizer",
    device: MATCHING,
    speed: 1.0,
    settings: |engine| {
        equalizer(engine);
        Ok(())
    },
};

/// `ReplayGain`'s boost with nothing capping it, a plain gain ahead of the limiter. The equalizer's
/// preamp clamps short of the knee's top.
const LIMITER: Case = Case {
    name: "the limiter",
    device: MATCHING,
    speed: 1.0,
    settings: |engine| {
        engine.set_replaygain_enabled(true);
        engine.set_replaygain_mode(RgMode::Track);
        engine.set_replaygain_preamp(LIMITER_BOOST_DB);
        engine.set_replaygain_prevent_clipping(false);
        Ok(())
    },
};

const REPLAYGAIN: Case = Case {
    name: "ReplayGain",
    device: MATCHING,
    speed: 1.0,
    settings: |engine| {
        replaygain(engine);
        Ok(())
    },
};

const CORRECTION: Case =
    Case { name: "the headphone correction", device: MATCHING, speed: 1.0, settings: correction };

const CROSSFEED: Case = Case {
    name: "crossfeed",
    device: MATCHING,
    speed: 1.0,
    settings: |engine| {
        crossfeed(engine);
        Ok(())
    },
};

/// Nothing set: its test makes the transition.
const CROSSFADE: Case =
    Case { name: "a crossfade", device: MATCHING, speed: 1.0, settings: |_| Ok(()) };

const BAND_LIMITED: Case =
    Case { name: "band-limited conversion", device: CONVERTING, speed: 1.0, settings: |_| Ok(()) };

const LINEAR: Case = Case {
    name: "linear conversion",
    device: CONVERTING_LINEARLY,
    speed: 1.0,
    settings: |_| Ok(()),
};

const FASTER_SPEED: Case = Case {
    name: "a faster speed",
    device: MATCHING_BAND_LIMITED,
    speed: FASTER,
    settings: |_| Ok(()),
};

const SLOWER_SPEED: Case = Case {
    name: "a slower speed",
    device: MATCHING_BAND_LIMITED,
    speed: SLOWER,
    settings: |_| Ok(()),
};

const EVERY_EFFECT: Case = Case {
    name: "every effect at once",
    device: CONVERTING,
    speed: FASTER,
    settings: every_effect,
};

/// One case from its start, and what its mixer has played so far.
struct Run {
    name: &'static str,
    engine: Arc<PlaybackEngine>,
    fixture: Fixture,
    pull: MixerPull,
    device: Shape,
    output: Vec<Sample>,
}

impl Run {
    fn start(case: &Case) -> io::Result<Self> {
        let fixture = Fixture::write()?;
        let (engine, pull) = case.device.engine()?;
        (case.settings)(&engine)?;
        engine
            .play_media(&fixture.track, 1.0, case.speed, None, BAKED_GAIN)
            .map_err(io::Error::other)?;
        Ok(Self {
            name: case.name,
            engine,
            fixture,
            pull,
            device: case.device.shape(),
            output: Vec::new(),
        })
    }

    /// Plays on to `until` in whole lockstep steps, so an op issued between two calls lands on the
    /// same output frame every run.
    fn play_to(&mut self, until: Duration) -> io::Result<()> {
        let steps = frames_in(until, self.device.rate).div_ceil(LOCKSTEP_FRAMES as u64);
        let frames = usize::try_from(steps).map_err(io::Error::other)? * LOCKSTEP_FRAMES;
        let samples = frames * usize::from(self.device.channels.get());
        let owed = samples.saturating_sub(self.output.len());
        self.output.extend(pull::pull(&mut self.pull, owed));
        Ok(())
    }

    fn assert_pinned(&self, pinned: &Fingerprint<'_>) {
        let name = self.name;
        assert_eq!(
            self.engine.held_steps(),
            [0; DECK_COUNT],
            "{name}: a deck held, so the output timed the feeder rather than the chain"
        );
        let (level, peak) = level_and_peak(&self.output);
        let hash = hash_of(&self.output).to_hex();
        let heard = Fingerprint { level, peak, hash: hash.as_str() };
        assert!(
            heard.matches(pinned),
            "{name} doesn't match its pinned fingerprint\n heard: {heard}\npinned: {pinned}\nA \
             change meant to alter it pastes what it heard into `pinned` and gives the why in its \
             commit message"
        );
    }
}

fn plays_as_pinned(case: &Case, pinned: &Fingerprint<'_>) -> io::Result<()> {
    tokio::task::block_in_place(|| {
        let mut run = Run::start(case)?;
        run.play_to(SPAN)?;
        run.assert_pinned(pinned);
        Ok(())
    })
}

fn hash_of(output: &[Sample]) -> blake3::Hash {
    let bytes: Vec<u8> = output.iter().flat_map(|sample| sample.to_le_bytes()).collect();
    blake3::hash(&bytes)
}

#[expect(clippy::cast_precision_loss, reason = "a test's sample count is far below 2^52")]
fn level_and_peak(output: &[Sample]) -> (f64, f64) {
    let sum_of_squares: f64 = output.iter().map(|&sample| f64::from(sample).powi(2)).sum();
    let rms = (sum_of_squares / output.len() as f64).sqrt();
    let peak = output.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    (dbfs(rms), dbfs(f64::from(peak)))
}

fn dbfs(linear: f64) -> f64 {
    20.0 * linear.log10()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_equalizer_plays_as_pinned() -> io::Result<()> {
    plays_as_pinned(&EQUALIZER, &pinned::EQUALIZER)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_limiter_plays_as_pinned() -> io::Result<()> {
    plays_as_pinned(&LIMITER, &pinned::LIMITER)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replaygain_plays_as_pinned() -> io::Result<()> {
    plays_as_pinned(&REPLAYGAIN, &pinned::REPLAYGAIN)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_headphone_correction_plays_as_pinned() -> io::Result<()> {
    plays_as_pinned(&CORRECTION, &pinned::CORRECTION)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn crossfeed_plays_as_pinned() -> io::Result<()> {
    plays_as_pinned(&CROSSFEED, &pinned::CROSSFEED)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crossfade_plays_as_pinned() -> io::Result<()> {
    tokio::task::block_in_place(|| {
        let mut run = Run::start(&CROSSFADE)?;
        run.play_to(CROSSFADE_AT)?;
        run.engine
            .begin_crossfade(&run.fixture.track, BAKED_GAIN, CROSSFADE_MS, 1.0, 1.0)
            .map_err(io::Error::other)?;
        run.play_to(SPAN)?;
        run.assert_pinned(&pinned::CROSSFADE);
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn band_limited_conversion_plays_as_pinned() -> io::Result<()> {
    plays_as_pinned(&BAND_LIMITED, &pinned::BAND_LIMITED)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn linear_conversion_plays_as_pinned() -> io::Result<()> {
    plays_as_pinned(&LINEAR, &pinned::LINEAR)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_faster_speed_plays_as_pinned() -> io::Result<()> {
    plays_as_pinned(&FASTER_SPEED, &pinned::FASTER)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slower_speed_plays_as_pinned() -> io::Result<()> {
    plays_as_pinned(&SLOWER_SPEED, &pinned::SLOWER)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_effect_at_once_plays_as_pinned() -> io::Result<()> {
    plays_as_pinned(&EVERY_EFFECT, &pinned::EVERY_EFFECT)
}
