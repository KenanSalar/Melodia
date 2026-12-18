//! `eq.json`, where the curves a user builds up live: every device's correction surviving a
//! restart, a hand edit or a newer build's unable to hand the DSP a bad curve or cost another
//! device its own, and the curve a released build kept moved once into the device about to play,
//! without losing it.

use serde_json::{Map, Value, json};

use super::{move_legacy_eq, mutate_eq, read_eq};
use crate::services::settings::read_settings;
use crate::state::fixtures::seeded_root;
use tunebirch_core::config::Paths;
use tunebirch_core::entities::correction::{Correction, CorrectionOrigin};
use tunebirch_core::entities::device_map::DeviceMap;
use tunebirch_core::entities::equalizer::{EqMode, EqSetting, ParametricCurve, TenBandCurve};
use tunebirch_core::entities::parametric::{FilterKind, FilterSet, ParametricFilter};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PEAK: ParametricFilter =
    ParametricFilter { kind: FilterKind::Peaking, freq_hz: 105.0, gain_db: 6.5, q: 0.7 };
const LOW_SHELF: ParametricFilter =
    ParametricFilter { kind: FilterKind::LowShelf, freq_hz: 105.0, gain_db: 6.0, q: 0.7 };
const HIGH_SHELF: ParametricFilter =
    ParametricFilter { kind: FilterKind::HighShelf, freq_hz: 10_000.0, gain_db: -2.5, q: 0.7 };

const CARD: &str = "hw:CARD=UMC22,DEV=0";

/// A correction's origin, device name and filters, to compare two without `PartialEq`.
type Shown = (String, Option<String>, Vec<ParametricFilter>);

fn shown(correction: Option<&Correction>) -> Option<Shown> {
    let correction = correction?;
    let origin = match &correction.origin {
        CorrectionOrigin::AutoEq { model, source } => format!("AutoEq {model} by {source}"),
        CorrectionOrigin::File { name } => format!("file {name}"),
        CorrectionOrigin::Paste => "paste".to_owned(),
    };
    Some((origin, correction.device_name.clone(), correction.filters.filters().to_vec()))
}

/// A tag rename or a serde shape that writes what it can't read back would reset the map at the
/// next boot, every device's correction with it.
#[test]
fn every_devices_correction_reads_back_from_eq_json() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let paths = Paths::rooted_at(tmp.path().to_path_buf());
    let headphones = Correction {
        origin: CorrectionOrigin::AutoEq {
            model: "Beyerdynamic DT 990 Pro (250 Ohm)".to_owned(),
            source: "crinacle".to_owned(),
        },
        device_name: None,
        filters: FilterSet::try_from(vec![PEAK])?,
    };
    let card = Correction {
        origin: CorrectionOrigin::File { name: "Sundara ParametricEQ.txt".to_owned() },
        device_name: Some("UMC22".to_owned()),
        filters: FilterSet::try_from(vec![LOW_SHELF, HIGH_SHELF])?,
    };
    mutate_eq(&paths, move |eq| {
        eq.corrections.insert(None, headphones);
        eq.corrections.insert(Some(CARD.to_owned()), card);
    })?;

    let read = read_eq(&paths)?.corrections;

    let expected = (
        Some(("AutoEq Beyerdynamic DT 990 Pro (250 Ohm) by crinacle".to_owned(), None, vec![PEAK])),
        Some((
            "file Sundara ParametricEQ.txt".to_owned(),
            Some("UMC22".to_owned()),
            vec![LOW_SHELF, HIGH_SHELF],
        )),
    );
    assert_eq!((shown(read.for_device(None)), shown(read.for_device(Some(CARD)))), expected);
    Ok(())
}

/// A hand edit can write a filter out of range, a Q of zero here. Only that set reads as none, so
/// the correction stays, playing nothing, and the equalizer's curve beside it survives the edit.
#[test]
fn a_correction_the_dsp_cannot_run_plays_as_none_from_eq_json() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let paths = Paths::rooted_at(tmp.path().to_path_buf());
    let hand_edited = json!({
        "curves": {
            "system_default": {
                "ten_band": {
                    "gains": [3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                    "preset": "Custom",
                    "preamp": -2.0,
                },
            },
            "devices": {},
        },
        "corrections": {
            "system_default": {
                "origin": "paste",
                "device_name": null,
                "filters": [{ "kind": "peaking", "freq_hz": 1000.0, "gain_db": 3.0, "q": 0.0 }],
            },
            "devices": {},
        },
    });
    std::fs::write(&paths.eq_path, hand_edited.to_string())?;

    let eq = read_eq(&paths)?;

    let curve = eq.curves.for_device(None).map(|setting| &setting.ten_band);
    let read = (
        eq.corrections.for_device(None).map(|correction| correction.filters.filters().to_vec()),
        curve.map(|curve| (curve.preset.as_str(), curve.preamp.to_bits())),
    );
    let expected = (Some(Vec::<ParametricFilter>::new()), Some(("Custom", (-2.0_f32).to_bits())));
    assert_eq!(read, expected, "(the correction's filters, the curve's preset and preamp)");
    Ok(())
}

