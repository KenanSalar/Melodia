//! Equalizer-section setters.

use crate::services;
use crate::services::settings::DeviceRecords;
use melodia_core::config::Paths;
use melodia_core::entities::correction::Correction;
use melodia_core::entities::device_map::DeviceMap;
use melodia_core::entities::equalizer::EqSetting;
use melodia_core::error::AppError;

/// Everything `eq.json` keeps by output device.
pub struct EqByDevice {
    pub curves: DeviceMap<EqSetting>,
    pub corrections: DeviceMap<Correction>,
    pub records: DeviceRecords,
}

pub fn set_eq_enabled(paths: &Paths, enabled: bool) -> Result<(), AppError> {
    services::settings::mutate_settings(paths, move |settings| {
        settings.equalizer.eq_enabled = enabled;
    })
}

/// Every device's curve at once, the map being one field of `eq.json`.
pub fn set_eq_curves(paths: &Paths, curves: DeviceMap<EqSetting>) -> Result<(), AppError> {
    services::settings::mutate_eq(paths, move |eq| eq.curves = curves)
}

/// The curves and corrections in the one write that holds the records, so a record lands only with
/// the curves and corrections it names.
pub fn set_eq_by_device(paths: &Paths, by_device: EqByDevice) -> Result<(), AppError> {
    services::settings::mutate_eq(paths, move |eq| {
        eq.curves = by_device.curves;
        eq.corrections = by_device.corrections;
        eq.devices = by_device.records;
    })
}
