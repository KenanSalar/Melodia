//! The seeded signal the effect suites play, and a device-free engine deep enough to hold it whole.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use melodia_audio::player::source::audio::{Shape, frames_in};
use melodia_core::entities::track::TrackAudio;
use melodia_engine::player::engine::backend::PlaybackEngine;
use melodia_engine::player::engine::fixtures::whole_file;
use melodia_playback::player::playback::decks::DECK_COUNT;
use melodia_playback::player::playback::output::convert::Resampler;
use melodia_playback::player::playback::output::mixer::{self, MixerPull};

use crate::common::shape;
use crate::wav::write_wav;

const CHANNELS: u16 = 2;
pub const FILE_RATE: u32 = 44_100;
pub const FIXTURE: Duration = Duration::from_secs(1);

/// Deeper than the fixture, so it decodes whole before it mounts and no deck holds.
const DECODE_AHEAD: Duration = FIXTURE.saturating_add(Duration::from_secs(1));

/// Each channel's two sawtooth periods in frames, primes so neither channel repeats the other.
const SAW_PERIODS: [[i64; 2]; 2] = [[101, 449], [167, 733]];
const SAW_PEAK: i64 = 6_000;
const NOISE_SEED: i32 = 0x2545_F491;

#[derive(Clone, Copy)]
pub struct Device {
    pub rate: u32,
    pub resampler: Resampler,
}

/// The file's rate, so nothing converts.
pub const MATCHING: Device = Device { rate: FILE_RATE, resampler: Resampler::Linear };

/// Above the file's rate through the band-limited kernel, as Linux plays by default.
pub const CONVERTING: Device = Device { rate: 48_000, resampler: Resampler::BandLimited };

impl Device {
    pub fn shape(self) -> Shape {
        shape(CHANNELS, self.rate)
    }

    /// An engine playing into this device, and the mixer half that stands in for its callback.
    pub fn engine(self) -> io::Result<(Arc<PlaybackEngine>, MixerPull)> {
        let (mixer, pull) = mixer::pair(DECK_COUNT, self.shape());
        let engine = PlaybackEngine::new(&mixer, tokio::runtime::Handle::current(), DECODE_AHEAD)
            .map(Arc::new)
            .map_err(io::Error::other)?;
        engine.set_resampler(self.resampler);
        Ok((engine, pull))
    }
}

/// The signal written to a temporary WAV, deleted with this.
pub struct Fixture {
    pub track: TrackAudio,
    _dir: tempfile::TempDir,
}

impl Fixture {
    pub fn write() -> io::Result<Self> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("signal.wav");
        write_signal(&path)?;
        Ok(Self { track: whole_file(&path.to_string_lossy()), _dir: dir })
    }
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
