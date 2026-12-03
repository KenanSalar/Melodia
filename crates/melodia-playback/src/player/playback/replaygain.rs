//! `ReplayGain` state and gain math, mirroring the equalizer. [`TrackReplayGain`] is baked into
//! each [`EqSource`](super::equalizer::EqSource), so a staged track carries its own gain, and
//! [`ReplayGainShared`] holds the master controls the audio thread polls by generation. Applied
//! before the EQ bands, so the limiter guards a boost, whether or not the EQ is on.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use melodia_core::entities::loudness::GainOrigin;
use melodia_core::entities::track::TrackSummary;

use super::dsp::{AtomicF32, Generation, db_to_linear};

/// Symmetric, unlike the EQ's, being a listener's loudness preference.
pub const RG_MIN_PREAMP_DB: f32 = -15.0;
pub const RG_MAX_PREAMP_DB: f32 = 15.0;

/// Default `ReplayGain` preamp on first launch (unity).
pub const RG_DEFAULT_PREAMP_DB: f32 = 0.0;

/// Default mode name persisted on first launch. Album mode preserves within-album
/// level relationships, which suits gapless full-album listening.
pub const DEFAULT_MODE: &str = "album";

/// A computed linear gain within this much of unity is treated as no gain, so a
/// track with ~0 dB effective `ReplayGain` can still take the bit-identical bypass.
const RG_UNITY_EPSILON: f32 = 1e-4;

#[must_use]
pub fn clamp_rg_preamp(db: f32) -> f32 {
    if db.is_nan() { 0.0 } else { db.clamp(RG_MIN_PREAMP_DB, RG_MAX_PREAMP_DB) }
}

/// No `Off`: [`ReplayGainShared`]'s `enabled` is the one gate, as the EQ's is.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum RgMode {
    /// Every track normalized alone, best for shuffle.
    Track,
    /// Album-relative levels kept, best for listening to whole albums.
    #[default]
    Album,
    /// Album levels while an album plays in order, track levels otherwise ([`PlayOrder`]).
    Automatic,
}

impl RgMode {
    /// Also the chips' order.
    #[must_use]
    pub fn to_u8(self) -> u8 {
        match self {
            RgMode::Track => 0,
            RgMode::Album => 1,
            RgMode::Automatic => 2,
        }
    }

    /// Decode the atomic / chip index; unknown values fall back to `Album`.
    #[must_use]
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => RgMode::Track,
            2 => RgMode::Automatic,
            _ => RgMode::Album,
        }
    }

    /// Parse the persisted settings string; unknown values fall back to `Album`.
    #[must_use]
    pub fn from_settings_str(s: &str) -> Self {
        match s {
            "track" => RgMode::Track,
            "auto" => RgMode::Automatic,
            _ => RgMode::Album,
        }
    }

    /// The lowercase token persisted in `settings.json`.
    #[must_use]
    pub fn as_settings_str(self) -> &'static str {
        match self {
            RgMode::Track => "track",
            RgMode::Album => "album",
            RgMode::Automatic => "auto",
        }
    }

    /// The pair this mode levels a track by, `automatic` being the one Automatic took for it.
    #[must_use]
    pub fn pair(self, automatic: GainPair) -> GainPair {
        match self {
            RgMode::Track => GainPair::Track,
            RgMode::Album => GainPair::Album,
            RgMode::Automatic => automatic,
        }
    }
}

/// Which of a track's two gains, each with its peak, levels it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum GainPair {
    #[default]
    Track,
    Album,
}

/// Gains in dB and peaks linear, 1.0 being full scale, as tagged or measured; all `None` is unity.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct TrackReplayGain {
    pub track_gain: Option<f32>,
    pub track_peak: Option<f32>,
    pub album_gain: Option<f32>,
    pub album_peak: Option<f32>,
    pub origin: GainOrigin,
    /// What Automatic levels by, decided as the track starts whatever the mode, so switching to
    /// it mid-song needs no rebuild.
    pub automatic: GainPair,
}

impl TrackReplayGain {
    #[must_use]
    pub fn new(track: &TrackSummary, automatic: GainPair) -> Self {
        Self {
            track_gain: track.replaygain_track_gain,
            track_peak: track.replaygain_track_peak,
            album_gain: track.replaygain_album_gain,
            album_peak: track.replaygain_album_peak,
            origin: track.replaygain_origin,
            automatic,
        }
    }
}

/// The tracks either side of one in play order, which is all Automatic reads.
pub struct PlayOrder<'a> {
    pub shuffled: bool,
    pub before: Option<&'a TrackSummary>,
    pub after: Option<&'a TrackSummary>,
}

impl PlayOrder<'_> {
    /// Album levels while `track` continues an album run with either neighbour and shuffle is off,
    /// a shuffled album still running forward at about every other step. Either neighbour counts,
    /// so a run's first and last tracks keep them too.
    #[must_use]
    pub fn pair_for(&self, track: &TrackSummary) -> GainPair {
        let in_album_order = !self.shuffled
            && (self.before.is_some_and(|before| continues_run(before, track))
                || self.after.is_some_and(|after| continues_run(track, after)));
        if in_album_order { GainPair::Album } else { GainPair::Track }
    }
}

