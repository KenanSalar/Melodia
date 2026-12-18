use super::*;
use crate::player::playback::tests::helpers::{approx_eq, assert_approx as approx};

// `db_to_linear` itself is pinned in `dsp_tests` — these exercise what
// `ReplayGain` builds on top of it.

fn controls(mode: RgMode, preamp_db: f32, prevent_clipping: bool) -> RgControls {
    RgControls { mode, preamp_db, prevent_clipping, measured: false }
}

#[test]
fn untagged_track_is_unity() {
    // No gain data in any mode → unity, regardless of preamp/prevent-clipping.
    let baked = TrackReplayGain::default();
    approx(compute_linear_gain(baked, controls(RgMode::Album, 0.0, true)), 1.0);
    approx(compute_linear_gain(baked, controls(RgMode::Track, 6.0, false)), 1.0);
    approx(compute_linear_gain(baked, controls(RgMode::Album, -6.0, true)), 1.0);
}

#[test]
fn album_mode_prefers_album_gain() {
    let baked = TrackReplayGain {
        track_gain: Some(-3.0),
        album_gain: Some(-6.020_6),
        ..Default::default()
    };
    // Album mode uses album gain (-6.02 dB ≈ ×0.5), not track gain.
    approx(compute_linear_gain(baked, controls(RgMode::Album, 0.0, false)), 0.5);
}

#[test]
fn track_mode_prefers_track_gain() {
    let baked = TrackReplayGain {
        track_gain: Some(-6.020_6),
        album_gain: Some(-3.0),
        ..Default::default()
    };
    approx(compute_linear_gain(baked, controls(RgMode::Track, 0.0, false)), 0.5);
}

#[test]
fn album_mode_falls_back_to_track_gain() {
    // Album gain absent → use track gain (and its peak) instead of unity.
    let baked = TrackReplayGain {
        track_gain: Some(-6.020_6),
        track_peak: Some(0.5),
        album_gain: None,
        album_peak: None,
        ..Default::default()
    };
    approx(compute_linear_gain(baked, controls(RgMode::Album, 0.0, false)), 0.5);
}

#[test]
fn track_mode_falls_back_to_album_gain() {
    let baked =
        TrackReplayGain { track_gain: None, album_gain: Some(-6.020_6), ..Default::default() };
    approx(compute_linear_gain(baked, controls(RgMode::Track, 0.0, false)), 0.5);
}

#[test]
fn preamp_adds_to_gain() {
    // -6.02 dB gain + 6.02 dB preamp = 0 dB total = unity.
    let baked = TrackReplayGain { album_gain: Some(-6.020_6), ..Default::default() };
    approx(compute_linear_gain(baked, controls(RgMode::Album, 6.020_6, false)), 1.0);
}

#[test]
fn prevent_clipping_clamps_boost_by_peak() {
    // +6.02 dB gain would be ×2, but peak 0.8 caps the boost at 1/0.8 = 1.25.
    let baked =
        TrackReplayGain { album_gain: Some(6.020_6), album_peak: Some(0.8), ..Default::default() };
    approx(compute_linear_gain(baked, controls(RgMode::Album, 0.0, true)), 1.25);
    // With prevent-clipping off, the full ×2 boost applies.
    approx(compute_linear_gain(baked, controls(RgMode::Album, 0.0, false)), 2.0);
}

#[test]
fn prevent_clipping_no_clamp_when_peak_absent() {
    // No peak → no static clamp; rely on the downstream limiter. Full ×2 boost.
    let baked =
        TrackReplayGain { album_gain: Some(6.020_6), album_peak: None, ..Default::default() };
    approx(compute_linear_gain(baked, controls(RgMode::Album, 0.0, true)), 2.0);
}

#[test]
fn prevent_clipping_does_not_clamp_attenuation() {
    // A cut (-6 dB) already sits below full scale; the peak clamp only limits
    // boosts, so the attenuated gain passes through unchanged.
    let baked = TrackReplayGain {
        album_gain: Some(-6.020_6),
        album_peak: Some(0.99),
        ..Default::default()
    };
    approx(compute_linear_gain(baked, controls(RgMode::Album, 0.0, true)), 0.5);
}