fn peak_json() -> Value {
    json!({ "kind": "peaking", "freq_hz": 105.0, "gain_db": 6.5, "q": 0.7 })
}

fn parametric(
    filters: Vec<ParametricFilter>,
    preamp: f32,
) -> Result<EqSetting, Box<dyn std::error::Error>> {
    let filters = FilterSet::try_from(filters)?;
    Ok(EqSetting {
        mode: EqMode::Parametric,
        parametric: ParametricCurve { filters, preamp },
        ..EqSetting::default()
    })
}

/// System default's curve, holding a part this build can't read, and what it reads as.
type OddCurve = (&'static str, Value, EqSetting);

/// A hand edit or a newer build writes each: a band of a kind this build doesn't know, bands that
/// aren't a list, and a mode it doesn't know.
fn odd_curves() -> Result<[OddCurve; 3], Box<dyn std::error::Error>> {
    let unknown_kind = json!({ "kind": "notch", "freq_hz": 1000.0, "gain_db": -3.0, "q": 2.0 });
    Ok([
        (
            "a band of an unknown kind",
            json!({
                "mode": "parametric",
                "parametric": { "filters": [unknown_kind], "preamp": -2.0 },
            }),
            parametric(Vec::new(), -2.0)?,
        ),
        (
            "bands that aren't a list",
            json!({ "mode": "parametric", "parametric": { "filters": null, "preamp": -2.0 } }),
            parametric(Vec::new(), -2.0)?,
        ),
        (
            "an unknown mode",
            json!({
                "mode": "graphic",
                "parametric": { "filters": [peak_json()], "preamp": -2.0 },
            }),
            EqSetting { mode: EqMode::TenBand, ..parametric(vec![PEAK], -2.0)? },
        ),
    ])
}

/// The curves `eq.json` holds once System default's is `system_default` beside the card's.
fn curves_read_beside_the_card(
    paths: &Paths,
    system_default: &Value,
) -> Result<DeviceMap<EqSetting>, Box<dyn std::error::Error>> {
    let card = json!({
        "mode": "parametric",
        "parametric": { "filters": [peak_json()], "preamp": -1.0 },
    });
    let written =
        json!({ "curves": { "system_default": system_default, "devices": { CARD: card } } });
    std::fs::write(&paths.eq_path, written.to_string())?;
    Ok(read_eq(paths)?.curves)
}

/// A part failing the read would reset the whole map, and the next write would save every device's
/// curve away.
#[test]
fn a_curve_that_wont_read_leaves_every_other_devices_curve() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let paths = Paths::rooted_at(tmp.path().to_path_buf());
    let card = parametric(vec![PEAK], -1.0)?;

    for (what, odd, _) in odd_curves()? {
        let curves = curves_read_beside_the_card(&paths, &odd)?;

        assert_eq!(curves.for_device(Some(CARD)), Some(&card), "{what}");
    }
    Ok(())
}

#[test]
fn a_part_of_a_curve_that_wont_read_falls_back_alone() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let paths = Paths::rooted_at(tmp.path().to_path_buf());

    for (what, odd, expected) in odd_curves()? {
        let curves = curves_read_beside_the_card(&paths, &odd)?;

        assert_eq!(curves.for_device(None), Some(&expected), "{what}");
    }
    Ok(())
}

/// The keys a released build wrote the curve under.
const LEGACY_KEYS: [&str; 3] = ["eq_band_gains", "eq_selected_preset", "eq_preamp"];
const BASS_BOOST: [f32; 10] = [6.0, 5.0, 4.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];

fn settings_object(paths: &Paths) -> Result<Map<String, Value>, Box<dyn std::error::Error>> {
    match serde_json::from_str(&std::fs::read_to_string(&paths.settings_path)?)? {
        Value::Object(fields) => Ok(fields),
        other => Err(format!("settings.json is not an object: {other}").into()),
    }
}

/// A data root whose `settings.json` is a released build's, the curve still in it.
fn released_root() -> Result<(tempfile::TempDir, Paths), Box<dyn std::error::Error>> {
    let (tmp, paths) = seeded_root()?;
    let mut fields = settings_object(&paths)?;
    fields.insert("eq_band_gains".to_owned(), json!(BASS_BOOST));
    fields.insert("eq_selected_preset".to_owned(), json!("Bass Boost"));
    fields.insert("eq_preamp".to_owned(), json!(-3.0));
    std::fs::write(&paths.settings_path, Value::Object(fields).to_string())?;
    Ok((tmp, paths))
}

/// A curve's gains, preset and preamp bits, to compare two without float equality.
type Stored = (Vec<f32>, String, u32);

