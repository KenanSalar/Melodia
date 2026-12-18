//! The device a case plays into: a bare mixer the caller pulls, standing in for the card.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use tunebirch_audio::player::source::audio::Shape;
use tunebirch_engine::player::engine::backend::PlaybackEngine;
use tunebirch_playback::player::playback::decks::DECK_COUNT;
use tunebirch_playback::player::playback::output::convert::Resampler;
use tunebirch_playback::player::playback::output::mixer::{self, MixerPull};

use crate::common::shape;

const CHANNELS: u16 = 2;

#[derive(Clone, Copy)]
pub struct Device {
    pub rate: u32,
    pub resampler: Resampler,
}

/// The signal's rate, so nothing converts.
pub const MATCHING: Device = Device { rate: 44_100, resampler: Resampler::Linear };

/// Above the signal's rate through the band-limited kernel, as Linux plays by default.
pub const CONVERTING: Device = Device { rate: 48_000, resampler: Resampler::BandLimited };

impl Device {
    pub fn shape(self) -> Shape {
        shape(CHANNELS, self.rate)
    }

    /// An engine playing into this device, and the mixer half that stands in for its callback.
    pub fn engine(self, decode_ahead: Duration) -> io::Result<(Arc<PlaybackEngine>, MixerPull)> {
        let (mixer, pull) = mixer::pair(DECK_COUNT, self.shape());
        let engine = PlaybackEngine::new(&mixer, tokio::runtime::Handle::current(), decode_ahead)
            .map(Arc::new)
            .map_err(io::Error::other)?;
        engine.set_resampler(self.resampler);
        Ok((engine, pull))
    }
}
