//! The device the engine plays through, and the settings each device keeps, so one aim moves
//! every one of them to that device's.

use std::sync::Arc;

use tunebirch_core::entities::correction::Correction;
use tunebirch_core::entities::crossfeed::CrossfeedSetting;
use tunebirch_core::entities::device_map::DeviceMap;
use tunebirch_core::entities::equalizer::EqSetting;
use tunebirch_playback::player::playback::crossfeed::CrossfeedShared;
use tunebirch_playback::player::playback::equalizer::EqShared;
use tunebirch_playback::player::playback::filters::shared::FilterSetShared;

use super::PlaybackEngine;
use super::correction::CorrectionControl;
use super::crossfeed::CrossfeedControl;
use super::equalizer::EqControl;

#[derive(Default)]
pub(super) struct DeviceSettings {
    /// `None` is System default.
    heard: Option<String>,
    correction: CorrectionControl,
    crossfeed: CrossfeedControl,
    equalizer: EqControl,
}

impl DeviceSettings {
    pub(super) fn eq_shared(&self) -> Arc<EqShared> {
        self.equalizer.shared()
    }

    pub(super) fn correction_shared(&self) -> Arc<FilterSetShared> {
        self.correction.shared()
    }

    pub(super) fn crossfeed_shared(&self) -> Arc<CrossfeedShared> {
        self.crossfeed.shared()
    }

    pub(super) fn aim(&mut self, device: Option<&str>) {
        self.heard = device.map(str::to_owned);
        self.correction.select(device);
        self.crossfeed.select(device);
        self.equalizer.select(device);
    }

    pub(super) fn correction_engaged(&self) -> bool {
        self.correction.engaged()
    }

    pub(super) fn crossfeed_enabled(&self) -> bool {
        self.crossfeed.enabled(self.heard.as_deref())
    }

    pub(super) fn playing_eq(&self) -> EqSetting {
        self.equalizer.playing()
    }

    pub(super) fn set_eq_curves(&mut self, curves: DeviceMap<EqSetting>) {
        self.equalizer.set_curves(curves, self.heard.as_deref());
    }

    pub(super) fn set_crossfeed(&mut self, settings: DeviceMap<CrossfeedSetting>) {
        self.crossfeed.set_settings(settings, self.heard.as_deref());
    }

    pub(super) fn set_corrections(&mut self, corrections: DeviceMap<Correction>) {
        self.correction.set_corrections(corrections, self.heard.as_deref());
    }

    pub(super) fn set_correction_enabled(&mut self, enabled: bool) {
        self.correction.set_enabled(enabled, self.heard.as_deref());
    }
}

impl PlaybackEngine {
    /// The device whose settings play, `None` naming System default; it moves once a reopen has
    /// returned.
    pub fn heard_device(&self) -> Option<String> {
        self.device_settings.lock().heard.clone()
    }
}
