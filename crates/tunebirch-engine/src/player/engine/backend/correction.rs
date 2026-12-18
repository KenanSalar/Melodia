//! Which headphone correction every source plays: the heard device's, while the switch is on.

use std::sync::Arc;

use tunebirch_core::entities::correction::Correction;
use tunebirch_core::entities::device_map::DeviceMap;
use tunebirch_core::entities::parametric::FilterSet;
use tunebirch_playback::player::playback::filters::shared::{
    FilterSetShared, FilterSetWriter, Levelling,
};

use super::PlaybackEngine;

#[derive(Default)]
pub(super) struct CorrectionControl {
    writer: FilterSetWriter,
    corrections: DeviceMap<Correction>,
    enabled: bool,
    /// `None` while the writer's set is empty.
    published: Option<FilterSet>,
}

impl CorrectionControl {
    pub(super) fn shared(&self) -> Arc<FilterSetShared> {
        self.writer.shared()
    }

    /// Whether a set plays: the switch on and a correction set for the heard device.
    pub(super) fn engaged(&self) -> bool {
        self.published.is_some()
    }

    pub(super) fn set_corrections(
        &mut self,
        corrections: DeviceMap<Correction>,
        heard: Option<&str>,
    ) {
        self.corrections = corrections;
        self.select(heard);
    }

    pub(super) fn set_enabled(&mut self, enabled: bool, heard: Option<&str>) {
        self.enabled = enabled;
        self.select(heard);
    }

    /// Publishes only a change: the same set again would still crossfade, into a bank starting
    /// from rest. A correction with no filters plays as none, so it isn't reported engaged.
    pub(super) fn select(&mut self, heard: Option<&str>) {
        let wanted = if self.enabled {
            self.corrections
                .for_device(heard)
                .map(|correction| &correction.filters)
                .filter(|filters| !filters.filters().is_empty())
        } else {
            None
        };
        if wanted == self.published.as_ref() {
            return;
        }
        match wanted {
            Some(filters) => self.writer.publish(filters, Levelling::Automatic),
            None => self.writer.clear(),
        }
        self.published = wanted.cloned();
    }
}

impl PlaybackEngine {
    /// Every device's correction; a change to the heard device's swaps in through a short ramp.
    pub fn set_corrections(&self, corrections: DeviceMap<Correction>) {
        self.device_settings.lock().set_corrections(corrections);
    }

    /// Off plays every source uncorrected and keeps each device's correction.
    pub fn set_correction_enabled(&self, enabled: bool) {
        self.device_settings.lock().set_correction_enabled(enabled);
    }
}

#[cfg(test)]
#[path = "tests/correction_tests.rs"]
mod tests;