fn curve(paths: &Paths) -> Result<Option<Stored>, Box<dyn std::error::Error>> {
    let mut eq = read_eq(paths)?;
    let setting = eq.curves.remove(Some(CARD));
    Ok(setting.map(|setting| {
        let curve = setting.ten_band;
        (curve.gains.to_vec(), curve.preset, curve.preamp.to_bits())
    }))
}

fn move_to_card(paths: &Paths) -> Result<(), Box<dyn std::error::Error>> {
    Ok(move_legacy_eq(paths, &read_settings(paths)?, Some(CARD.to_owned()))?)
}

fn legacy_keys_left(paths: &Paths) -> Result<Vec<&'static str>, Box<dyn std::error::Error>> {
    let fields = settings_object(paths)?;
    Ok(LEGACY_KEYS.into_iter().filter(|key| fields.contains_key(*key)).collect())
}

#[test]
fn an_older_settings_jsons_curve_moves_into_the_playing_devices_entry() -> TestResult {
    let (_tmp, paths) = released_root()?;

    move_to_card(&paths)?;

    assert_eq!(
        curve(&paths)?,
        Some((BASS_BOOST.to_vec(), "Bass Boost".to_owned(), (-3.0_f32).to_bits()))
    );
    Ok(())
}

/// Left in, they would read as the live curve to anyone editing `settings.json`, and move back
/// over the curve the day `eq.json` went missing.
#[test]
fn a_moved_curve_leaves_settings_json() -> TestResult {
    let (_tmp, paths) = released_root()?;

    move_to_card(&paths)?;

    assert_eq!(legacy_keys_left(&paths)?, Vec::<&str>::new());
    Ok(())
}

#[test]
fn an_eq_json_already_there_wins_over_an_older_curve() -> TestResult {
    let (_tmp, paths) = released_root()?;
    let kept = TenBandCurve { gains: [1.0; 10], preset: "Custom".to_owned(), preamp: -1.0 };
    mutate_eq(&paths, |eq| eq.curves.insert(Some(CARD.to_owned()), EqSetting::from(kept)))?;

    move_to_card(&paths)?;

    assert_eq!(curve(&paths)?, Some((vec![1.0; 10], "Custom".to_owned(), (-1.0_f32).to_bits())));
    Ok(())
}

/// An `eq.json` as 0.25.0 wrote it: one curve at its top level, beside the corrections.
fn write_released_eq_json(paths: &Paths) -> std::io::Result<()> {
    let released = json!({
        "band_gains": BASS_BOOST,
        "preset": "Bass Boost",
        "preamp": -3.0,
        "corrections": { "system_default": null, "devices": {} },
    });
    std::fs::write(&paths.eq_path, released.to_string())
}

/// Every boot moves what it finds, so a curve still at the top level would land over the entry's
/// edits at the next.
#[test]
fn an_older_eq_jsons_curve_moves_only_once() -> TestResult {
    let (_tmp, paths) = seeded_root()?;
    write_released_eq_json(&paths)?;
    move_to_card(&paths)?;
    let moved = Some((BASS_BOOST.to_vec(), "Bass Boost".to_owned(), (-3.0_f32).to_bits()));
    assert_eq!(curve(&paths)?, moved, "the first boot has to move it for a second to repeat");
    mutate_eq(&paths, |eq| eq.curves.insert(Some(CARD.to_owned()), EqSetting::default()))?;

    move_to_card(&paths)?;

    let flat = TenBandCurve::flat();
    assert_eq!(curve(&paths)?, Some((flat.gains.to_vec(), flat.preset, flat.preamp.to_bits())));
    Ok(())
}

/// Only `eq.json`'s folder is locked, so `settings.json` stays writable and the order of the two
/// writes alone decides.
#[cfg(unix)]
#[test]
fn a_curve_that_cannot_reach_eq_json_stays_in_settings_json() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let (tmp, mut paths) = released_root()?;
    let locked = tmp.path().join("locked");
    std::fs::create_dir(&locked)?;
    paths.eq_path = locked.join("eq.json");
    let settings = read_settings(&paths)?;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555))?;
    // Root, or a filesystem ignoring the mode, writes anyway, and then nothing here can fail.
    if writes_anyway(&locked) {
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755))?;
        return Ok(());
    }

    let moved = move_legacy_eq(&paths, &settings, Some(CARD.to_owned()));

    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755))?;
    assert!(moved.is_err(), "the write into a read-only folder has to fail for this to test it");
    assert_eq!(legacy_keys_left(&paths)?, LEGACY_KEYS.to_vec());
    Ok(())
}

#[cfg(unix)]
fn writes_anyway(dir: &std::path::Path) -> bool {
    let probe = dir.join("mode-check");
    let written = std::fs::File::create(&probe).is_ok();
    let _ = std::fs::remove_file(&probe);
    written
}
