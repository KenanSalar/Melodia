use super::super::equalizer::{
    BAND_FREQS, CUSTOM_PRESET, MAX_GAIN_DB, MAX_PREAMP_DB, MIN_GAIN_DB, MIN_PREAMP_DB, NUM_BANDS,
    PRESETS, clamp_gain, clamp_preamp, normalize_gains, preset_index,
};
use melodia_testkit::{array_body, strip_line_comments};

const EQUALIZER_CONTROLS: &str =
    include_str!("../../../../melodia-ui/ui/components/settings/equalizer-controls.slint");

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
    // Short input pads with zeros.
    let short = normalize_gains(&[3.0, -3.0]);
    assert!(approx(short[0], 3.0));
    assert!(approx(short[1], -3.0));
    assert!(short[2..].iter().all(|g| approx(*g, 0.0)));

    // Over-long input is truncated to NUM_BANDS and clamped.
    let long = normalize_gains(&[99.0; NUM_BANDS + 5]);
    assert_eq!(long.len(), NUM_BANDS);
    assert!(long.iter().all(|g| approx(*g, MAX_GAIN_DB)));
}

#[test]
fn presets_well_formed() {
    assert_eq!(preset_index("Flat"), Some(0));
    assert!(preset_index("Nope").is_none());
    // Flat is neutral.
    assert!(PRESETS[0].gains.iter().all(|g| approx(*g, 0.0)));
    // Every preset stays within range and has the right arity.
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