/// The switch moves measured gains alone: a tagged track plays its tags either way.
#[test]
fn a_measured_gain_levels_only_while_measuring_is_on() {
    let rows = [
        (GainOrigin::Tagged, false, 0.5),
        (GainOrigin::Tagged, true, 0.5),
        (GainOrigin::Measured, false, 1.0),
        (GainOrigin::Measured, true, 0.5),
    ];
    for (origin, measured, expected) in rows {
        let baked = TrackReplayGain { album_gain: Some(-6.020_6), origin, ..Default::default() };
        let controls = RgControls { measured, ..controls(RgMode::Album, 0.0, false) };

        let gain = compute_linear_gain(baked, controls);

        assert!(approx_eq(gain, expected), "{origin:?} with measuring {measured}: {gain}");
    }
}

/// What the loudness pass and the queue window ask before doing any work.
#[test]
fn measured_gains_are_heard_only_with_replaygain_and_measuring_both_on() {
    let rows =
        [(false, false, false), (false, true, false), (true, false, false), (true, true, true)];
    for (enabled, measured, heard) in rows {
        let shared = ReplayGainShared::new();
        shared.set_enabled(enabled);
        shared.set_measured(measured);

        assert_eq!(shared.levels_measured(), heard, "enabled {enabled}, measuring {measured}");
    }
}

/// The generation is what makes a playing source rebuild, so the switch re-levels the track
/// already playing.
#[test]
fn switching_measuring_moves_the_generation() {
    let shared = ReplayGainShared::new();
    let before = shared.generation();

    shared.set_measured(true);

    assert!(shared.generation() > before);
}

/// The gain says which pair levelled: −12.04 dB is ×0.25 and −6.02 dB ×0.5.
#[test]
fn automatic_levels_by_the_pair_its_track_started_with() {
    let both = TrackReplayGain {
        track_gain: Some(-12.041_2),
        album_gain: Some(-6.020_6),
        ..Default::default()
    };
    let track_only = TrackReplayGain { album_gain: None, ..both };
    let rows = [
        ("Automatic at album levels", RgMode::Automatic, GainPair::Album, both, 0.5),
        ("Automatic at track levels", RgMode::Automatic, GainPair::Track, both, 0.25),
        ("Automatic missing its album gain", RgMode::Automatic, GainPair::Album, track_only, 0.25),
        ("Album, whatever Automatic took", RgMode::Album, GainPair::Track, both, 0.5),
        ("Track, whatever Automatic took", RgMode::Track, GainPair::Album, both, 0.25),
    ];
    for (what, mode, automatic, baked, expected) in rows {
        let baked = TrackReplayGain { automatic, ..baked };

        let gain = compute_linear_gain(baked, controls(mode, 0.0, false));

        assert!(approx_eq(gain, expected), "{what}: {gain}");
    }
}

// --- Automatic's play order ---

const ALBUM: i64 = 10;
const OTHER_ALBUM: i64 = 20;

fn numbered(album_id: Option<i64>, disc: Option<i32>, number: Option<i32>) -> TrackSummary {
    TrackSummary {
        id: 1,
        file_path: "/music/a.flac".into(),
        file_name: "a.flac".into(),
        cue_track: None,
        span: None,
        title: "A".into(),
        artist: None,
        album: None,
        album_id,
        duration_ms: 180_000,
        artwork_path: None,
        track_number: number,
        disc_number: disc,
        last_position: 0,
        is_favorite: false,
        rating: 0,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        replaygain_album_gain: None,
        replaygain_album_peak: None,
        replaygain_origin: GainOrigin::Tagged,
    }
}

fn album_track(number: i32) -> TrackSummary {
    numbered(Some(ALBUM), None, Some(number))
}

#[test]
fn album_levels_need_shuffle_off_and_a_neighbour_continuing_the_run() {
    let (two, three, four) = (album_track(2), album_track(3), album_track(4));
    let single = numbered(Some(OTHER_ALBUM), None, Some(1));
    let rows = [
        ("inside a run", false, Some(&two), Some(&four), GainPair::Album),
        ("first of a run", false, Some(&single), Some(&four), GainPair::Album),
        ("last of a run", false, Some(&two), Some(&single), GainPair::Album),
        ("before a step back", false, None, Some(&two), GainPair::Track),
        ("between other albums' tracks", false, Some(&single), Some(&single), GainPair::Track),
        ("with no neighbours", false, None, None, GainPair::Track),
        ("inside a run, shuffled", true, Some(&two), Some(&four), GainPair::Track),
    ];
    for (what, shuffled, before, after, expected) in rows {
        let pair = PlayOrder { shuffled, before, after }.pair_for(&three);

        assert_eq!(pair, expected, "{what}");
    }
}

