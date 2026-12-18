use std::sync::Arc;

use super::{DetectorState, Effect, NOW_PLAYING_AFTER_MS, SEEK_GUARD_MS};
use tunebirch_core::entities::loudness::GainOrigin;
use tunebirch_core::entities::track::TrackSummary;
use tunebirch_engine::player::engine::fixtures::test_view_model;
use tunebirch_engine::player::engine::state::{PlayerViewModel, PositionTick};
use tunebirch_engine::player::engine::types::PlaybackStatus;

/// UNIX-seconds "now" at each play's start; every scrobble should carry it as its
/// timestamp.
const START: i64 = 1_000;

/// Only `id` and `duration_ms` matter to the detector.
fn summary(id: i64, duration_ms: i64) -> Arc<TrackSummary> {
    Arc::new(TrackSummary {
        id,
        file_path: String::new(),
        file_name: String::new(),
        cue_track: None,
        span: None,
        title: String::new(),
        artist: None,
        album: None,
        album_id: None,
        duration_ms,
        artwork_path: None,
        track_number: None,
        disc_number: None,
        last_position: 0,
        is_favorite: false,
        rating: 0,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        replaygain_album_gain: None,
        replaygain_album_peak: None,
        replaygain_origin: GainOrigin::Tagged,
    })
}

/// A view model with `status` and an optional current track at position 0.
fn vm(status: PlaybackStatus, current_track: Option<Arc<TrackSummary>>) -> PlayerViewModel {
    PlayerViewModel { status, ..test_view_model(current_track, None, 0) }
}

fn tick(position_ms: u64, duration_ms: u64) -> PositionTick {
    PositionTick { position_ms, duration_ms, stamp: 0 }
}

/// Plays from 0 to `target_ms` in steps the seek guard counts, returning what they emitted.
fn play_to(d: &mut DetectorState, target_ms: u64, duration_ms: u64, now: i64) -> Vec<Effect> {
    let mut effects = Vec::new();
    let mut p = 0;
    while p < target_ms {
        p = (p + SEEK_GUARD_MS).min(target_ms);
        effects.extend(d.on_position(&tick(p, duration_ms), now));
    }
    effects
}

fn now_playing_count(effects: &[Effect]) -> usize {
    effects.iter().filter(|e| matches!(e, Effect::NowPlaying { .. })).count()
}

#[test]
fn now_playing_waits_for_played_time() {
    let mut d = DetectorState::new();
    let started =
        d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START);
    let played = play_to(&mut d, NOW_PLAYING_AFTER_MS, 180_000, START);

    assert_eq!(started, [] as [Effect; 0]);
    assert_eq!(played, vec![Effect::NowPlaying { track_id: 1 }]);
}

/// A burst of skips plays each song it passes for less than the wait.
#[test]
fn a_play_short_of_the_wait_sends_no_now_playing() {
    let mut d = DetectorState::new();
    d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START);

    let played = play_to(&mut d, NOW_PLAYING_AFTER_MS - 1, 180_000, START);

    assert_eq!(played, [] as [Effect; 0]);
}

/// Ticks keep a fixed period from wherever playback started, so the one past the wait rarely
/// lands on it.
#[test]
fn now_playing_goes_out_on_the_tick_that_passes_the_wait() {
    let mut d = DetectorState::new();
    d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START);
    play_to(&mut d, 4_800, 180_000, START);

    let passed = d.on_position(&tick(5_300, 180_000), START);

    assert_eq!(passed, vec![Effect::NowPlaying { track_id: 1 }]);
}

/// A restored track resumes at its saved position, a jump from 0 small enough to pass the seek
/// guard.
#[test]
fn a_resumed_play_counts_its_played_time_from_where_it_resumed() {
    let mut d = DetectorState::new();
    let resumed = PlayerViewModel {
        position_ms: 4_500,
        ..vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))
    };
    d.on_view_model(Some(&resumed), START);

    let half_a_second_in = d.on_position(&tick(5_000, 180_000), START);

    assert_eq!(half_a_second_in, [] as [Effect; 0]);
}

#[test]
fn normal_play_then_track_change_scrobbles() {
    let mut d = DetectorState::new();
    d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START);
    play_to(&mut d, 95_000, 180_000, START); // past the 90 s (half) threshold

    let changed =
        d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(2, 200_000)))), 500_000);
    assert_eq!(changed, vec![Effect::Scrobble { track_id: 1, timestamp: START }]);
}

