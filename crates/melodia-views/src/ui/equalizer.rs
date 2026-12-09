//! The graphic equalizer's wiring: the Equalizer card on Settings ▸ Effects and the overflow
//! menu's dialog both drive the one `Equalizer` global, painted for the device `DeviceSettings`
//! names and writing to it. A drag is heard at once and written on release (`commit-band`), the
//! `set-volume` / `commit-volume` split. Reset raises the undo notice, which puts the device's
//! curve back.

use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, VecModel};

use crate::ui::device_settings::DeviceSettings;
use crate::ui::settings_bind::{read_or_default, toggle_binding};
use crate::ui::undo::{Removal, UndoWindow};
use crate::ui::util::item_at;
use melodia_app::library;
use melodia_app::library::heard_device::DeviceTarget;
use melodia_app::state::AppState;
use melodia_core::entities::equalizer::{self, TenBandCurve};
use melodia_ui::{AppWindow, Equalizer};

/// Seeds the switch, the ranges and the curve playing, and wires every control. UI thread.
pub(crate) fn install(ui: &AppWindow, undo: &Rc<UndoWindow>, settings: &Rc<DeviceSettings>) {
    let state = settings.state();
    let g = ui.global::<Equalizer>();
    g.set_enabled(read_or_default(state, "equalizer").equalizer.eq_enabled);
    g.on_set_enabled(toggle_binding(
        state,
        "persist eq_enabled",
        library::playback::player_set_eq_enabled,
        library::settings::set_eq_enabled,
    ));

    // The sliders' ranges are the DSP's constants, seeded before either surface can mount.
    g.set_min_gain(equalizer::MIN_GAIN_DB);
    g.set_max_gain(equalizer::MAX_GAIN_DB);
    g.set_min_preamp(equalizer::MIN_PREAMP_DB);
    g.set_max_preamp(equalizer::MAX_PREAMP_DB);

    // Naming the device can wait on listing every output, so show the curve playing meanwhile.
    let heard = library::playback::player_heard_device(&state.playback_ctx());
    paint(ui, state, heard.as_deref());

    let s = Rc::clone(settings);
    g.on_set_band(move |band, db| {
        let Ok(band) = usize::try_from(band) else { return };
        write(&s, |state, device| library::equalizer::preview_band(state, device, band, db));
    });
    let s = Rc::clone(settings);
    g.on_commit_band(move |band, db| {
        let Ok(band) = usize::try_from(band) else { return };
        write(&s, |state, device| library::equalizer::set_band(state, device, band, db));
    });
    let s = Rc::clone(settings);
    g.on_set_preamp(move |db| {
        write(&s, |state, device| library::equalizer::preview_preamp(state, device, db));
    });
    let s = Rc::clone(settings);
    g.on_commit_preamp(move |db| {
        write(&s, |state, device| library::equalizer::set_preamp(state, device, db));
    });
    // The "Custom" slot past the built-in presets picks nothing: the bands stay as they were.
    let s = Rc::clone(settings);
    g.on_select_preset(move |slot| {
        let Some(preset) = item_at(&equalizer::PRESETS, slot) else { return };
        write(&s, |state, device| library::equalizer::pick_preset(state, device, preset));
    });
    let (s, undo) = (Rc::clone(settings), Rc::clone(undo));
    g.on_reset(move || reset(&s, &undo));
}

/// `device`'s curve as the map stands now.
pub(crate) fn paint(ui: &AppWindow, state: &AppState, device: Option<&str>) {
    let curve = library::equalizer::curve_for(state, device);
    let g = ui.global::<Equalizer>();
    g.set_band_gains(ModelRc::new(VecModel::from(curve.gains.to_vec())));
    g.set_preset_idx(preset_slot(&curve.preset));
    g.set_preamp(curve.preamp);
}

/// What Reset took, and the device it goes back to.
pub struct CurveUndo {
    settings: Rc<DeviceSettings>,
    device: Option<String>,
    before: TenBandCurve,
}

impl CurveUndo {
    pub fn restore(self) {
        library::equalizer::restore(self.settings.state(), self.device, self.before);
        self.settings.paint();
    }

    pub fn same_device(&self, other: &Self) -> bool {
        self.device == other.device
    }
}

/// Writes to the device as last named, then repaints, so the controls show what the write left.
fn write(settings: &DeviceSettings, edit: impl FnOnce(&AppState, Option<String>)) {
    let Some(DeviceTarget { device, .. }) = settings.target() else { return };
    edit(settings.state(), device);
    settings.paint();
}

/// A curve that was already flat had nothing to take, so it raises no notice.
fn reset(settings: &Rc<DeviceSettings>, undo: &UndoWindow) {
    let Some(DeviceTarget { device, .. }) = settings.target() else { return };
    let before = library::equalizer::reset(settings.state(), device.clone());
    settings.paint();
    let Some(before) = before else { return };
    undo.offer(Removal::Equalizer(CurveUndo { settings: Rc::clone(settings), device, before }));
}

/// The dropdown index a persisted name selects, "Custom" for one that isn't built in.
fn preset_slot(name: &str) -> i32 {
    equalizer::preset_index(name)
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or_else(custom_preset_index)
}

fn custom_preset_index() -> i32 {
    i32::try_from(equalizer::PRESET_COUNT).unwrap_or(0)
}
