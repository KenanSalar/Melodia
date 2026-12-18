//! Which curve every source plays: the heard device's, or where it has none, the one already
//! playing, which the app then gives that device as its own.

use std::borrow::Cow;
use std::sync::Arc;

use tunebirch_core::entities::device_map::DeviceMap;
use tunebirch_core::entities::equalizer::{EqMode, EqSetting};
use tunebirch_core::entities::parametric::FilterSet;
use tunebirch_playback::player::playback::equalizer::EqShared;
use tunebirch_playback::player::playback::filters::shared::{FilterSetWriter, Levelling};

use super::PlaybackEngine;

pub(super) struct EqControl {
    shared: Arc<EqShared>,
    bands: FilterSetWriter,
    curves: DeviceMap<EqSetting>,
    /// What `shared` and `bands` hold.
    playing: EqSetting,
}

/// Publishes the flat bands at once, so every source reads a set of ten from its first sample and
/// a drag retunes them in place.
impl Default for EqControl {
    fn default() -> Self {
        let playing = EqSetting::default();
        let mut bands = FilterSetWriter::default();
        let (set, levelling) = playing_bands(&playing);
        bands.publish(&set, levelling);
        Self {
            shared: EqShared::new(false, bands.shared()),
            bands,
            curves: DeviceMap::default(),
            playing,
        }
    }
}

impl EqControl {
    pub(super) fn shared(&self) -> Arc<EqShared> {
        Arc::clone(&self.shared)
    }

    pub(super) fn playing(&self) -> EqSetting {
        self.playing.clone()
    }

    pub(super) fn set_curves(&mut self, curves: DeviceMap<EqSetting>, heard: Option<&str>) {
        self.curves = curves;
        self.select(heard);
    }

    /// Publishes the bands only where the set they play differs: each publish rebuilds every
    /// source's bands, and a parametric set crossfades even into itself. A preamp alone moves
    /// through `shared`.
    pub(super) fn select(&mut self, heard: Option<&str>) {
        let Some(setting) = self.curves.for_device(heard) else { return };
        if *setting == self.playing {
            return;
        }
        let bands = playing_bands(setting);
        if bands != playing_bands(&self.playing) {
            let (set, levelling) = bands;
            self.bands.publish(&set, levelling);
        }
        self.shared.set_preamp(setting.preamp());
        self.playing = setting.clone();
    }
}

/// The set the playing mode plays. Only a parametric curve levels itself; the ten bands are
/// levelled only beside a correction.
fn playing_bands(setting: &EqSetting) -> (Cow<'_, FilterSet>, Levelling) {
    match setting.mode {
        EqMode::TenBand => (Cow::Owned(setting.ten_band.filters()), Levelling::Preamp),
        EqMode::Parametric => (Cow::Borrowed(&setting.parametric.filters), Levelling::Automatic),
    }
}

impl PlaybackEngine {
    /// Every device's curve; a change to the heard device's is heard at once.
    pub fn set_eq_curves(&self, curves: DeviceMap<EqSetting>) {
        self.device_settings.lock().set_eq_curves(curves);
    }

    /// The heard device's curve, or for one with none yet, the curve it is heard with.
    pub fn playing_eq(&self) -> EqSetting {
        self.device_settings.lock().playing_eq()
    }
}

#[cfg(test)]
#[path = "tests/equalizer_tests.rs"]
mod tests;
