//! The parametric half of the `Equalizer` global: a row per band, each value written once typed.
//! A paint rewrites only the rows that changed, so a field the focus moved to survives the write
//! the one it left made.

use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, VecModel};

use super::write;
use crate::ui::device_settings::DeviceSettings;
use crate::ui::model_diff::splice_rows;
use crate::ui::util::{self, item_at, len_as_i32};
use tunebirch_app::library;
use tunebirch_core::entities::equalizer::ParametricCurve;
use tunebirch_core::entities::parametric::{
    BandEdit, FilterKind, MAX_PARAMETRIC_FILTERS, ParametricFilter,
};
use tunebirch_ui::{AppWindow, Equalizer, ParametricBandRow, ParametricField};

/// Order-matched to the type dropdown in `parametric-bands.slint`.
const KINDS: [FilterKind; 3] = [FilterKind::Peaking, FilterKind::LowShelf, FilterKind::HighShelf];

pub(super) fn install(ui: &AppWindow, settings: &Rc<DeviceSettings>) {
    let g = ui.global::<Equalizer>();
    g.set_bands(ModelRc::new(VecModel::<ParametricBandRow>::default()));
    g.set_max_bands(len_as_i32(MAX_PARAMETRIC_FILTERS));

    let s = Rc::clone(settings);
    g.on_add_band(move || write(&s, library::equalizer::add_band));
    let s = Rc::clone(settings);
    g.on_remove_band(move |band| {
        let Ok(band) = usize::try_from(band) else { return };
        write(&s, |state, device| library::equalizer::remove_band(state, device, band));
    });
    let s = Rc::clone(settings);
    g.on_set_band_kind(move |band, slot| {
        let (Ok(band), Some(&kind)) = (usize::try_from(band), item_at(&KINDS, slot)) else {
            return;
        };
        let edit = BandEdit::Kind(kind);
        write(&s, |state, device| library::equalizer::edit_band(state, device, band, edit));
    });
    // A value that isn't a number changes nothing, and the field shows the band's again.
    let s = Rc::clone(settings);
    g.on_set_band_value(move |band, field, typed| {
        let (Ok(band), Some(value)) = (usize::try_from(band), typed_number(&typed)) else {
            return;
        };
        let edit = match field {
            ParametricField::Frequency => BandEdit::Frequency(value),
            ParametricField::Gain => BandEdit::Gain(value),
            ParametricField::Q => BandEdit::Q(value),
        };
        write(&s, |state, device| library::equalizer::edit_band(state, device, band, edit));
    });
}

pub(super) fn paint(g: &Equalizer<'_>, curve: &ParametricCurve) {
    let bands = g.get_bands();
    let Some(rows) = util::installed::<VecModel<ParametricBandRow>, _>(&bands, "parametric bands")
    else {
        return;
    };
    splice_rows(rows, curve.filters.filters().iter().map(band_row).collect());
}

/// Either decimal mark, the field taking its locale's, which Rust can't ask Slint for.
fn typed_number(typed: &str) -> Option<f64> {
    typed.trim().replace(',', ".").parse::<f64>().ok().filter(|value| value.is_finite())
}

fn band_row(filter: &ParametricFilter) -> ParametricBandRow {
    let kind = KINDS.iter().position(|&kind| kind == filter.kind);
    ParametricBandRow {
        kind_idx: util::index_as_i32(kind),
        freq_hz: shown(filter.freq_hz),
        gain_db: shown(filter.gain_db),
        q: shown(filter.q),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "every value is held to a filter's range, far inside f32's, and a field shows a few digits"
)]
fn shown(value: f64) -> f32 {
    value as f32
}