#[test]
fn skip_before_threshold_does_not_scrobble() {
    let mut d = DetectorState::new();
    d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START);
    play_to(&mut d, 40_000, 180_000, START); // below 90 s

    let changed =
        d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(2, 200_000)))), 100_000);
    assert_eq!(changed, [] as [Effect; 0]);
}

#[test]
fn skip_just_past_threshold_scrobbles() {
    let mut d = DetectorState::new();
    d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START);
    play_to(&mut d, 92_000, 180_000, START); // barely over 90 s

    let changed =
        d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(2, 200_000)))), 100_000);
    assert_eq!(changed, vec![Effect::Scrobble { track_id: 1, timestamp: START }]);
}

#[test]
fn a_seek_past_the_bar_is_not_counted_as_played_time() {
    let mut d = DetectorState::new();
    d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START);
    play_to(&mut d, 40_000, 180_000, START); // real play, below threshold
    d.on_position(&tick(175_000, 180_000), START);

    let changed =
        d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(2, 200_000)))), 300_000);
    assert_eq!(changed, [] as [Effect; 0]);
}

#[test]
fn a_paused_frozen_position_does_not_accumulate() {
    let mut d = DetectorState::new();
    d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START);
    play_to(&mut d, 85_000, 180_000, START); // just below 90 s
    for _ in 0..50 {
        d.on_position(&tick(85_000, 180_000), START);
    }

    let changed =
        d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(2, 200_000)))), 500_000);
    assert_eq!(changed, [] as [Effect; 0]);
}

#[test]
fn a_restart_scrobbles_the_prior_play_and_now_plays_again() {
    let mut d = DetectorState::new();
    d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START);
    play_to(&mut d, 95_000, 180_000, START); // qualified

    let restart = d.on_position(&tick(0, 180_000), 300_000); // position dropped to 0
    assert_eq!(restart, vec![Effect::Scrobble { track_id: 1, timestamp: START }]);

    // The replay now-plays again, and the stop must not scrobble the prior play twice.
    let replayed = play_to(&mut d, 10_000, 180_000, 300_000);
    assert_eq!(replayed, vec![Effect::NowPlaying { track_id: 1 }]);
    let stopped = d.on_view_model(Some(&vm(PlaybackStatus::Stopped, None)), 400_000);
    assert_eq!(stopped, [] as [Effect; 0]);
}

#[test]
fn a_restart_before_threshold_does_not_scrobble() {
    let mut d = DetectorState::new();
    d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START);
    play_to(&mut d, 20_000, 180_000, START); // below threshold

    let restart = d.on_position(&tick(0, 180_000), 300_000);
    assert_eq!(restart, [] as [Effect; 0]);
}

#[test]
fn republishes_of_the_same_track_now_play_only_once() {
    let mut d = DetectorState::new();
    let mut plays = now_playing_count(
        &d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START),
    );
    // Same-id republishes send nothing; the played time alone fires it, once.
    plays += now_playing_count(
        &d.on_view_model(Some(&vm(PlaybackStatus::Paused, Some(summary(1, 180_000)))), START),
    );
    plays += now_playing_count(
        &d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START),
    );
    plays += now_playing_count(
        &d.on_view_model(Some(&vm(PlaybackStatus::Loading, Some(summary(1, 180_000)))), START),
    );
    plays += now_playing_count(&play_to(&mut d, 10_000, 180_000, START));
    assert_eq!(plays, 1);
}

#[test]
fn a_stop_finalizes_the_current_play() {
    let mut d = DetectorState::new();
    d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START);
    play_to(&mut d, 95_000, 180_000, START);

    let stopped =
        d.on_view_model(Some(&vm(PlaybackStatus::Stopped, Some(summary(1, 180_000)))), 300_000);
    assert_eq!(stopped, vec![Effect::Finalize { track_id: 1, timestamp: START }]);
}

#[test]
fn shutdown_finalizes_the_current_play() {
    let mut d = DetectorState::new();
    d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 180_000)))), START);
    play_to(&mut d, 95_000, 180_000, START);

    assert_eq!(d.on_shutdown(), vec![Effect::Finalize { track_id: 1, timestamp: START }]);
}

#[test]
fn a_track_under_thirty_seconds_never_scrobbles() {
    let mut d = DetectorState::new();
    d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(1, 20_000)))), START);
    play_to(&mut d, 20_000, 20_000, START); // played in full

    let changed =
        d.on_view_model(Some(&vm(PlaybackStatus::Playing, Some(summary(2, 200_000)))), 100_000);
    assert_eq!(changed, [] as [Effect; 0]);
}
