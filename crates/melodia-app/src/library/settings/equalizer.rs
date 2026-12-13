//! Equalizer-section setters.

use crate::services;
use melodia_core::config::Paths;
use melodia_core::entities::device_map::DeviceMap;
use melodia_core::entities::equalizer::EqSetting;
use melodia_core::error::AppError;

pub fn set_eq_enabled(paths: &Paths, enabled: bool) -> Result<(), AppError> {
    services::settings::mutate_settings(paths, move |settings| {
        settings.equalizer.eq_enabled = enabled;
    })
}

/// Every device's curve at once, the map being one field of `eq.json`.
pub fn set_eq_curves(paths: &Paths, curves: DeviceMap<EqSetting>) -> Result<(), AppError> {
    services::settings::mutate_eq(paths, move |eq| eq.curves = curves)
}
