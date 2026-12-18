//! Where a file's music starts and ends, the quiet either side counting as silence whether or not
//! it is zero. Decoded through [`FileDecoder::open_track`], the decoder a deck plays from, so a
//! time found here is on the deck's clock.

use std::time::Duration;

use tunebirch_core::entities::loudness::REPLAYGAIN_REFERENCE_LUFS;
use tunebirch_core::entities::track::TrackAudio;
use tunebirch_core::error::describe;

use crate::loudness::Stopped;
use crate::player::source::audio::{
    AudioSource, Sample, SampleRate, frames_in, frames_to_duration,
};
use crate::player::source::decode::Ended;
use crate::player::source::file_decode::FileDecoder;

/// What one level is taken over, and so how closely the music's edge is placed: a block straddling
/// it counts as music, leaving up to a block of silence in.
const BLOCK: Duration = Duration::from_millis(100);

/// Under this a block is silence on any master, so hiss and room tone don't read as music.
const ABSOLUTE_FLOOR_DBFS: f64 = -55.0;

/// How far under a quiet track's own loudness its floor sinks, so its pianissimo stays music.
const RELATIVE_FLOOR_DB: f64 = 42.0;

/// The shortest quiet stretch at either end worth acting on: a song that simply starts or ends
/// crossfades as it would unscanned.
const MIN_SILENCE: Duration = Duration::from_millis(500);

/// How much of a track's end, or its start, a scan decodes. A span quiet throughout is left alone:
/// the music's edge lies further in, and a guess could cut a quiet passage.
const SCAN_SPAN: Duration = Duration::from_secs(30);

/// The level a block has to rise above to be music, held as a mean square so no block takes a
/// logarithm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Floor {
    mean_square: f64,
}

impl Floor {
    /// The lower of the absolute floor and one [`RELATIVE_FLOOR_DB`] under the loudness the track's
    /// `ReplayGain` gain states, so a quiet recording keeps its quietest music.
    #[must_use]
    pub fn for_track(track_gain_db: Option<f32>) -> Self {
        let floor_db = track_gain_db.map_or(ABSOLUTE_FLOOR_DBFS, |gain| {
            let loudness = REPLAYGAIN_REFERENCE_LUFS - f64::from(gain);
            ABSOLUTE_FLOOR_DBFS.min(loudness - RELATIVE_FLOOR_DB)
        });
        Self { mean_square: 10_f64.powf(floor_db / 10.0) }
    }

    /// Whether any channel of `block` rises above the floor, each measured on its own: a mono mix
    /// would cancel antiphase content and read it as silence.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a block holds a tenth of a second of frames, far inside f64's exact-integer range"
    )]
    fn hears(self, block: &[Sample], channels: usize) -> bool {
        let frames = (block.len() / channels) as f64;
        (0..channels).any(|channel| {
            let energy: f64 = block
                .iter()
                .skip(channel)
                .step_by(channels)
                .map(|&sample| f64::from(sample) * f64::from(sample))
                .sum();
            energy / frames > self.mean_square
        })
    }
}

/// Where `track`'s music ends: the end of its last block above `floor`, where at least
/// [`MIN_SILENCE`] follows it inside the last [`SCAN_SPAN`]. `None` otherwise, or where the file
/// won't open, state a length or read to its end. `stop` is asked between blocks.
pub fn music_end(
    track: &TrackAudio,
    floor: Floor,
    stop: impl Fn() -> bool,
) -> Result<Option<Duration>, Stopped> {
    let Some((decoder, from)) = open_at_tail(track) else {
        return Ok(None);
    };
    let mut blocks = Blocks::new(decoder, floor);
    let mut music_until = None;
    while let Some(block) = blocks.next_block(&stop)? {
        if block == Block::Music {
            music_until = Some(blocks.frames_read);
        }
    }

    // A read cut short says nothing about where the file ends.
    if blocks.decoder.ended() != Some(Ended::Finished) {
        return Ok(None);
    }
    let Some(music_until) = music_until else {
        return Ok(None);
    };
    let rate = blocks.rate;
    if frames_to_duration(blocks.frames_read - music_until, rate) < MIN_SILENCE {
        return Ok(None);
    }
    Ok(Some(frames_to_duration(frames_in(from, rate) + music_until, rate)))
}

/// Where `track`'s music starts: the start of its first block above `floor`, where at least
/// [`MIN_SILENCE`] precedes it inside the first [`SCAN_SPAN`]. `None` otherwise, or where the file
/// won't open or ends first. `stop` is asked between blocks.
pub fn music_start(
    track: &TrackAudio,
    floor: Floor,
    stop: impl Fn() -> bool,
) -> Result<Option<Duration>, Stopped> {
    let Some(decoder) = open(track) else {
        return Ok(None);
    };
    let mut blocks = Blocks::new(decoder, floor);
    let span = frames_in(SCAN_SPAN, blocks.rate);
    let mut quiet = 0;
    while quiet < span {
        match blocks.next_block(&stop)? {
            None => return Ok(None),
            Some(Block::Quiet) => quiet = blocks.frames_read,
            Some(Block::Music) => {
                let lead = frames_to_duration(quiet, blocks.rate);
                return Ok((lead >= MIN_SILENCE).then_some(lead));
            }
        }
    }
    Ok(None)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    Music,
    Quiet,
}

/// A decoder read a [`BLOCK`] at a time and judged against a floor.
struct Blocks {
    decoder: FileDecoder,
    floor: Floor,
    rate: SampleRate,
    channels: usize,
    block_frames: usize,
    block: Vec<Sample>,
    /// Through the last block handed out.
    frames_read: u64,
}

impl Blocks {
    fn new(decoder: FileDecoder, floor: Floor) -> Self {
        let rate = decoder.sample_rate();
        let channels = usize::from(decoder.channels().get());
        let block_frames = usize::try_from(frames_in(BLOCK, rate)).unwrap_or(usize::MAX);
        let block = Vec::with_capacity(block_frames.saturating_mul(channels));
        Self { decoder, floor, rate, channels, block_frames, block, frames_read: 0 }
    }

    /// `None` once the decoder has ended.
    fn next_block(&mut self, stop: &impl Fn() -> bool) -> Result<Option<Block>, Stopped> {
        if stop() {
            return Err(Stopped);
        }
        self.decoder.fill_block(&mut self.block, self.block_frames);
        if self.block.is_empty() {
            return Ok(None);
        }
        self.frames_read += (self.block.len() / self.channels) as u64;
        let heard = self.floor.hears(&self.block, self.channels);
        Ok(Some(if heard { Block::Music } else { Block::Quiet }))
    }
}

fn open(track: &TrackAudio) -> Option<FileDecoder> {
    FileDecoder::open_track(track)
        .inspect_err(|e| log::debug!("No silence scan of {track}: {}", describe(e)))
        .ok()
}

/// `track` opened and standing [`SCAN_SPAN`] short of its stated end, and where that is.
fn open_at_tail(track: &TrackAudio) -> Option<(FileDecoder, Duration)> {
    let mut decoder = open(track)?;
    let from = decoder.total_duration()?.saturating_sub(SCAN_SPAN);
    if !from.is_zero() {
        decoder
            .try_seek(from)
            .inspect_err(|e| log::debug!("No silence scan of {track}: {}", describe(e)))
            .ok()?;
    }
    Some((decoder, from))
}

#[cfg(test)]
#[path = "tests/silence_tests.rs"]
mod tests;
