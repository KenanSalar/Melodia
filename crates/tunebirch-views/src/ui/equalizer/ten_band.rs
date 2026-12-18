//! The ten bands' half of the `Equalizer` global: the sliders and the presets.

use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, VecModel};

use super::write;
use crate::ui::device_settings::DeviceSettings;
use crate::ui::util::item_at;
use tunebirch_app::library;
use tunebirch_core::entities::equalizer::{self, TenBandCurve};
use tunebirch_ui::{AppWindow, Equalizer};

pub(super) fn install(ui: &AppWindow, settings: &Rc<DeviceSettings>) {
    let g = ui.global::<Equalizer>();
    g.set_min_gain(equalizer::MIN_GAIN_DB);
    g.set_max_gain(equalizer::MAX_GAIN_DB);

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
    // The "Custom" slot past the built-in presets picks nothing: the bands stay as they were.
    let s = Rc::clone(settings);
    g.on_select_preset(move |slot| {
        let Some(preset) = item_at(&equalizer::PRESETS, slot) else { return };
        write(&s, |state, device| library::equalizer::pick_preset(state, device, preset));
    });
}

pub(super) fn paint(g: &Equalizer<'_>, curve: &TenBandCurve) {
    g.set_band_gains(ModelRc::new(VecModel::from(curve.gains.to_vec())));
    g.set_preset_idx(preset_slot(&curve.preset));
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