/// Tracks linked to no album make no run, whatever else they share.
#[test]
fn a_run_stays_on_one_album_id() {
    let rows = [
        ("the same album", Some(ALBUM), Some(ALBUM), GainPair::Album),
        ("another album", Some(ALBUM), Some(OTHER_ALBUM), GainPair::Track),
        ("neither on an album", None, None, GainPair::Track),
        ("only one on an album", None, Some(ALBUM), GainPair::Track),
    ];
    for (what, earlier_album, later_album, expected) in rows {
        let earlier = numbered(earlier_album, None, Some(1));
        let later = numbered(later_album, None, Some(2));
        let order = PlayOrder { shuffled: false, before: Some(&earlier), after: None };

        assert_eq!(order.pair_for(&later), expected, "{what}");
    }
}

#[test]
fn only_a_known_step_back_breaks_a_run() {
    let rows = [
        ("the next track", (Some(1), Some(5)), (Some(1), Some(6)), GainPair::Album),
        ("the same track number", (Some(1), Some(5)), (Some(1), Some(5)), GainPair::Album),
        ("a track back", (Some(1), Some(5)), (Some(1), Some(4)), GainPair::Track),
        ("a track back on no disc", (None, Some(5)), (None, Some(4)), GainPair::Track),
        ("the next disc", (Some(1), Some(12)), (Some(2), Some(1)), GainPair::Album),
        ("a disc back", (Some(2), Some(1)), (Some(1), Some(12)), GainPair::Track),
        ("a lower track missing its disc", (Some(1), Some(5)), (None, Some(4)), GainPair::Album),
        ("no track number", (Some(1), Some(5)), (Some(1), None), GainPair::Album),
    ];
    for (what, (earlier_disc, earlier_number), (later_disc, later_number), expected) in rows {
        let earlier = numbered(Some(ALBUM), earlier_disc, earlier_number);
        let later = numbered(Some(ALBUM), later_disc, later_number);
        let order = PlayOrder { shuffled: false, before: Some(&earlier), after: None };

        assert_eq!(order.pair_for(&later), expected, "{what}");
    }
}

#[test]
fn clamp_rg_preamp_bounds_and_nan() {
    approx(clamp_rg_preamp(0.0), 0.0);
    approx(clamp_rg_preamp(100.0), RG_MAX_PREAMP_DB);
    approx(clamp_rg_preamp(-100.0), RG_MIN_PREAMP_DB);
    approx(clamp_rg_preamp(f32::NAN), 0.0);
}

#[test]
fn rg_mode_u8_round_trip() {
    assert_eq!(RgMode::from_u8(RgMode::Track.to_u8()), RgMode::Track);
    assert_eq!(RgMode::from_u8(RgMode::Album.to_u8()), RgMode::Album);
    assert_eq!(RgMode::from_u8(RgMode::Automatic.to_u8()), RgMode::Automatic);
    // Unknown byte falls back to Album.
    assert_eq!(RgMode::from_u8(99), RgMode::Album);
}

#[test]
fn rg_mode_settings_str_round_trip() {
    assert_eq!(RgMode::from_settings_str(RgMode::Track.as_settings_str()), RgMode::Track);
    assert_eq!(RgMode::from_settings_str(RgMode::Album.as_settings_str()), RgMode::Album);
    assert_eq!(RgMode::from_settings_str(RgMode::Automatic.as_settings_str()), RgMode::Automatic);
    assert_eq!(RgMode::from_settings_str("nonsense"), RgMode::Album);
    assert_eq!(RgMode::default(), RgMode::Album);
}

#[test]
fn shared_setters_bump_generation_and_round_trip() {
    let shared = ReplayGainShared::new();
    let g0 = shared.generation();
    assert!(!shared.enabled());
    assert_eq!(shared.controls().mode, RgMode::Album);
    assert!(shared.controls().prevent_clipping);

    shared.set_enabled(true);
    assert!(shared.enabled());
    assert!(shared.generation() > g0);

    shared.set_mode(RgMode::Track);
    assert_eq!(shared.controls().mode, RgMode::Track);

    shared.set_preamp(6.0);
    approx(shared.controls().preamp_db, 6.0);
    // Out-of-range preamp is clamped on store.
    shared.set_preamp(999.0);
    approx(shared.controls().preamp_db, RG_MAX_PREAMP_DB);

    shared.set_prevent_clipping(false);
    assert!(!shared.controls().prevent_clipping);
}

#[test]
fn is_unity_gain_threshold() {
    assert!(is_unity_gain(1.0));
    assert!(is_unity_gain(1.000_01));
    assert!(!is_unity_gain(1.25));
    assert!(!is_unity_gain(0.5));
}
