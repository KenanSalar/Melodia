//! Which curve every source plays: the heard device's, or where it has none, the one already
//! playing, which the app then gives that device as its own.

use std::sync::Arc;

use melodia_core::entities::device_map::DeviceMap;
use melodia_core::entities::equalizer::{EqMode, EqSetting};
use melodia_playback::player::playback::equalizer::EqShared;
use melodia_playback::player::playback::filters::shared::{FilterSetWriter, Levelling};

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
        let bands = FilterSetWriter::default();
        let mut control = Self {
            shared: EqShared::new(false, bands.shared()),
            bands,
            curves: DeviceMap::default(),
            playing: EqSetting::default(),
        };
        control.publish();
        control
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

    /// Publishes only a curve that differs, each publish rebuilding every source's bands.
    pub(super) fn select(&mut self, heard: Option<&str>) {
        let Some(setting) = self.curves.for_device(heard) else { return };
        if *setting == self.playing {
            return;
        }
        self.playing = setting.clone();
        self.publish();
    }

    /// The playing mode's set and preamp. Only a parametric curve levels itself; the ten bands are
    /// levelled only beside a correction.
    fn publish(&mut self) {
        match self.playing.mode {
            EqMode::TenBand => {
                self.bands.publish(&self.playing.ten_band.filters(), Levelling::Preamp);
            }
            EqMode::Parametric => {
                self.bands.publish(&self.playing.parametric.filters, Levelling::Automatic);
            }
        }
        self.shared.set_preamp(self.playing.preamp());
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
