//! The equalizer's wiring: the Equalizer card on Settings ▸ Effects and the overflow menu's dialog
//! both drive the one `Equalizer` global, painted for the device `DeviceSettings` names and
//! writing to it. The switch, the mode, the preamp and Reset serve both of a device's curves;
//! `ten_band` and `parametric` wire the rest. A drag is heard at once and written on release, the
//! `set-volume` / `commit-volume` split. Reset and an import that replaces bands raise the undo
//! notice, which puts the device's curves back.

mod parametric;
mod ten_band;

use std::rc::Rc;

use slint::ComponentHandle;

use crate::ui::device_settings::DeviceSettings;
use crate::ui::settings_bind::{read_or_default, toggle_binding};
use crate::ui::undo::{Removal, UndoWindow};
use melodia_app::library;
use melodia_app::library::heard_device::DeviceTarget;
use melodia_app::state::AppState;
use melodia_core::entities::equalizer::{self, EqMode, EqSetting};
use melodia_core::entities::parametric::FilterSet;
use melodia_ui::{AppWindow, Equalizer, EqualizerMode};

/// Seeds the switch, the ranges and the curves playing, and wires every control. UI thread.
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

    // The ranges are the DSP's constants, seeded before either surface can mount.
    g.set_min_preamp(equalizer::MIN_PREAMP_DB);
    g.set_max_preamp(equalizer::MAX_PREAMP_DB);
    ten_band::install(ui, settings);
    parametric::install(ui, settings);

    // Naming the device can wait on listing every output, so show the curves playing meanwhile.
    let heard = library::playback::player_heard_device(&state.playback_ctx());
    paint(ui, state, heard.as_deref());

    let s = Rc::clone(settings);
    g.on_set_mode(move |mode| {
        let mode = eq_mode(mode);
        write(&s, |state, device| library::equalizer::set_mode(state, device, mode));
    });
    let s = Rc::clone(settings);
    g.on_set_preamp(move |db| {
        write(&s, |state, device| library::equalizer::preview_preamp(state, device, db));
    });
    let s = Rc::clone(settings);
    g.on_commit_preamp(move |db| {
        write(&s, |state, device| library::equalizer::set_preamp(state, device, db));
    });
    let (s, undo) = (Rc::clone(settings), Rc::clone(undo));
    g.on_reset(move || reset(&s, &undo));
}

/// `device`'s curves as the map stands now.
pub(crate) fn paint(ui: &AppWindow, state: &AppState, device: Option<&str>) {
    let setting = library::equalizer::setting_for(state, device);
    let g = ui.global::<Equalizer>();
    g.set_mode(equalizer_mode(setting.mode));
    g.set_preamp(setting.preamp());
    ten_band::paint(&g, &setting.ten_band);
    parametric::paint(&g, &setting.parametric);
}

/// Plays `filters` as `device`'s parametric curve, offering to undo it where it replaced bands.
pub(crate) fn import(
    settings: &Rc<DeviceSettings>,
    undo: &UndoWindow,
    device: Option<String>,
    filters: FilterSet,
) {
    let before = library::equalizer::import(settings.state(), device.clone(), filters);
    settings.paint();
    let Some(before) = before else { return };
    let change = CurveChange::Import;
    undo.offer(Removal::Equalizer(CurveUndo {
        settings: Rc::clone(settings),
        device,
        before,
        change,
    }));
}

/// What took a device's curves, which names the notice.
#[derive(Clone, Copy)]
pub enum CurveChange {
    Reset,
    Import,
}

/// What a Reset or an import took, and the device it goes back to.
pub struct CurveUndo {
    settings: Rc<DeviceSettings>,
    device: Option<String>,
    before: EqSetting,
    change: CurveChange,
}

impl CurveUndo {
    pub fn restore(self) {
        library::equalizer::restore(self.settings.state(), self.device, self.before);
        self.settings.paint();
    }

    pub fn same_device(&self, other: &Self) -> bool {
        self.device == other.device
    }

    pub fn change(&self) -> CurveChange {
        self.change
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
    let change = CurveChange::Reset;
    undo.offer(Removal::Equalizer(CurveUndo {
        settings: Rc::clone(settings),
        device,
        before,
        change,
    }));
}

fn eq_mode(mode: EqualizerMode) -> EqMode {
    match mode {
        EqualizerMode::TenBand => EqMode::TenBand,
        EqualizerMode::Parametric => EqMode::Parametric,
    }
}

fn equalizer_mode(mode: EqMode) -> EqualizerMode {
    match mode {
        EqMode::TenBand => EqualizerMode::TenBand,
        EqMode::Parametric => EqualizerMode::Parametric,
    }
}
