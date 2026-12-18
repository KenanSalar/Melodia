use super::super::equalizer::{
    BAND_FREQS, CUSTOM_PRESET, MAX_GAIN_DB, MAX_PREAMP_DB, MIN_GAIN_DB, MIN_PREAMP_DB, NEW_BAND,
    NUM_BANDS, PRESETS, ParametricCurve, TenBandCurve, clamp_gain, clamp_preamp, normalize_gains,
    preset_index,
};
use super::super::parametric::{FilterSet, FilterSetError, MAX_PARAMETRIC_FILTERS};
use tunebirch_testkit::{array_body, strip_line_comments};

const EQUALIZER_CONTROLS: &str =
    include_str!("../../../../tunebirch-ui/ui/components/settings/equalizer-controls.slint");

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn clamp_gain_bounds_and_nan() {
    assert!(approx(clamp_gain(0.0), 0.0));
    assert!(approx(clamp_gain(100.0), MAX_GAIN_DB));
    assert!(approx(clamp_gain(-100.0), MIN_GAIN_DB));
    assert!(approx(clamp_gain(f32::NAN), 0.0));
}

#[test]
fn clamp_preamp_bounds_and_nan() {
    assert!(approx(clamp_preamp(0.0), 0.0));
    assert!(approx(clamp_preamp(99.0), MAX_PREAMP_DB));
    assert!(approx(clamp_preamp(-99.0), MIN_PREAMP_DB));
    assert!(approx(clamp_preamp(f32::NAN), 0.0));
}

#[test]
fn normalize_gains_pads_truncates_clamps() {
    let short = normalize_gains(&[3.0, -3.0]);
    assert!(approx(short[0], 3.0));
    assert!(approx(short[1], -3.0));
    assert!(short[2..].iter().all(|g| approx(*g, 0.0)));

    let long = normalize_gains(&[99.0; NUM_BANDS + 5]);
    assert_eq!(long.len(), NUM_BANDS);
    assert!(long.iter().all(|g| approx(*g, MAX_GAIN_DB)));
}

/// The DSP plays the bands through their filters, so a gain a hand edit put past either end plays
/// at that end.
#[test]
fn the_bands_filters_hold_each_gain_to_its_range() {
    let mut gains = [4.0; NUM_BANDS];
    gains[0] = 99.0;
    gains[1] = -99.0;
    let curve = TenBandCurve { gains, ..TenBandCurve::flat() };

    let filters = curve.filters();

    let held: Vec<f64> = filters.filters().iter().map(|band| band.gain_db).collect();
    assert_eq!(held[..3], [f64::from(MAX_GAIN_DB), f64::from(MIN_GAIN_DB), 4.0]);
}

#[test]
fn presets_well_formed() {
    assert_eq!(preset_index("Flat"), Some(0));
    assert!(preset_index("Nope").is_none());
    assert!(PRESETS[0].gains.iter().all(|g| approx(*g, 0.0)));
    for p in &PRESETS {
        assert_eq!(p.gains.len(), NUM_BANDS);
        assert!(p.gains.iter().all(|g| *g >= MIN_GAIN_DB && *g <= MAX_GAIN_DB));
    }
    assert_eq!(BAND_FREQS.len(), NUM_BANDS);
}

/// The msgids of `EqPresetPicker`'s inline `preset-names`, in order, comments stripped so a note
/// naming a preset can't stand in for one. Empty once the array is renamed or gone.
fn picker_preset_names() -> Vec<String> {
    let source = strip_line_comments(EQUALIZER_CONTROLS);
    let list = array_body(&source, "property <[string]> preset-names: [").unwrap_or_default();
    list.split("@tr(\"")
        .skip(1)
        .filter_map(|entry| entry.split_once("\")"))
        .map(|(msgid, _)| msgid.to_owned())
        .collect()
}

/// The picker maps its row index straight into `PRESETS` and selects "Custom" one past them, so a
/// list drifting from Rust's applies another preset's curve under the row's name.
#[test]
fn the_preset_picker_lists_every_preset_in_order_then_custom() {
    let expected: Vec<&str> = PRESETS.iter().map(|p| p.name).chain([CUSTOM_PRESET]).collect();

    assert_eq!(picker_preset_names(), expected);
}

/// Past twenty, the set fits neither the cells every source reads it from nor `eq.json`'s read.
#[test]
fn a_parametric_curve_takes_bands_up_to_a_full_set() -> Result<(), FilterSetError> {
    let cases = [(MAX_PARAMETRIC_FILTERS - 1, 20), (MAX_PARAMETRIC_FILTERS, 20)];
    for (held, expected) in cases {
        let filters = FilterSet::try_from(vec![NEW_BAND; held])?;
        let mut curve = ParametricCurve { filters, preamp: 0.0 };

        curve.add_band();

        assert_eq!(curve.filters.filters().len(), expected, "{held} bands held");
    }
    Ok(())
}
