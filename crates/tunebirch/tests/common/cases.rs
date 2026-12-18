//! The cases the fingerprint suite pins and the `playback_cost` example measures, so a cost is
//! reported for the settings whose sound is pinned.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use tunebirch_core::entities::device_map::DeviceMap;
use tunebirch_core::entities::equalizer::{BAND_Q, EqMode, EqSetting, ParametricCurve};
use tunebirch_core::entities::parametric::{
    FilterKind, FilterSet, MAX_PARAMETRIC_FILTERS, ParametricFilter,
};
use tunebirch_engine::player::engine::backend::PlaybackEngine;
use tunebirch_playback::player::playback::output::convert::Resampler;
use tunebirch_playback::player::playback::output::mixer::MixerPull;
use tunebirch_playback::player::playback::replaygain::RgMode;

use crate::device::{CONVERTING, Device, MATCHING};
use crate::effects::{
    FASTER, SLOWER, correction, crossfeed, equalizer, every_effect, replaygain, system_default,
};

pub struct Case {
    pub name: &'static str,
    pub device: Device,
    pub speed: f64,
    pub settings: fn(&PlaybackEngine) -> io::Result<()>,
}

impl Case {
    /// [`Device::engine`] with this case's settings applied.
    pub fn engine(&self, decode_ahead: Duration) -> io::Result<(Arc<PlaybackEngine>, MixerPull)> {
        let (engine, pull) = self.device.engine(decode_ahead)?;
        (self.settings)(&engine)?;
        Ok((engine, pull))
    }
}

/// With the track's gain, carries the signal's peaks past the top of the limiter's knee.
const LIMITER_BOOST_DB: f32 = 12.0;

const CONVERTING_LINEARLY: Device = Device { resampler: Resampler::Linear, ..CONVERTING };

/// The signal's rate, so only the speed converts, through the kernel Linux plays by default.
const MATCHING_BAND_LIMITED: Device = Device { resampler: Resampler::BandLimited, ..MATCHING };

pub const EQUALIZER: Case = Case {
    name: "the equalizer",
    device: MATCHING,
    speed: 1.0,
    settings: |engine| {
        equalizer(engine);
        Ok(())
    },
};

/// A curve as long as a set holds, so every slot runs, levelling itself with no correction beside
/// it.
pub const PARAMETRIC: Case = Case {
    name: "a parametric curve",
    device: MATCHING,
    speed: 1.0,
    settings: |engine| {
        engine.set_eq_enabled(true);
        engine.set_eq_curves(parametric_curves(|_| {})?);
        Ok(())
    },
};

/// [`PARAMETRIC`]'s curve as `edit` leaves it: peaks spread over the audible range, alternately up
/// and down.
pub fn parametric_curves(edit: impl FnOnce(&mut EqSetting)) -> io::Result<DeviceMap<EqSetting>> {
    let bands = (0_i32..).take(MAX_PARAMETRIC_FILTERS).map(|step| ParametricFilter {
        kind: FilterKind::Peaking,
        freq_hz: 30.0 * 1.4_f64.powi(step),
        gain_db: if step % 2 == 0 { 3.0 } else { -2.0 },
        q: BAND_Q,
    });
    let filters = FilterSet::try_from(bands.collect::<Vec<_>>()).map_err(io::Error::other)?;
    let mut setting = EqSetting {
        mode: EqMode::Parametric,
        parametric: ParametricCurve { filters, preamp: 0.0 },
        ..EqSetting::default()
    };
    edit(&mut setting);
    Ok(system_default(setting))
}

/// `ReplayGain`'s boost with nothing capping it, a plain gain ahead of the limiter. The equalizer's
/// preamp clamps short of the knee's top.
pub const LIMITER: Case = Case {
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

pub const REPLAYGAIN: Case = Case {
    name: "ReplayGain",
    device: MATCHING,
    speed: 1.0,
    settings: |engine| {
        replaygain(engine);
        Ok(())
    },
};

pub const CORRECTION: Case =
    Case { name: "the headphone correction", device: MATCHING, speed: 1.0, settings: correction };

pub const CROSSFEED: Case = Case {
    name: "crossfeed",
    device: MATCHING,
    speed: 1.0,
    settings: |engine| {
        crossfeed(engine);
        Ok(())
    },
};

pub const BAND_LIMITED: Case =
    Case { name: "band-limited conversion", device: CONVERTING, speed: 1.0, settings: |_| Ok(()) };

pub const LINEAR: Case = Case {
    name: "linear conversion",
    device: CONVERTING_LINEARLY,
    speed: 1.0,
    settings: |_| Ok(()),
};

pub const FASTER_SPEED: Case = Case {
    name: "a faster speed",
    device: MATCHING_BAND_LIMITED,
    speed: FASTER,
    settings: |_| Ok(()),
};

pub const SLOWER_SPEED: Case = Case {
    name: "a slower speed",
    device: MATCHING_BAND_LIMITED,
    speed: SLOWER,
    settings: |_| Ok(()),
};

pub const EVERY_EFFECT: Case = Case {
    name: "every effect at once",
    device: CONVERTING,
    speed: FASTER,
    settings: every_effect,
};
