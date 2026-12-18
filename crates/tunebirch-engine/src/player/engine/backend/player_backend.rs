//! The seam a test stands a mock in at: every transport op the action layer issues and nothing
//! else, so `execute_actions` runs against `MockBackend` with no audio device.

use tunebirch_core::entities::track::TrackAudio;
use tunebirch_core::error::AppError;

use super::PlaybackEngine;
use tunebirch_playback::player::playback::replaygain::TrackReplayGain;

/// What a deck needs to start a track.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackStart {
    pub audio: TrackAudio,
    pub replaygain: TrackReplayGain,
    pub volume: f64,
    pub speed: f64,
    /// `None` is from the top.
    pub start_position_ms: Option<u64>,
}

pub trait PlayerBackend: Send + Sync {
    fn play_media(&self, track: &TrackStart) -> Result<(), AppError>;
    fn begin_crossfade(&self, track: &TrackStart, fade_ms: u64) -> Result<(), AppError>;
    fn resume(&self);
    /// `0` pauses at once, so the action layer needs no bare `pause()`.
    fn pause_with_fade(&self, fade_ms: u64);
    fn stop(&self);
    /// `0` stops at once.
    fn stop_with_fade(&self, fade_ms: u64);
    fn seek(&self, audio: &TrackAudio, position_ms: u64, baked_rg: TrackReplayGain);
    fn set_volume(&self, volume: f64);
    fn set_speed(&self, speed: f64);
    /// Fails where nothing is staged under `generation`, which is how a superseded station is
    /// refused rather than played late.
    fn play_stream(&self, generation: u64, volume: f64) -> Result<(), AppError>;
}

impl PlayerBackend for PlaybackEngine {
    fn play_media(&self, track: &TrackStart) -> Result<(), AppError> {
        self.play_media(track)
    }
    fn begin_crossfade(&self, track: &TrackStart, fade_ms: u64) -> Result<(), AppError> {
        self.begin_crossfade(track, fade_ms)
    }
    fn resume(&self) {
        self.resume();
    }
    fn pause_with_fade(&self, fade_ms: u64) {
        self.pause_with_fade(fade_ms);
    }
    fn stop(&self) {
        self.stop();
    }
    fn stop_with_fade(&self, fade_ms: u64) {
        self.stop_with_fade(fade_ms);
    }
    fn seek(&self, audio: &TrackAudio, position_ms: u64, baked_rg: TrackReplayGain) {
        self.seek(audio, position_ms, baked_rg);
    }
    fn set_volume(&self, volume: f64) {
        self.set_volume(volume);
    }
    fn set_speed(&self, speed: f64) {
        self.set_speed(speed);
    }
    fn play_stream(&self, generation: u64, volume: f64) -> Result<(), AppError> {
        self.play_stream(generation, volume)
    }
}
