//! Tests for the playback monitor's per-tick decision.
//!
//! `evaluate_playing_tick` is the whole of the `Playing` branch: it decides
//! whether this tick starts a crossfade, stages a gapless preload, or does
//! neither. The two are mutually exclusive for a given transition — a crossfade
//! runs the next track on the *other* deck, while a gapless source would sit on
//! this one, behind the outgoing track, and inherit its fade cell.

use std::num::NonZero;
use std::path::Path;
use std::sync::Arc;

use super::*;
use crate::player::engine::fixtures::{test_start, whole_file};
use crate::player::engine::state::PlayerViewModel;
use tunebirch_audio::player::source::audio::{Sample, Shape};
use tunebirch_audio::player::source::decode_ahead;
use tunebirch_core::entities::loudness::GainOrigin;
use tunebirch_core::entities::track::TrackSummary;
use tunebirch_core::error::AppError;
use tunebirch_playback::player::playback::crossfade::CrossfadeSettings;
use tunebirch_playback::player::playback::decks::DECK_COUNT;
use tunebirch_playback::player::playback::output::mixer;
use tunebirch_playback::player::playback::replaygain::TrackReplayGain;
use tunebirch_testkit::ASSETS_DIR;

fn track(id: i64, album: Option<&str>) -> Arc<TrackSummary> {
    Arc::new(TrackSummary {
        id,
        file_path: format!("/music/{id}.mp3"),
        file_name: format!("{id}.mp3"),
        cue_track: None,
        span: None,
        title: format!("Track {id}"),
        artist: None,
        album: album.map(str::to_owned),
        album_id: None,
        duration_ms: 180_000,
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

/// Queue `tracks` with their records in the window, as the window task leaves them.
fn queue_up(state: &mut PlayerState, tracks: Vec<Arc<TrackSummary>>) {
    let ids: Vec<i64> = tracks.iter().map(|track| track.id).collect();
    state.queue.add_tracks(&ids);
    state.window.seat(&ids, tracks);
}

/// Two queued tracks on different albums, playing the first, gapless on.
fn playing_state() -> PlayerState {
    let mut state = PlayerState::default();
    queue_up(&mut state, vec![track(1, Some("A")), track(2, Some("B"))]);
    state.queue.current_index = Some(0);
    state.status = PlaybackStatus::Playing;
    state.source = Some(PlaybackSource::Track(track(1, Some("A"))));
    state.duration_ms = 180_000;
    state.gapless_enabled = true;
    state
}

fn crossfade_off() -> CrossfadeSettings {
    CrossfadeSettings {
        enabled: false,
        duration_ms: 2_000,
        manual: false,
        skip_same_album: true,
        skip_silence: true,
        fade_on_pause: false,
    }
}

fn crossfade_on(duration_ms: u32) -> CrossfadeSettings {
    CrossfadeSettings { enabled: true, duration_ms, ..crossfade_off() }
}

/// A backend with no device lead, so the ear and the pull read alike.
fn backend(position_ms: u64, xf: CrossfadeSettings) -> BackendSnapshot {
    BackendSnapshot {
        clock: DeckClock { heard_ms: position_ms, pulled_ms: position_ms },
        already_preloaded: false,
        crossfading: false,
        asked: AskedAhead { xf, next_needs_reopen: false, music_end: None, music_start: None },
    }
}

/// A backend whose device still holds what was pulled past `heard_ms`.
fn backend_behind(heard_ms: u64, pulled_ms: u64, xf: CrossfadeSettings) -> BackendSnapshot {
    BackendSnapshot { clock: DeckClock { heard_ms, pulled_ms }, ..backend(heard_ms, xf) }
}

/// The position at which `remaining_ms` of the 180 s fixture track are left.
fn at_remaining(remaining_ms: u64) -> u64 {
    180_000 - remaining_ms
}

/// Run one tick, asserting it isn't void. `None` (playback moved off `Playing`)
/// is a separate case with its own test.
fn tick(state: &mut PlayerState, backend: BackendSnapshot) -> Option<PlayingTick> {
    let out = evaluate_playing_tick(state, backend);
    assert!(out.is_some(), "a tick on a playing state must not be void");
    out
}

/// The path of the track this tick staged behind the current one, if any.
fn staged(t: Option<&PlayingTick>) -> Option<&str> {
    t.and_then(|t| t.late_preload.as_ref()).map(|staged| staged.record.file_path.as_str())
}

/// The fade length this tick decided on, if it decided to crossfade.
fn fade_ms(t: Option<&PlayingTick>) -> Option<u64> {
    t.and_then(|t| t.crossfade.as_ref()).map(|d| d.fade_ms)
}

// --- the tick itself -------------------------------------------------------

#[test]
fn a_tick_off_playing_is_void() {
    let mut state = playing_state();
    state.status = PlaybackStatus::Paused;

    assert!(evaluate_playing_tick(&mut state, backend(1_000, crossfade_off())).is_none());
}

/// The backend is read before the state lock, so a stop can land between that read and this.
/// The position it read must not go back over the stop's zero, or play would carry on from it
/// rather than start the track over.
#[test]
fn a_tick_read_before_a_stop_leaves_the_track_at_the_top() {
    let mut state = playing_state();
    state.position_ms = 30_000;
    state.build_stop_actions(0);

    evaluate_playing_tick(&mut state, backend(30_500, crossfade_off()));

    assert_eq!(state.position_ms, 0);
}

#[test]
fn a_normal_tick_publishes_the_position_and_does_nothing_else() {
    let mut state = playing_state();

    let t = tick(&mut state, backend(30_000, crossfade_off()));

    assert_eq!(t.as_ref().map(|t| t.tick.position_ms), Some(30_000));
    assert_eq!(t.as_ref().map(|t| t.tick.duration_ms), Some(180_000));
    assert_eq!(state.position_ms, 30_000);
    assert_eq!(fade_ms(t.as_ref()), None);
    assert_eq!(staged(t.as_ref()), None, "far from the end, nothing to stage");
}

/// A tick and an emit share one stamp, which is how the UI tells the newer of two that reach it out
/// of order: the tick has to outrank the emit before it, and the state has to keep the tick's stamp
/// for the next emit to outrank in turn.
#[test]
fn a_playing_tick_outranks_the_emit_before_it() {
    const EMITTED: u64 = 7;
    let mut state = playing_state();
    state.position_stamp = EMITTED;

    let stamp = tick(&mut state, backend(30_000, crossfade_off())).map(|t| t.tick.stamp);

    assert!(stamp > Some(EMITTED), "the tick carried {stamp:?} after an emit stamped {EMITTED}");
    assert_eq!(stamp, Some(state.position_stamp), "the state kept a stamp other than the tick's");
}

/// Everything published, persisted or reported outward is where the ear is, which is a device's
/// lead behind what the voices have pulled.
#[test]
fn the_tick_publishes_what_the_ear_hears_not_what_was_pulled() {
    let mut state = playing_state();

    let t = tick(&mut state, backend_behind(30_000, 30_080, crossfade_off()));

    assert_eq!(t.as_ref().map(|t| t.tick.position_ms), Some(30_000));
    assert_eq!(state.position_ms, 30_000);
}

/// The preload stages what the voice pulls next, so it times against the pulled clock: an ear still
/// outside the lead window must not hold it back once the pull is inside.
#[test]
fn the_late_preload_times_against_the_pulled_clock() {
    let rows = [
        ("pulled inside the window", PRELOAD_LEAD_MS + 100, PRELOAD_LEAD_MS - 100, true),
        ("pulled outside it", PRELOAD_LEAD_MS - 100, PRELOAD_LEAD_MS + 100, false),
    ];
    for (what, heard_left, pulled_left, stages) in rows {
        let mut state = playing_state();
        let backend =
            backend_behind(at_remaining(heard_left), at_remaining(pulled_left), crossfade_off());

        let t = tick(&mut state, backend);

        assert_eq!(staged(t.as_ref()).is_some(), stages, "{what}");
    }
}

/// The ramp is laid over what the voice pulls next, so it has to land on the track's real end as
/// pulled, not on where the ear still is.
#[test]
fn the_crossfade_times_against_the_pulled_clock() {
    let mut state = playing_state();
    let xf = crossfade_on(2_000);

    let t = tick(&mut state, backend_behind(at_remaining(2_100), at_remaining(1_900), xf));

    assert_eq!(fade_ms(t.as_ref()), Some(1_900));
}

// --- gapless preload -------------------------------------------------------

#[test]
fn the_gapless_preload_stages_the_next_track_near_the_end() {
    let mut state = playing_state();

    let t = tick(&mut state, backend(at_remaining(1_000), crossfade_off()));

    assert_eq!(
        staged(t.as_ref()),
        Some("/music/2.mp3"),
        "within PRELOAD_LEAD_MS of the end, the next track must be staged"
    );
    assert_eq!(fade_ms(t.as_ref()), None, "crossfade is off");
}

#[test]
fn pause_at_track_end_suppresses_the_gapless_preload() {
    let mut state = playing_state();
    // The sleep timer's "End of current track": the track must drain to
    // `EndOfStream`, not `GaplessTransition` (which would already be playing the
    // next one) — that's the only boundary the pause gate can catch.
    state.track_end_stop.sleep_timer = true;

    let t = tick(&mut state, backend(at_remaining(1_000), crossfade_off()));

    assert_eq!(staged(t.as_ref()), None);
    assert_eq!(fade_ms(t.as_ref()), None);
}

#[test]
fn the_timing_editor_s_stop_suppresses_the_gapless_preload() {
    let mut state = playing_state();
    state.track_end_stop.timing_editor = true;

    let t = tick(&mut state, backend(at_remaining(1_000), crossfade_off()));

    assert_eq!(staged(t.as_ref()), None);
}

/// A crossfade starts the next track before this one ends, so the stop would never come.
#[test]
fn a_stop_at_the_track_s_end_blocks_the_crossfade() {
    let mut state = playing_state();
    state.track_end_stop.timing_editor = true;

    let t = tick(&mut state, backend(at_remaining(1_900), crossfade_on(2_000)));

    assert_eq!(fade_ms(t.as_ref()), None);
}

#[test]
fn a_zero_position_read_never_stages_a_preload() {
    let mut state = playing_state();

    // A deck reads 0 until it has been pulled for its new source, which would
    // otherwise read as a whole track's worth of remaining time.
    let t = tick(&mut state, backend(0, crossfade_off()));

    assert_eq!(staged(t.as_ref()), None);
}

// --- crossfade vs gapless: the mutual exclusion -----------------------------

#[test]
fn an_eligible_crossfade_suppresses_the_gapless_preload() {
    let mut state = playing_state();

    // Inside the preload window, but this transition belongs to the crossfade
    // path — so the preload must not fire, whatever the timing says.
    let t = tick(&mut state, backend(at_remaining(1_400), crossfade_on(2_000)));

    assert_eq!(
        staged(t.as_ref()),
        None,
        "a gapless source would sit on the outgoing deck and inherit its fade cell"
    );
}

#[test]
fn a_crossfade_shorter_than_the_preload_lead_still_fires() {
    let mut state = playing_state();
    let xf = crossfade_on(crossfade::MIN_CROSSFADE_MS);

    // The regression this guards: the preload window (1.5 s) is *wider* than a
    // 1 s crossfade. Gating the preload on the timing-dependent predicate would
    // let it fire first here, set `gapless_pending`, and then permanently block
    // the crossfade via its own `!gapless_pending` gate.
    let early = tick(&mut state, backend(at_remaining(1_400), xf));
    assert_eq!(staged(early.as_ref()), None, "the preload must stay suppressed");
    assert_eq!(fade_ms(early.as_ref()), None, "too early for a 1 s fade");

    let t = tick(&mut state, backend(at_remaining(900), xf));

    // The ramp lands on the real track end, not on the configured duration.
    assert_eq!(fade_ms(t.as_ref()), Some(900));
    assert_eq!(
        t.as_ref().and_then(|t| t.crossfade.as_ref()?.track_id),
        Some(1),
        "the decision carries the OUTGOING track's id"
    );
    assert_eq!(
        t.as_ref().and_then(|t| t.crossfade.as_ref()).map(|d| d.position_ms),
        Some(at_remaining(900))
    );
}

#[test]
fn a_same_album_transition_stays_gapless() {
    let mut state = playing_state();
    // Both tracks on album "A": the default `skip_same_album` keeps
    // continuous-mix albums seamless.
    state.queue.clear();
    queue_up(&mut state, vec![track(1, Some("A")), track(2, Some("A"))]);
    state.queue.current_index = Some(0);

    let t = tick(&mut state, backend(at_remaining(1_000), crossfade_on(2_000)));

    assert_eq!(fade_ms(t.as_ref()), None, "same album, so no crossfade");
    assert_eq!(
        staged(t.as_ref()),
        Some("/music/2.mp3"),
        "and the gapless preload takes over instead"
    );
}

#[test]
fn a_crossfade_in_flight_blocks_both_paths() {
    let mut state = playing_state();
    let mut snap = backend(at_remaining(1_000), crossfade_on(2_000));
    snap.crossfading = true;

    let t = tick(&mut state, snap);

    assert_eq!(fade_ms(t.as_ref()), None, "one overlap at a time");
    assert_eq!(staged(t.as_ref()), None);
}

#[test]
fn a_staged_gapless_source_blocks_the_crossfade() {
    let mut state = playing_state();
    let mut snap = backend(at_remaining(1_500), crossfade_on(2_000));
    snap.already_preloaded = true;

    let t = tick(&mut state, snap);

    // The staged source shares the deck's fade cell, so it would inherit the
    // outgoing ramp. `begin_crossfade` debug-asserts this can't happen.
    assert_eq!(fade_ms(t.as_ref()), None);
    assert_eq!(staged(t.as_ref()), None, "already staged");
}

#[test]
fn the_last_track_neither_crossfades_nor_preloads() {
    let mut state = playing_state();
    state.queue.clear();
    queue_up(&mut state, vec![track(1, Some("A"))]);
    state.queue.current_index = Some(0);

    let t = tick(&mut state, backend(at_remaining(1_000), crossfade_on(2_000)));

    assert_eq!(fade_ms(t.as_ref()), None);
    assert_eq!(staged(t.as_ref()), None);
}

/// No fade can cross a reopen, so a next track the output reopens for drains to its end instead,
/// and the tick still offers the preload, which the backend refuses for the same reason. Without
/// the reopen the crossfade takes the transition as before, and with crossfade off the reopen
/// changes nothing.
#[test]
fn a_next_track_the_output_reopens_for_is_never_crossfaded_into() {
    let rows = [
        ("crossfade on, a reopen ahead", crossfade_on(2_000), true, None, Some("/music/2.mp3")),
        ("crossfade on, no reopen", crossfade_on(2_000), false, Some(1_000), None),
        ("crossfade off, a reopen ahead", crossfade_off(), true, None, Some("/music/2.mp3")),
    ];
    for (what, xf, next_needs_reopen, expected_fade, expected_staged) in rows {
        let mut state = playing_state();
        let mut snapshot = backend(at_remaining(1_000), xf);
        snapshot.asked.next_needs_reopen = next_needs_reopen;

        let t = tick(&mut state, snapshot);

        assert_eq!(
            (fade_ms(t.as_ref()), staged(t.as_ref())),
            (expected_fade, expected_staged),
            "{what}"
        );
    }
}

/// A next whose record the window lacks is no next yet: neither the stage nor the fade can wait on
/// a fetch, and the next poll asks again. Both rows sit inside their window.
#[test]
fn a_next_the_window_lacks_is_neither_staged_nor_faded_into() {
    let rows = [("crossfade off", crossfade_off()), ("crossfade on", crossfade_on(2_000))];
    for (what, xf) in rows {
        let mut state = playing_state();
        state.window.seat(&[1], std::iter::empty());

        let t = tick(&mut state, backend(at_remaining(1_000), xf));

        assert_eq!((fade_ms(t.as_ref()), staged(t.as_ref())), (None, None), "{what}");
    }
}

// --- where the music ends and starts ---------------------------------------

/// Playing track 1, on album "A", with `next` queued behind it.
fn playing_before(next: Arc<TrackSummary>) -> PlayerState {
    let mut state = playing_state();
    state.queue.clear();
    queue_up(&mut state, vec![track(1, Some("A")), next]);
    state.queue.current_index = Some(0);
    state
}

/// The ids of the tracks `t` hands the next poll to scan, outgoing then incoming.
fn fade_track_ids(t: Option<&PlayingTick>) -> Option<(i64, i64)> {
    t.and_then(|t| t.fade_tracks.as_ref()).map(|tracks| (tracks.outgoing.id, tracks.incoming.id))
}

/// Handed out from mid-track, so a scan has landed by the fade, and only where a fade joins the
/// two: a transition no fade makes costs no decode.
#[test]
fn the_tracks_to_scan_are_handed_out_only_while_a_crossfade_is_eligible() {
    let rows = [
        ("onto another album", track(2, Some("B")), crossfade_on(2_000), Some((1, 2))),
        ("with crossfade off", track(2, Some("B")), crossfade_off(), None),
        ("onto the same album", track(2, Some("A")), crossfade_on(2_000), None),
    ];
    for (what, next, xf, expected) in rows {
        let mut state = playing_before(next);

        let t = tick(&mut state, backend(60_000, xf));

        assert_eq!(fade_track_ids(t.as_ref()), expected, "{what}");
    }
}

/// Another track's end, asked about before a start, would otherwise time this one's fade.
#[test]
fn a_music_end_times_the_fade_only_for_the_track_it_was_found_on() {
    const MUSIC_END: u64 = 170_000;
    let rows = [
        ("this track's", Some(MusicEnd { track_id: 1, at_ms: MUSIC_END }), Some(1_800)),
        ("another track's", Some(MusicEnd { track_id: 2, at_ms: MUSIC_END }), None),
        ("none found", None, None),
    ];
    for (what, music_end, expected) in rows {
        let mut state = playing_state();
        let mut snapshot = backend(MUSIC_END - 1_800, crossfade_on(2_000));
        snapshot.asked.music_end = music_end;

        let t = tick(&mut state, snapshot);

        assert_eq!(fade_ms(t.as_ref()), expected, "{what}");
    }
}

#[test]
fn the_decision_carries_where_the_next_tracks_music_starts() {
    let mut state = playing_state();
    let start = MusicStart { track_id: 2, at_ms: 8_000 };
    let mut snapshot = backend(at_remaining(1_000), crossfade_on(2_000));
    snapshot.asked.music_start = Some(start);

    let t = tick(&mut state, snapshot);

    let carried = t.as_ref().and_then(|t| t.crossfade.as_ref()).and_then(|d| d.incoming_start);
    assert_eq!(carried, Some(start));
}

// --- a long pause giving an exclusive device back --------------------------

/// The polls up to and including the first that answers due, or `None` past a hold and a half.
fn polls_until_due(watch: &mut PauseWatch) -> Option<u64> {
    (1..=RELEASE_AFTER_N_TICKS * 3 / 2).find(|_| watch.due(true))
}

#[test]
fn a_held_pause_is_due_on_the_poll_that_completes_the_hold() {
    let mut watch = PauseWatch::default();

    let due_after = polls_until_due(&mut watch);

    assert_eq!(due_after, Some(RELEASE_AFTER_N_TICKS));
}

/// The state machine can turn a release down, a seek having landed in the gap, so the count starts
/// over once it answers and asks again a whole hold later rather than never.
#[test]
fn a_release_turned_down_is_asked_for_again_a_whole_hold_later() {
    let mut watch = PauseWatch::default();
    let _first = polls_until_due(&mut watch);

    let due_after = polls_until_due(&mut watch);

    assert_eq!(due_after, Some(RELEASE_AFTER_N_TICKS));
}

/// A play in between ends the hold, so two pauses either side of it never add up to one.
#[test]
fn a_poll_that_is_not_holding_starts_the_count_over() {
    let mut watch = PauseWatch::default();
    for _ in 1..RELEASE_AFTER_N_TICKS {
        watch.due(true);
    }
    watch.due(false);

    let due_after = polls_until_due(&mut watch);

    assert_eq!(due_after, Some(RELEASE_AFTER_N_TICKS));
}

/// The device-free mixer's shape. Nothing listens, so any a converter accepts will do.
fn device_shape() -> Shape {
    Shape {
        channels: NonZero::new(2).unwrap_or(NonZero::<u16>::MIN),
        rate: NonZero::new(44_100).unwrap_or(NonZero::<u32>::MIN),
    }
}

/// A seek while paused moves the state at once and sends the deck its swap without waiting for it
/// to land. A release in that gap must not take the deck's old reading for where to resume.
#[tokio::test]
async fn a_release_never_writes_back_the_position_a_seek_moved_off() -> Result<(), AppError> {
    const SEEK_MS: u64 = 700;
    let fixture = whole_file(&Path::new(ASSETS_DIR).join("silence.wav").to_string_lossy());
    let (mixer, mut pull) = mixer::pair(DECK_COUNT, device_shape());
    let engine =
        PlaybackEngine::new(&mixer, tokio::runtime::Handle::current(), decode_ahead::DEPTH)?;
    engine.play_media(&test_start(fixture.clone(), TrackReplayGain::default()))?;
    let mut block: Vec<Sample> = vec![0.0; 4_096];
    pull.fill(&mut block);
    engine.pause();
    engine.seek(&fixture, SEEK_MS, TrackReplayGain::default());
    let paused =
        PlayerState { status: PlaybackStatus::Paused, position_ms: SEEK_MS, ..playing_state() };
    let (handle, sinks, _published) = seated(paused);

    release_paused_track(&engine, &handle, &sinks);

    assert_eq!(lock_state(&handle).position_ms, SEEK_MS);
    Ok(())
}

// --- A natural end ---------------------------------------------------------

/// Playing the last of [`playing_state`]'s two tracks, so its end is the end of the queue.
fn playing_the_last_track() -> PlayerState {
    let mut state = playing_state();
    state.queue.current_index = Some(1);
    state.source = Some(PlaybackSource::Track(track(2, Some("B"))));
    state
}

/// A monitor over an engine with nothing on its decks, which reads as a track run dry. With no
/// device under it the lead is zero, so the monitor's wait for the device is a yield.
fn monitor_on_a_dry_deck(
    state: PlayerState,
) -> Result<(Monitor, Arc<PlayerStateHandle>), AppError> {
    let (mixer, _pull) = mixer::pair(DECK_COUNT, device_shape());
    let engine =
        PlaybackEngine::new(&mixer, tokio::runtime::Handle::current(), decode_ahead::DEPTH)?;
    let (handle, sinks, _published) = seated(state);
    // The monitor reads the status through the mirror only an emit stores.
    with_state_emit(&handle, &sinks, |_| ());
    let player_state = Arc::new(handle);
    let save: SnapshotSink =
        Arc::new(|_snapshot| -> Pin<Box<dyn Future<Output = ()> + Send>> { Box::pin(async {}) });
    let monitor = Monitor::new(PlaybackMonitorContext {
        shutdown_token: CancellationToken::new(),
        player_state: Arc::clone(&player_state),
        engine: Arc::new(engine),
        sinks: Arc::new(sinks),
        position_tx: watch::channel(None).0,
        signal_path_tx: watch::channel(None).0,
        save,
    });
    Ok((monitor, player_state))
}

/// The monitor waits out the device's lead before acting on a dry deck, and a pause landing in
/// that wait has to keep the track rather than end the queue under it.
#[tokio::test]
async fn a_pause_landing_during_the_wait_keeps_the_track() -> Result<(), AppError> {
    let paused = PlayerState { status: PlaybackStatus::Paused, ..playing_the_last_track() };
    let (monitor, handle) = monitor_on_a_dry_deck(paused)?;

    monitor.end_of_stream().await;

    assert_eq!(lock_state(&handle).status, PlaybackStatus::Paused);
    Ok(())
}

/// The check after the wait can't be stricter than the end it guards: one that never passes leaves
/// playback stuck at the end of every track.
#[tokio::test]
async fn a_track_run_dry_while_playing_still_ends_the_queue() -> Result<(), AppError> {
    let (monitor, handle) = monitor_on_a_dry_deck(playing_the_last_track())?;

    monitor.end_of_stream().await;

    assert_eq!(lock_state(&handle).status, PlaybackStatus::Stopped);
    Ok(())
}

// --- Live sources ----------------------------------------------------------

/// A station playing over the same two-track queue, which stays untouched underneath it. Both
/// decisions below are per-*track* transitions, so a queue with somewhere to go is exactly what
/// makes the assertions mean something.
fn playing_a_station() -> PlayerState {
    playing_station_named("Example FM")
}

/// [`playing_a_station`] with the station's name chosen, for the one case that has to pick its
/// own toast out of a process-wide queue.
fn playing_station_named(name: &str) -> PlayerState {
    let mut state = playing_state();
    let (generation, _actions) =
        state.build_station_connecting_actions(crate::player::engine::fixtures::test_station(name));
    let _started = state.build_station_connected_actions(generation);
    state
}

/// A crossfade ramps between two tracks and a gapless preload stages the next one. A live source
/// has neither a next nor an end, so both gates have to be answered before they are asked — the
/// position would otherwise sit deep inside the trigger window of a duration that means nothing.
#[test]
fn a_live_source_neither_crossfades_nor_preloads() {
    let mut state = playing_a_station();
    let mut xf = crossfade_on(4_000);
    xf.manual = true;

    let out = tick(&mut state, backend(at_remaining(1_000), xf));

    assert!(
        out.as_ref().is_some_and(|t| t.crossfade.is_none()),
        "a station has nothing to fade into"
    );
    assert_eq!(staged(out.as_ref()), None, "a station has nothing to stage behind it");
}

#[test]
fn a_live_source_still_publishes_its_elapsed_time() {
    let mut state = playing_a_station();

    let out = tick(&mut state, backend(12_345, crossfade_off()));

    assert_eq!(out.as_ref().map(|t| t.tick.position_ms), Some(12_345));
    assert_eq!(state.position_ms, 12_345);
    // Elapsed listening time, not a fraction of anything: a live stream has no length.
    assert_eq!(out.as_ref().map(|t| t.tick.duration_ms), Some(0));
}

// --- The live-stream reconcile ---------------------------------------------

/// A handle seated on a state, plus a receiver on the view-model sink, which is the only way to
/// see whether a tick published anything.
fn seated(
    state: PlayerState,
) -> (PlayerStateHandle, PlayerSinks, watch::Receiver<Option<PlayerViewModel>>) {
    let handle = PlayerStateHandle::default();
    *lock_state(&handle) = state;
    let (view_model, published) = watch::channel(None);
    let (queue, _) = watch::channel(None);
    let (awaited_start, _) = watch::channel(None);
    let sinks = PlayerSinks { view_model, queue, media_controls: None, awaited_start };
    (handle, sinks, published)
}

/// The whole reason the change checks exist. A station that is playing happily changes neither
/// its buffering flag nor its title, and the monitor runs twice a second: republishing the view
/// model on every one of those ticks rebuilds it for nothing.
#[test]
fn a_station_with_nothing_to_report_publishes_nothing() {
    let stream = StreamShared::new();
    let (handle, sinks, published) = seated(playing_a_station());
    let mut last_generation = stream.title_generation();

    reconcile_live_stream(&stream, &handle, &sinks, &mut last_generation);

    assert_eq!(published.has_changed().ok(), Some(false));
}

/// A new title is the one thing a station changes on its own that the user can see, and it
/// arrives on the feed thread with no way to reach the state lock from there. The generation is
/// how this tick learns of it.
#[test]
fn a_moved_title_generation_publishes_the_station_again() {
    let stream = StreamShared::new();
    let (handle, sinks, published) = seated(playing_a_station());
    // A generation the stream has never held, standing in for a title that landed since the last
    // tick read one.
    let mut last_generation = stream.title_generation().wrapping_sub(1);

    reconcile_live_stream(&stream, &handle, &sinks, &mut last_generation);

    assert_eq!(published.has_changed().ok(), Some(true));
    assert_eq!(last_generation, stream.title_generation(), "the tick has to record what it saw");
}

/// The buffering flag is the other half, and it moves in both directions: a station that has
/// recovered has to have the indicator taken off it, not just put on.
#[test]
fn a_station_that_stopped_buffering_has_the_flag_cleared() {
    let stream = StreamShared::new();
    let mut state = playing_a_station();
    if let Some(station) = state.station_mut() {
        Arc::make_mut(station).buffering = true;
    }
    let (handle, sinks, published) = seated(state);
    let mut last_generation = stream.title_generation();

    reconcile_live_stream(&stream, &handle, &sinks, &mut last_generation);

    assert_eq!(published.has_changed().ok(), Some(true));
    assert_eq!(
        lock_state(&handle).station().map(|s| s.buffering),
        Some(false),
        "the stream is not buffering, so neither is the station the UI paints",
    );
}

/// The generation is only how this tick learns that a title landed; the text is what the user
/// reads. Its sibling above pins the publish and the generation it recorded, so dropping the
/// assignment leaves every case here green while the station goes on announcing whatever it was
/// called when it started.
#[test]
fn a_new_title_reaches_the_station_the_ui_paints() {
    let stream = StreamShared::new();
    let (handle, sinks, _published) = seated(playing_a_station());
    let mut last_generation = stream.title_generation();
    stream.set_title(Some("Night Bus".to_owned()));

    reconcile_live_stream(&stream, &handle, &sinks, &mut last_generation);

    assert_eq!(
        lock_state(&handle).station().and_then(|s| s.live_title.clone()).as_deref(),
        Some("Night Bus"),
    );
}

/// A cleared title is a title change, and the feed thread reports one the same way it reports a
/// new song. The narrowing this reads as an invitation to — asking `stream.title()` for a `Some`
/// and assigning only that — leaves the last song on screen for the rest of the session, which
/// looks like a station that never changes track rather than one that stopped saying.
#[test]
fn a_station_that_stops_announcing_has_its_title_cleared() {
    let stream = StreamShared::new();
    let mut state = playing_a_station();
    if let Some(station) = state.station_mut() {
        Arc::make_mut(station).live_title = Some("Night Bus".to_owned());
    }
    let (handle, sinks, _published) = seated(state);
    let mut last_generation = stream.title_generation();
    stream.set_title(None);

    reconcile_live_stream(&stream, &handle, &sinks, &mut last_generation);

    assert_eq!(lock_state(&handle).station().and_then(|s| s.live_title.clone()), None);
}

// --- The station that gave up ----------------------------------------------

/// A station that stops broadcasting is otherwise silence with no explanation, and the toast names
/// the station rather than describing the failure: the name is what the user chose, and by the
/// time this fires the state is about to forget it. Nothing tuned means nothing to name, so that
/// arm has to stay quiet rather than raise an empty toast.
///
/// One test over both arms because the bridge is a process-wide `OnceLock` and the first `init` in
/// a binary owns delivery.
///
/// It asserts the **whole** drain rather than filtering to its own sentinel, which is where it
/// parts company with `utils::toast`'s suite one crate down. A filter cannot see the arm this test
/// is half about: a version that toasts unconditionally raises an empty detail for the state with
/// no station, the filter drops it, and the case passes against the mutation it exists for.
/// Nothing else in this binary raises a toast, so the exact assertion is the stronger one; the day
/// something does, it fails here, which is the right place to decide how the two coexist.
#[test]
fn a_station_that_gave_up_is_named_in_the_toast_and_nothing_else_raises_one()
-> Result<(), Box<dyn std::error::Error>> {
    const SENTINEL: &str = "Sentinel Sender FM";

    let Some(mut toasts) = tunebirch_core::utils::toast::init() else {
        return Err("the toast bridge was already claimed: this must be the only test in the \
                    binary that installs it"
            .into());
    };

    let handle = PlayerStateHandle::default();
    *lock_state(&handle) = playing_station_named(SENTINEL);
    notify_station_ended(&handle);

    *lock_state(&handle) = playing_state();
    notify_station_ended(&handle);

    let raised: Vec<(tunebirch_core::utils::toast::ToastKind, String)> =
        std::iter::from_fn(|| toasts.try_recv().ok())
            .map(|request| (request.kind, request.detail))
            .collect();
    assert_eq!(
        raised,
        [(tunebirch_core::utils::toast::ToastKind::PlaybackFailed, SENTINEL.to_owned())],
        "one toast, naming the station, and none at all for the state with no station in it"
    );
    Ok(())
}

/// The seed is the half of the rate limiter worth holding, and it is only assertable because
/// `SecondGate` carries it: a bare counter starting at `0` reads position 0 as already
/// published, and the now-playing bar shows nothing until the track crosses one second.
#[test]
fn the_first_tick_of_a_track_publishes_before_any_second_boundary() {
    assert!(SecondGate::default().admits(0));
}

#[test]
fn two_ticks_inside_one_second_publish_once() {
    let mut gate = SecondGate::default();
    assert!(gate.admits(4_000));
    assert!(!gate.admits(4_500), "the poll rate is twice what the UI can render");
}

#[test]
fn crossing_a_second_boundary_publishes_again() {
    let mut gate = SecondGate::default();
    assert!(gate.admits(4_500));
    assert!(gate.admits(5_000));
}

/// A seek lands wherever the user dropped the thumb, so the gate has to answer on the second
/// having *moved* rather than advanced. Comparing with `>` leaves the labels stale until
/// playback catches back up to where it was.
#[test]
fn a_seek_backwards_publishes_rather_than_waiting_for_the_old_second() {
    let mut gate = SecondGate::default();
    assert!(gate.admits(90_000));
    assert!(gate.admits(10_000));
}
