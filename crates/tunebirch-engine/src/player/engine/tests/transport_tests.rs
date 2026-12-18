//! How a start is decided and then kept: the pair Automatic `ReplayGain` reads off the track's
//! neighbours, and where a crossfade starts it past its leading silence.

use super::*;
use tunebirch_core::entities::loudness::GainOrigin;
use tunebirch_playback::player::playback::crossfade::MusicStart;

const ALBUM: i64 = 10;
const OTHER_ALBUM: i64 = 20;

/// Where the scan found the second track's music starting.
const MUSIC_START_MS: u64 = 8_000;

fn track(id: i64, album_id: i64, number: i32) -> Arc<TrackSummary> {
    Arc::new(TrackSummary {
        id,
        file_path: format!("/music/{id}.flac"),
        file_name: format!("{id}.flac"),
        cue_track: None,
        span: None,
        title: format!("Track {id}"),
        artist: None,
        album: None,
        album_id: Some(album_id),
        duration_ms: 180_000,
        artwork_path: None,
        track_number: Some(number),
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

/// Tracks 1 to 3 of an album in order, then track 4 off another, every record held and nothing
/// started.
fn an_album_then_a_single() -> PlayerState {
    let tracks =
        vec![track(1, ALBUM, 1), track(2, ALBUM, 2), track(3, ALBUM, 3), track(4, OTHER_ALBUM, 1)];
    let ids: Vec<i64> = tracks.iter().map(|track| track.id).collect();
    let mut state = PlayerState::default();
    state.queue.add_tracks(&ids);
    state.window.seat(&ids, tracks);
    state
}

/// Seats `row` and starts its track, as a pick from the queue panel does.
fn start_row(state: &mut PlayerState, row: usize) -> Vec<PlayerAction> {
    state.queue.seat(row);
    let Some(id) = state.queue.id_at(row) else {
        return Vec::new();
    };
    state.start_queued(id, false, 0)
}

/// The window as the window task leaves it around the current row, every other record dropped.
fn refit_window(state: &mut PlayerState) {
    let wanted = state.queue.window_ids();
    state.window.seat(&wanted, std::iter::empty());
}

/// Shuffle turned on under track 2, which leads the new order.
fn shuffle_under_track_two(state: &mut PlayerState) {
    state.queue.apply_shuffle_order(&[1, 0, 2, 3]);
}

/// Paused long enough for the deck to give its device back.
fn released(state: &mut PlayerState) {
    state.build_pause_actions(0);
    let track_id = state.current_track().map_or(0, |track| track.id);
    let at = state.position_ms;
    state.build_release_actions(ReleaseDecision { track_id, position_ms: at, resume_ms: at });
}

/// The crossfade the monitor decides against what `state` plays now.
fn crossfade(state: &mut PlayerState, incoming_start: Option<MusicStart>) -> Vec<PlayerAction> {
    let decision = CrossfadeDecision {
        fade_ms: 2_000,
        track_id: state.current_track().map(|track| track.id),
        position_ms: state.position_ms,
        incoming_start,
    };
    state.build_crossfade_actions(decision)
}

/// The pair the start or seek among `actions` baked.
fn baked_pair(actions: &[PlayerAction]) -> Option<GainPair> {
    actions.iter().find_map(|action| match action {
        PlayerAction::PlayMedia(start) | PlayerAction::BeginCrossfade { start, .. } => {
            Some(start.replaygain.automatic)
        }
        PlayerAction::Seek { replaygain, .. } => Some(replaygain.automatic),
        _ => None,
    })
}

// --- Automatic ReplayGain's pair ---

type Decide = fn(&mut PlayerState) -> Option<GainPair>;

/// Every way onto a track reads its neighbours and the shuffle flag.
#[test]
fn a_start_takes_album_levels_only_inside_an_album_run_in_order() {
    let rows: [(&str, Decide, GainPair); 6] = [
        ("a pick inside the run", |s| baked_pair(&start_row(s, 1)), GainPair::Album),
        ("a pick of the single after it", |s| baked_pair(&start_row(s, 3)), GainPair::Track),
        (
            "a Next under a shuffle that kept the album's order",
            |s| {
                start_row(s, 0);
                s.queue.apply_shuffle_order(&[0, 1, 2, 3]);
                baked_pair(&s.build_next_actions())
            },
            GainPair::Track,
        ),
        (
            "Previous from the single back into the run",
            |s| {
                start_row(s, 3);
                refit_window(s);
                baked_pair(&s.build_previous_actions())
            },
            GainPair::Album,
        ),
        (
            "a crossfade into the run",
            |s| {
                start_row(s, 0);
                baked_pair(&crossfade(s, None))
            },
            GainPair::Album,
        ),
        (
            "the gapless stage behind the run's first track",
            |s| {
                start_row(s, 0);
                s.staged_next().map(|staged| staged.replaygain.automatic)
            },
            GainPair::Album,
        ),
    ];
    for (what, decide, expected) in rows {
        let mut state = an_album_then_a_single();

        assert_eq!(decide(&mut state), Some(expected), "{what}");
    }
}

type PickUp = fn(&mut PlayerState) -> Vec<PlayerAction>;

#[test]
fn a_track_picked_up_again_keeps_the_pair_it_started_with() {
    let rows: [(&str, PickUp); 4] = [
        ("a seek", |s| {
            start_row(s, 1);
            shuffle_under_track_two(s);
            s.build_seek_actions(60_000)
        }),
        ("a replay after a release", |s| {
            start_row(s, 1);
            released(s);
            shuffle_under_track_two(s);
            s.build_replay_actions()
        }),
        ("a seek after a gapless handover", |s| {
            start_row(s, 0);
            let staged = s.staged_next();
            s.build_gapless_advance_actions(staged);
            shuffle_under_track_two(s);
            s.build_seek_actions(60_000)
        }),
        ("the undo of a play that replaced the queue", |s| {
            start_row(s, 1);
            let Some(replaced) = s.replace_queue(&[9], 0) else {
                return Vec::new();
            };
            play_track_inner(s, track(9, OTHER_ALBUM, 1), None);
            refit_window(s);
            s.restore_replaced_queue(replaced, &mut rand::rng())
        }),
    ];
    for (what, pick_up) in rows {
        let mut state = an_album_then_a_single();

        let actions = pick_up(&mut state);

        assert_eq!(baked_pair(&actions), Some(GainPair::Album), "{what}");
    }
}

// --- Where a crossfade starts the next track ---

/// Where each crossfade among `actions` starts its track, `None` being from the top.
fn crossfade_starts(actions: &[PlayerAction]) -> Vec<Option<u64>> {
    actions
        .iter()
        .filter_map(|action| match action {
            PlayerAction::BeginCrossfade { start, .. } => Some(start.start_position_ms),
            _ => None,
        })
        .collect()
}

/// Another track's lead would skip into this one's music.
#[test]
fn a_crossfade_skips_a_lead_only_on_the_track_it_was_measured_for() {
    let rows = [
        (
            "measured on the next track",
            Some(MusicStart { track_id: 2, at_ms: MUSIC_START_MS }),
            (vec![Some(MUSIC_START_MS)], MUSIC_START_MS),
        ),
        (
            "measured on one no longer next",
            Some(MusicStart { track_id: 3, at_ms: MUSIC_START_MS }),
            (vec![None], 0),
        ),
        ("not measured", None, (vec![None], 0)),
    ];
    for (what, incoming_start, expected) in rows {
        let mut state = an_album_then_a_single();
        start_row(&mut state, 0);

        let actions = crossfade(&mut state, incoming_start);

        assert_eq!((crossfade_starts(&actions), state.position_ms), expected, "{what}");
    }
}

type Then = fn(&mut PlayerState);

#[test]
fn previous_counts_its_restart_window_from_where_the_music_started() {
    let rows: [(&str, Then, i64); 4] = [
        ("at the window's end", |s| s.position_ms = MUSIC_START_MS + RESTART_THRESHOLD_MS, 1),
        ("a step past it", |s| s.position_ms = MUSIC_START_MS + RESTART_THRESHOLD_MS + 1, 2),
        (
            "sought to just past the skip",
            |s| {
                s.build_seek_actions(MUSIC_START_MS + 1_000);
            },
            2,
        ),
        (
            "replayed after a release inside the window",
            |s| {
                s.position_ms = MUSIC_START_MS + 2_000;
                released(s);
                s.build_replay_actions();
            },
            1,
        ),
    ];
    for (what, then, expected) in rows {
        let mut state = an_album_then_a_single();
        start_row(&mut state, 0);
        crossfade(&mut state, Some(MusicStart { track_id: 2, at_ms: MUSIC_START_MS }));
        then(&mut state);

        state.build_previous_actions();

        assert_eq!(state.current_track().map(|track| track.id), Some(expected), "{what}");
    }
}
