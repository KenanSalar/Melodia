//! The equalizer's library API, each device keeping its own curves. Each write changes one field
//! inside the shadow's lock, as `library::crossfeed`'s do, then hands the engine and the file the
//! map as it stands.

use std::sync::Arc;

use crate::library;
use crate::state::AppState;
use tunebirch_core::entities::device_map::DeviceMap;
use tunebirch_core::entities::equalizer::{EqMode, EqPreset, EqSetting};
use tunebirch_core::entities::parametric::{BandEdit, FilterSet};

/// `device`'s curves, `None` naming System default, or where it has none yet, the ones it is heard
/// with.
pub fn setting_for(state: &AppState, device: Option<&str>) -> EqSetting {
    if let Some(setting) = state.eq_curves.picked().for_device(device) {
        return setting.clone();
    }
    library::playback::player_playing_eq(&state.playback_ctx())
}

/// A band drag, heard at once and written by the release's [`set_band`].
pub fn preview_band(state: &AppState, device: Option<String>, band: usize, db: f32) {
    preview(state, device, |setting| setting.ten_band.set_band(band, db));
}

pub fn set_band(state: &AppState, device: Option<String>, band: usize, db: f32) {
    commit(state, device, |setting| setting.ten_band.set_band(band, db));
}

/// A drag of the playing mode's preamp, heard at once and written by the release's [`set_preamp`].
pub fn preview_preamp(state: &AppState, device: Option<String>, db: f32) {
    preview(state, device, |setting| setting.set_preamp(db));
}

pub fn set_preamp(state: &AppState, device: Option<String>, db: f32) {
    commit(state, device, |setting| setting.set_preamp(db));
}

pub fn pick_preset(state: &AppState, device: Option<String>, preset: &EqPreset) {
    commit(state, device, |setting| setting.ten_band.pick(preset));
}

pub fn set_mode(state: &AppState, device: Option<String>, mode: EqMode) {
    commit(state, device, |setting| setting.mode = mode);
}

pub fn add_band(state: &AppState, device: Option<String>) {
    commit(state, device, |setting| setting.parametric.add_band());
}

pub fn remove_band(state: &AppState, device: Option<String>, band: usize) {
    commit(state, device, |setting| setting.parametric.remove_band(band));
}

pub fn edit_band(state: &AppState, device: Option<String>, band: usize, edit: BandEdit) {
    commit(state, device, |setting| setting.parametric.edit_band(band, edit));
}

/// Plays `filters` as `device`'s parametric curve and hands back what it held, `None` where that
/// curve had no bands for the import to replace.
pub fn import(state: &AppState, device: Option<String>, filters: FilterSet) -> Option<EqSetting> {
    commit(state, device, |setting| {
        let replaces = !setting.parametric.filters.filters().is_empty();
        let before = replaces.then(|| setting.clone());
        setting.import(filters);
        before
    })
}

/// Flattens `device`'s playing curve and hands back what it held, `None` where that curve was flat
/// already and left nothing to undo.
pub fn reset(state: &AppState, device: Option<String>) -> Option<EqSetting> {
    commit(state, device, |setting| {
        let before = (!setting.is_flat()).then(|| setting.clone());
        setting.reset();
        before
    })
}

/// Puts back what [`reset`] or [`import`] took.
pub fn restore(state: &AppState, device: Option<String>, setting: EqSetting) {
    commit(state, device, |held| *held = setting);
}

/// Gives the heard device curves of its own where it has none, copied from the ones it is heard
/// with, so what plays doesn't change.
pub fn follow_heard(state: &AppState) {
    let heard = library::playback::player_heard_device(&state.playback_ctx());
    if state.eq_curves.picked().for_device(heard.as_deref()).is_some() {
        return;
    }
    commit(state, heard, |_| {});
}

fn preview(state: &AppState, device: Option<String>, edit: impl FnOnce(&mut EqSetting)) {
    let curves = {
        let mut curves = state.eq_curves.picked();
        edit(own(state, &mut curves, device));
        curves.clone()
    };
    library::playback::player_set_eq_curves(&state.playback_ctx(), curves);
}

fn commit<R>(
    state: &AppState,
    device: Option<String>,
    edit: impl FnOnce(&mut EqSetting) -> R,
) -> R {
    let edited = edit(own(state, &mut state.eq_curves.picked(), device));
    let ctx = state.playback_ctx();
    let shadow = Arc::clone(&state.eq_curves);
    state.persist_blocking("persist equalizer curves", move |paths| {
        shadow.apply_latest(DeviceMap::clone, |curves| {
            library::playback::player_set_eq_curves(&ctx, curves.clone());
            library::settings::set_eq_curves(paths, curves)
        })
    });
    edited
}

/// `device`'s entry, made where it has none from what plays. Takes the engine's lock under the
/// shadow's, which nothing takes the other way round.
fn own<'a>(
    state: &AppState,
    curves: &'a mut DeviceMap<EqSetting>,
    device: Option<String>,
) -> &'a mut EqSetting {
    curves
        .get_or_insert_with(device, || library::playback::player_playing_eq(&state.playback_ctx()))
}
