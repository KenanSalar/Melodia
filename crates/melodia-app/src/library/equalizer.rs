//! The equalizer's library API, each device keeping its own curve. Each write changes one field
//! inside the shadow's lock, as `library::crossfeed`'s do, then hands the engine and the file the
//! map as it stands.

use std::sync::Arc;

use crate::library;
use crate::state::AppState;
use melodia_core::entities::device_map::DeviceMap;
use melodia_core::entities::equalizer::{EqPreset, EqSetting, TenBandCurve};

/// `device`'s curve, `None` naming System default, or where it has none yet, the one it is heard
/// with.
pub fn curve_for(state: &AppState, device: Option<&str>) -> TenBandCurve {
    if let Some(setting) = state.eq_curves.picked().for_device(device) {
        return setting.ten_band.clone();
    }
    library::playback::player_playing_eq(&state.playback_ctx()).ten_band
}

/// A band drag, heard at once and written by the release's [`set_band`].
pub fn preview_band(state: &AppState, device: Option<String>, band: usize, db: f32) {
    preview(state, device, |curve| curve.set_band(band, db));
}

pub fn set_band(state: &AppState, device: Option<String>, band: usize, db: f32) {
    commit(state, device, |curve| curve.set_band(band, db));
}

/// A preamp drag, heard at once and written by the release's [`set_preamp`].
pub fn preview_preamp(state: &AppState, device: Option<String>, db: f32) {
    preview(state, device, |curve| curve.set_preamp(db));
}

pub fn set_preamp(state: &AppState, device: Option<String>, db: f32) {
    commit(state, device, |curve| curve.set_preamp(db));
}

pub fn pick_preset(state: &AppState, device: Option<String>, preset: &EqPreset) {
    commit(state, device, |curve| curve.pick(preset));
}

/// Flattens `device`'s curve and hands back what it took, `None` where it was flat already and
/// left nothing to undo.
pub fn reset(state: &AppState, device: Option<String>) -> Option<TenBandCurve> {
    let before = commit(state, device, |curve| std::mem::replace(curve, TenBandCurve::flat()));
    (!before.is_flat()).then_some(before)
}

/// Puts back a curve [`reset`] took.
pub fn restore(state: &AppState, device: Option<String>, curve: TenBandCurve) {
    commit(state, device, |held| *held = curve);
}

/// Gives the heard device a curve of its own where it has none, copied from the one it is heard
/// with, so what plays doesn't change.
pub fn follow_heard(state: &AppState) {
    let heard = library::playback::player_heard_device(&state.playback_ctx());
    if state.eq_curves.picked().for_device(heard.as_deref()).is_some() {
        return;
    }
    commit(state, heard, |_| {});
}

fn preview(state: &AppState, device: Option<String>, edit: impl FnOnce(&mut TenBandCurve)) {
    let curves = {
        let mut curves = state.eq_curves.picked();
        edit(&mut own(state, &mut curves, device).ten_band);
        curves.clone()
    };
    library::playback::player_set_eq_curves(&state.playback_ctx(), curves);
}

fn commit<R>(
    state: &AppState,
    device: Option<String>,
    edit: impl FnOnce(&mut TenBandCurve) -> R,
) -> R {
    let edited = edit(&mut own(state, &mut state.eq_curves.picked(), device).ten_band);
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
