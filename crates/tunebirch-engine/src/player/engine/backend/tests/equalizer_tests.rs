//! Which equalizer curve plays as the engine moves between devices.

use super::super::device_settings::DeviceSettings;
use tunebirch_core::entities::device_map::DeviceMap;
use tunebirch_core::entities::equalizer::{EqSetting, NUM_BANDS, TenBandCurve};

const CARD: &str = "hw:CARD=UMC22,DEV=0";
const OTHER_CARD: &str = "hw:CARD=PCH,DEV=0";

fn ten_bands_at(gain_db: f32) -> EqSetting {
    EqSetting::from(TenBandCurve { gains: [gain_db; NUM_BANDS], ..TenBandCurve::flat() })
}

fn curves<const N: usize>(entries: [(Option<&str>, EqSetting); N]) -> DeviceMap<EqSetting> {
    let mut curves = DeviceMap::default();
    for (device, setting) in entries {
        curves.insert(device.map(str::to_owned), setting);
    }
    curves
}

/// What plays once the engine has been aimed at each of `aims` in turn.
fn playing_after(curves: DeviceMap<EqSetting>, aims: &[Option<&str>]) -> EqSetting {
    let mut settings = DeviceSettings::default();
    settings.set_eq_curves(curves);
    for &device in aims {
        settings.aim(device);
    }
    settings.playing_eq()
}

/// A device with no curve yet is given the one playing, so a switch to it changes nothing heard
/// until its curve is edited.
#[test]
fn a_device_plays_its_own_curve_or_keeps_the_one_playing() {
    let (boosted, cut) = (ten_bands_at(3.0), ten_bands_at(-3.0));
    let cases = [
        ("nothing set yet", curves([]), vec![Some(CARD)], EqSetting::default()),
        (
            "the card's own",
            curves([(Some(CARD), boosted.clone()), (Some(OTHER_CARD), cut.clone())]),
            vec![Some(OTHER_CARD), Some(CARD)],
            boosted.clone(),
        ),
        (
            "a card with none, after one with a curve",
            curves([(Some(CARD), boosted.clone())]),
            vec![Some(CARD), Some(OTHER_CARD)],
            boosted.clone(),
        ),
        (
            "System default's own, after a card",
            curves([(None, boosted.clone()), (Some(CARD), cut)]),
            vec![Some(CARD), None],
            boosted,
        ),
    ];
    for (what, curves, aims, expected) in cases {
        assert_eq!(playing_after(curves, &aims), expected, "{what}");
    }
}
