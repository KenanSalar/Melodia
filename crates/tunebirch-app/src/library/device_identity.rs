//! Recognizes an output device listed again under a new id, and moves the settings it kept under
//! the old one to it.
//!
//! Every per-device map is keyed by `OutputDevice::id`, which Windows changes when a USB device with
//! no serial number moves to another port. A device keeping settings is recorded by its
//! `OutputDevice::hardware` while listed. Identical devices share that key, so a move is made only
//! where the key leaves no choice, and a twin is told from the other moved only once a recognition
//! has listed the two together.

use crate::library;
use crate::library::settings::EqByDevice;
use crate::services::settings::{DeviceRecord, DeviceRecords};
use crate::state::AppState;
use tunebirch_core::entities::device_map::DeviceMap;
use tunebirch_core::error::{AppError, describe};
use tunebirch_playback::player::playback::output::OutputDevice;

/// A device listed as `to` that kept its settings as `from`.
pub(crate) struct Adoption {
    pub(crate) from: String,
    pub(crate) to: String,
}

/// Moves the settings of each device listed under a new id there, unless the move [`collides`],
/// then records the listed devices [`record`] wants, `chosen` among them. Blocking: a change writes
/// both files.
///
/// Pairing first, so a device about to take an old id's settings isn't recorded beforehand, which
/// would leave the old id with nothing to pair with.
pub(crate) fn recognize(
    state: &AppState,
    listed: &[OutputDevice],
    chosen: Option<&str>,
) -> Vec<Adoption> {
    let (adopted, changed) = {
        let mut records = state.device_records.picked();
        let before = records.clone();
        let (adopted, colliding): (Vec<_>, Vec<_>) =
            pairs(&records, listed).into_iter().partition(|adoption| !collides(state, adoption));
        for adoption in &adopted {
            adopt(state, &mut records, adoption);
        }
        for adoption in &colliding {
            retire(&mut records, adoption);
        }
        record(state, &mut records, listed, chosen);
        let changed = *records != before;
        (adopted, changed)
    };
    // Logged, not returned: the aim that follows plays the moved settings either way, and the
    // records left on disk pair again at the next launch.
    if changed && let Err(e) = persist(state) {
        log::warn!("audio: saving the output devices' settings failed: {}", describe(&e));
    }
    adopted
}

/// Whether the move would overwrite a setting. Where both ids keep one in a map, each kept its own
/// before either was recorded, and neither is the one to lose.
fn collides(state: &AppState, adoption: &Adoption) -> bool {
    let crossfeed = held_by_both(&state.crossfeed.picked(), adoption);
    let curves = held_by_both(&state.eq_curves.picked(), adoption);
    let corrections = held_by_both(&state.corrections.picked(), adoption);
    crossfeed || curves || corrections
}

fn held_by_both<T>(map: &DeviceMap<T>, Adoption { from, to }: &Adoption) -> bool {
    map.for_device(Some(from.as_str())).is_some() && map.for_device(Some(to.as_str())).is_some()
}

/// Each recorded device `listed` lacks, paired with the listed device sharing its hardware that has
/// no record, where that hardware names one of each. Two identical devices both listed leave
/// neither absent, and two absent with one back is a guess, so neither pairs.
fn pairs(records: &DeviceRecords, listed: &[OutputDevice]) -> Vec<Adoption> {
    let unrecorded: Vec<(&str, &str)> = listed
        .iter()
        .filter(|device| !records.contains_key(&device.id))
        .filter_map(|device| Some((device.id.as_str(), device.hardware.as_deref()?)))
        .collect();
    let absent: Vec<(&str, &str)> = records
        .iter()
        .filter(|(id, _)| !listed.iter().any(|device| &device.id == *id))
        .map(|(id, record)| (id.as_str(), record.hardware.as_str()))
        .collect();
    unrecorded
        .iter()
        .filter_map(|&(to, hardware)| {
            let from = sole(&absent, hardware)?;
            (sole(&unrecorded, hardware) == Some(to))
                .then(|| Adoption { from: from.to_owned(), to: to.to_owned() })
        })
        .collect()
}

