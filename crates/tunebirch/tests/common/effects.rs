//! How each effect is set on a device-free engine.
//!
//! Each setting on its own keeps the signal under the limiter's knee, so a fingerprint case that
//! engages one stage pins that stage alone.

use std::io;

use tunebirch_core::entities::correction::{Correction, CorrectionOrigin};
use tunebirch_core::entities::crossfeed::{CrossfeedSetting, CrossfeedStrength};
use tunebirch_core::entities::device_map::DeviceMap;
use tunebirch_core::entities::equalizer::{CUSTOM_PRESET, EqSetting, NUM_BANDS, TenBandCurve};
use tunebirch_core::entities::loudness::GainOrigin;
use tunebirch_core::entities::parametric::{FilterKind, FilterSet, ParametricFilter};
use tunebirch_engine::player::engine::backend::PlaybackEngine;
use tunebirch_playback::player::playback::replaygain::{GainPair, RgMode, TrackReplayGain};

pub const FASTER: f64 = 1.25;
pub const SLOWER: f64 = 0.8;

const EQ_GAINS: [f32; NUM_BANDS] = [5.0, 3.0, 1.5, -1.0, -2.0, 1.0, 2.0, -1.5, 3.0, 6.0];
const EQ_PREAMP_DB: f32 = -6.0;

/// Track and album gains apart, so a mode change moves the level. The track peak overstates the
/// signal's, so clipping prevention binds.
pub const BAKED_GAIN: TrackReplayGain = TrackReplayGain {
    track_gain: Some(-1.0),
    track_peak: Some(0.9),
    album_gain: Some(2.0),
    album_peak: Some(0.5),
    origin: GainOrigin::Tagged,
    automatic: GainPair::Track,
};
const RG_PREAMP_DB: f32 = 4.0;

const CORRECTION: [ParametricFilter; 2] = [
    ParametricFilter { kind: FilterKind::LowShelf, freq_hz: 105.0, gain_db: 4.0, q: 0.7 },
    ParametricFilter { kind: FilterKind::Peaking, freq_hz: 3_000.0, gain_db: -3.5, q: 1.4 },
];

/// The effects a listener chooses, all at once; the device and the speed are the caller's.
pub fn every_effect(engine: &PlaybackEngine) -> io::Result<()> {
    equalizer(engine);
    replaygain(engine);
    correction(engine)?;
    crossfeed(engine);
    Ok(())
}

pub fn equalizer(engine: &PlaybackEngine) {
    engine.set_eq_enabled(true);
    engine.set_eq_curves(eq_curves(|_| {}));
}

/// [`equalizer`]'s curve as `edit` leaves it, for System default.
pub fn eq_curves(edit: impl FnOnce(&mut TenBandCurve)) -> DeviceMap<EqSetting> {
    let mut curve =
        TenBandCurve { gains: EQ_GAINS, preset: CUSTOM_PRESET.to_owned(), preamp: EQ_PREAMP_DB };
    edit(&mut curve);
    system_default(EqSetting::from(curve))
}

pub fn replaygain(engine: &PlaybackEngine) {
    engine.set_replaygain_enabled(true);
    engine.set_replaygain_mode(RgMode::Track);
    engine.set_replaygain_preamp(RG_PREAMP_DB);
    engine.set_replaygain_prevent_clipping(true);
}

pub fn correction(engine: &PlaybackEngine) -> io::Result<()> {
    engine.set_corrections(corrections(&CORRECTION)?);
    engine.set_correction_enabled(true);
    Ok(())
}

pub fn crossfeed(engine: &PlaybackEngine) {
    engine.set_crossfeed(crossfeed_at(CrossfeedStrength::default()));
}

pub fn corrections(filters: &[ParametricFilter]) -> io::Result<DeviceMap<Correction>> {
    let filters = FilterSet::try_from(filters.to_vec()).map_err(io::Error::other)?;
    Ok(system_default(Correction { origin: CorrectionOrigin::Paste, device_name: None, filters }))
}

pub fn crossfeed_at(strength: CrossfeedStrength) -> DeviceMap<CrossfeedSetting> {
    system_default(CrossfeedSetting { enabled: true, strength })
}

/// System default's entry alone, the one a device-free engine plays.
pub fn system_default<T>(value: T) -> DeviceMap<T> {
    let mut map = DeviceMap::default();
    map.insert(None, value);
    map
}
