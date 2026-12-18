//! `eq.json`: every device's equalizer curve and headphone correction, the curves a user builds
//! up, apart from the switches `settings.json` keeps with the other preferences, and the hardware
//! each device was seen as, which its curves follow to a new id.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::io::{LockedFile, mutate_settings};
use super::{LegacyEq, SettingsData};
use tunebirch_core::config::Paths;
use tunebirch_core::entities::correction::Correction;
use tunebirch_core::entities::device_map::DeviceMap;
use tunebirch_core::entities::equalizer::{EqSetting, TenBandCurve, clamp_preamp, normalize_gains};
use tunebirch_core::error::AppResult;
use tunebirch_core::utils::atomic_file;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EqData {
    pub curves: DeviceMap<EqSetting>,
    pub corrections: DeviceMap<Correction>,
    pub devices: DeviceRecords,
    #[serde(flatten)]
    pub(super) legacy: LegacyCurve,
}

/// What each output device was seen as, by `OutputDevice::id`.
pub type DeviceRecords = BTreeMap<String, DeviceRecord>;

/// An output device as it was last listed, so one Windows lists again under a new id can be told
/// for the same device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceRecord {
    /// `OutputDevice::hardware`, the same on any port.
    pub hardware: String,
}

/// The one curve an `eq.json` older than [`EqData::curves`] kept at its top level, read so boot
/// can move it into a device's entry. Written only while set, so a moved one goes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct LegacyCurve {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) band_gains: Option<Vec<f32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) preset: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) preamp: Option<f32>,
}

impl LegacyCurve {
    fn is_empty(&self) -> bool {
        self.band_gains.is_none() && self.preset.is_none() && self.preamp.is_none()
    }

    /// A part the file lacks reads as flat's.
    fn into_curve(self) -> TenBandCurve {
        let flat = TenBandCurve::flat();
        TenBandCurve {
            gains: self.band_gains.map_or(flat.gains, |gains| normalize_gains(&gains)),
            preset: self.preset.unwrap_or(flat.preset),
            preamp: self.preamp.map_or(flat.preamp, clamp_preamp),
        }
    }
}

static EQ_FILE: LockedFile<EqData> = LockedFile::new(read_eq, write_eq);

/// The defaults where the file is missing, and a key that won't read reset alone.
pub fn read_eq(paths: &Paths) -> AppResult<EqData> {
    atomic_file::load_json_or_default_sync(&paths.eq_path)
}

fn write_eq(paths: &Paths, eq: &EqData) -> AppResult<()> {
    atomic_file::write_json_sync(&paths.eq_path, eq)
}

/// Reads, mutates and writes `eq.json` under its own lock.
pub fn mutate_eq<F>(paths: &Paths, mutate: F) -> AppResult<()>
where
    F: FnOnce(&mut EqData),
{
    EQ_FILE.mutate_with(paths, mutate)
}

/// Moves the curve older files kept into the entry of `device`, the one about to play. Boot runs
/// it ahead of the engine's seed, which a `one_shot` sweep, taking the `AppState` built after that
/// seed, would come too late for.
pub fn move_legacy_eq(
    paths: &Paths,
    settings: &SettingsData,
    device: Option<String>,
) -> AppResult<()> {
    move_from_settings(paths, settings)?;
    move_into_curves(paths, device)
}

/// Moves the curve a `settings.json` older than `eq.json` kept into a new `eq.json`, then drops it
/// from `settings.json`: in that order, so a failed write leaves it where it was for the next boot
/// to retry. An `eq.json` already there wins.
fn move_from_settings(paths: &Paths, settings: &SettingsData) -> AppResult<()> {
    if settings.legacy_eq.is_empty() {
        return Ok(());
    }
    if !paths.eq_path.try_exists()? {
        let legacy = settings.legacy_eq.clone();
        mutate_eq(paths, move |eq| legacy.move_into(eq))?;
    }
    mutate_settings(paths, |settings| settings.legacy_eq = LegacyEq::default())
}

/// In the write that drops the top-level curve, so it lands in the entry or stays where it was.
fn move_into_curves(paths: &Paths, device: Option<String>) -> AppResult<()> {
    EQ_FILE.mutate_if(paths, |eq| {
        if eq.legacy.is_empty() {
            return false;
        }
        let curve = std::mem::take(&mut eq.legacy).into_curve();
        eq.curves.insert(device, EqSetting::from(curve));
        true
    })
}

#[cfg(test)]
#[path = "../tests/eq_tests.rs"]
mod tests;