/// The one id among `devices`' `(id, hardware)` pairs with `hardware`, `None` for none or several.
fn sole<'a>(devices: &[(&'a str, &str)], hardware: &str) -> Option<&'a str> {
    let mut sharing = devices.iter().filter(|(_, other)| *other == hardware);
    let &(id, _) = sharing.next()?;
    sharing.next().is_none().then_some(id)
}

/// Moves every setting `from` kept to `to`. Its record goes, and the recording that follows names
/// `to`, which now keeps them.
fn adopt(state: &AppState, records: &mut DeviceRecords, adoption: &Adoption) {
    let Adoption { from, to } = adoption;
    log::info!("audio: output device {from} is listed again as {to}; its settings move with it");
    state.crossfeed.picked().rekey(from, to);
    state.eq_curves.picked().rekey(from, to);
    state.corrections.picked().rekey(from, to);
    records.remove(from);
}

/// Leaves both ids their settings where the move [`collides`], but drops `from`'s record all the
/// same: `to`, recorded next, is then the one id its hardware names, and the device's next move
/// still pairs.
fn retire(records: &mut DeviceRecords, adoption: &Adoption) {
    let Adoption { from, to } = adoption;
    log::info!(
        "audio: output device {to} may be {from} listed again, but both keep settings, so neither \
         moves"
    );
    records.remove(from);
}

/// Records each listed device whose hardware is known, where it is `chosen`, keeps a setting, or is
/// listed beside its twin, which then can't be taken for it moved. Any other device stays
/// unrecorded, so an identical one moving can still pair.
fn record(
    state: &AppState,
    records: &mut DeviceRecords,
    listed: &[OutputDevice],
    chosen: Option<&str>,
) {
    for device in listed {
        let Some(hardware) = &device.hardware else { continue };
        let wanted = chosen == Some(device.id.as_str())
            || twin_listed(listed, &device.id, hardware)
            || keeps_settings(state, &device.id);
        if wanted {
            records.insert(device.id.clone(), DeviceRecord { hardware: hardware.clone() });
        }
    }
}

fn twin_listed(listed: &[OutputDevice], id: &str, hardware: &str) -> bool {
    listed.iter().any(|other| other.id != id && other.hardware.as_deref() == Some(hardware))
}

fn keeps_settings(state: &AppState, id: &str) -> bool {
    let device = Some(id);
    state.crossfeed.picked().for_device(device).is_some()
        || state.eq_curves.picked().for_device(device).is_some()
        || state.corrections.picked().for_device(device).is_some()
}

/// Hands the engine and both files every map the records key. A failed crossfeed write returns
/// before `eq.json`, so its records never name a device whose crossfeed stayed behind.
fn persist(state: &AppState) -> Result<(), AppError> {
    let ctx = state.playback_ctx();
    let paths = &state.paths;
    state.crossfeed.apply_latest(DeviceMap::clone, |crossfeed| {
        library::playback::player_set_crossfeed(&ctx, crossfeed.clone());
        library::settings::set_crossfeed(paths, crossfeed)
    })?;
    state.eq_curves.apply_latest(DeviceMap::clone, |curves| {
        state.corrections.apply_latest(DeviceMap::clone, |corrections| {
            state.device_records.apply_latest(DeviceRecords::clone, |records| {
                library::playback::player_set_eq_curves(&ctx, curves.clone());
                library::playback::player_set_corrections(&ctx, corrections.clone());
                library::settings::set_eq_by_device(
                    paths,
                    EqByDevice { curves, corrections, records },
                )
            })
        })
    })
}

#[cfg(test)]
#[path = "tests/device_identity_tests.rs"]
mod tests;
