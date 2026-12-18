//! The seeded signal the effect suites play, and a decode-ahead deep enough to hold it whole.

use std::io;
use std::path::Path;
use std::time::Duration;

use tunebirch_audio::player::source::audio::frames_in;
use tunebirch_core::entities::track::TrackAudio;
use tunebirch_engine::player::engine::fixtures::whole_file;

use crate::device::MATCHING;
use crate::wav::write_wav;

pub const FIXTURE: Duration = Duration::from_secs(1);

/// Deeper than the fixture, so it decodes whole before it mounts and no deck holds.
pub const DECODE_AHEAD: Duration = FIXTURE.saturating_add(Duration::from_secs(1));

/// Each channel's two sawtooth periods in frames, primes so neither channel repeats the other.
const SAW_PERIODS: [[i64; 2]; 2] = [[101, 449], [167, 733]];
const SAW_PEAK: i64 = 6_000;
const NOISE_SEED: i32 = 0x2545_F491;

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
    let shape = MATCHING.shape();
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