/// Whether `later` plays on from `earlier` on one album. Tags skip and omit numbers, so only a
/// known step back breaks a run.
fn continues_run(earlier: &TrackSummary, later: &TrackSummary) -> bool {
    earlier.album_id.is_some() && earlier.album_id == later.album_id && !steps_back(earlier, later)
}

/// Track numbers compare only on the same disc, two missing disc numbers counting as one.
fn steps_back(earlier: &TrackSummary, later: &TrackSummary) -> bool {
    if earlier.disc_number == later.disc_number {
        known_lower(earlier.track_number, later.track_number)
    } else {
        known_lower(earlier.disc_number, later.disc_number)
    }
}

fn known_lower(earlier: Option<i32>, later: Option<i32>) -> bool {
    matches!((earlier, later), (Some(earlier), Some(later)) if later < earlier)
}

/// The master controls a gain is computed under, read together at a rebuild.
#[derive(Copy, Clone, Debug)]
pub struct RgControls {
    pub mode: RgMode,
    pub preamp_db: f32,
    pub prevent_clipping: bool,
    /// Whether a measured gain levels its track, the Measure untagged tracks switch.
    pub measured: bool,
}

/// Unity with no gain data, so an untagged track plays unchanged, as does a measured one while
/// measuring is off.
#[must_use]
pub fn compute_linear_gain(baked: TrackReplayGain, controls: RgControls) -> f32 {
    if baked.origin == GainOrigin::Measured && !controls.measured {
        return 1.0;
    }

    let track = baked.track_gain.map(|gain| (gain, baked.track_peak));
    let album = baked.album_gain.map(|gain| (gain, baked.album_peak));
    // The other pair where the chosen one's gain is absent, so the peak always matches the gain.
    let pair = match controls.mode.pair(baked.automatic) {
        GainPair::Album => album.or(track),
        GainPair::Track => track.or(album),
    };

    let Some((gain_db, peak)) = pair else {
        return 1.0;
    };

    let mut lin = db_to_linear(gain_db + controls.preamp_db);

    // Only with a known peak; otherwise the downstream limiter is the safety net.
    if controls.prevent_clipping
        && let Some(p) = peak
        && p > 0.0
    {
        lin = lin.min(1.0 / p);
    }

    lin
}

/// Whether a computed linear gain is close enough to unity to skip processing.
#[must_use]
pub fn is_unity_gain(lin: f32) -> bool {
    (lin - 1.0).abs() < RG_UNITY_EPSILON
}

/// The master state, on [`EqShared`](super::equalizer::EqShared)'s generation-poll pattern.
pub struct ReplayGainShared {
    enabled: AtomicBool,
    mode: AtomicU8,
    preamp: AtomicF32,
    prevent_clipping: AtomicBool,
    measured: AtomicBool,
    generation: Generation,
}

impl ReplayGainShared {
    /// Inert until `AppState::init` applies the persisted values.
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            enabled: AtomicBool::new(false),
            mode: AtomicU8::new(RgMode::Album.to_u8()),
            preamp: AtomicF32::new(RG_DEFAULT_PREAMP_DB),
            prevent_clipping: AtomicBool::new(true),
            measured: AtomicBool::new(false),
            generation: Generation::new(),
        })
    }

    fn bump(&self) {
        self.generation.bump();
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
        self.bump();
    }

    pub fn set_mode(&self, mode: RgMode) {
        self.mode.store(mode.to_u8(), Ordering::Relaxed);
        self.bump();
    }

    pub fn set_preamp(&self, db: f32) {
        self.preamp.store(clamp_rg_preamp(db));
        self.bump();
    }

    pub fn set_prevent_clipping(&self, on: bool) {
        self.prevent_clipping.store(on, Ordering::Relaxed);
        self.bump();
    }

    pub fn set_measured(&self, on: bool) {
        self.measured.store(on, Ordering::Relaxed);
        self.bump();
    }

    #[must_use]
    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Whether measured gains are heard: `ReplayGain` and measuring both on.
    #[must_use]
    pub fn levels_measured(&self) -> bool {
        self.enabled() && self.measured.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn controls(&self) -> RgControls {
        RgControls {
            mode: RgMode::from_u8(self.mode.load(Ordering::Relaxed)),
            preamp_db: self.preamp.load(),
            prevent_clipping: self.prevent_clipping.load(Ordering::Relaxed),
            measured: self.measured.load(Ordering::Relaxed),
        }
    }

    #[must_use]
    pub(crate) fn generation(&self) -> u64 {
        self.generation.get()
    }
}

#[cfg(test)]
#[path = "tests/replaygain_tests.rs"]
mod tests;
