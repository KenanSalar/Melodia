use std::collections::HashSet;
use std::sync::Arc;

use super::*;
use crate::player::engine::fixtures::cut_rows;
use tunebirch_core::error::AppError;

/// A queue of the tracks `1..=count`, in that order.
fn make_queue(count: i64) -> QueueState {
    let mut q = QueueState::default();
    q.add_tracks(&(1..=count).collect::<Vec<i64>>());
    q
}

// ── add_tracks ──────────────────────────────────────────────────────

#[test]
fn add_tracks_to_empty_queue() {
    let mut q = QueueState::default();
    q.add_tracks(&[1, 2]);

    assert_eq!(q.tracks.len(), 2);
    assert_eq!(q.play_order, vec![0, 1]);
    assert_eq!(q.original_order, vec![0, 1]);
}

#[test]
fn add_tracks_appends_to_existing() {
    let mut q = make_queue(2);
    q.add_tracks(&[3]);

    assert_eq!(q.tracks.len(), 3);
    assert_eq!(q.play_order, vec![0, 1, 2]);
    assert_eq!(q.original_order, vec![0, 1, 2]);
}

#[test]
fn add_tracks_increments_version() {
    let mut q = QueueState::default();
    let v0 = q.version;
    q.add_tracks(&[1]);
    assert!(q.version > v0);
}

// ── insert_next ─────────────────────────────────────────────────────

#[test]
fn insert_next_after_current() {
    let mut q = make_queue(3);
    q.current_index = Some(1);
    q.insert_next(&[10]);

    // Should insert at position 2 in play_order
    assert_eq!(q.play_order[2], 3); // new track index
    assert_eq!(q.tracks[3], 10);
}

#[test]
fn insert_next_when_no_current() {
    let mut q = make_queue(2);
    q.current_index = None;
    q.insert_next(&[10]);

    // Should insert at position 0
    assert_eq!(q.play_order[0], 2); // new track index
}

#[test]
fn insert_next_clamps_to_end() -> Result<(), AppError> {
    let mut q = make_queue(2);
    q.current_index = Some(10); // way past end
    q.insert_next(&[10]);

    // Should clamp insert position to play_order.len()
    let last = q.play_order.last().ok_or_else(|| AppError::validation_msg("play_order empty"))?;
    assert_eq!(*last, 2);
    Ok(())
}

// ── cut ─────────────────────────────────────────────────────────────

#[test]
fn cut_of_a_row_already_gone_takes_nothing() -> Result<(), AppError> {
    let mut q = make_queue(2);
    let entry = q.entry_at(1).ok_or_else(|| AppError::validation_msg("row 1 is queued"))?;
    q.cut(&[entry]);
    assert!(q.cut(&[entry]).is_none());
    Ok(())
}

#[test]
fn cut_adjusts_current_when_before() {
    let mut q = make_queue(3);
    q.current_index = Some(2);
    cut_rows(&mut q, &[0]);
    assert_eq!(q.current_index, Some(1));
}

#[test]
fn cut_no_change_when_after() {
    let mut q = make_queue(3);
    q.current_index = Some(0);
    cut_rows(&mut q, &[2]);
    assert_eq!(q.current_index, Some(0));
}

#[test]
fn cut_of_the_current_last_item_leaves_the_gap_at_the_end_and_closing_it_clamps() {
    let mut q = make_queue(2);
    q.current_index = Some(1);
    cut_rows(&mut q, &[1]);
    assert_eq!(q.current_index, None);
    assert!(q.playing_left());

    q.close_gap();
    assert_eq!(q.current_index, Some(0));
}

#[test]
fn cut_last_item_sets_minus_one() {
    let mut q = make_queue(1);
    q.current_index = Some(0);
    cut_rows(&mut q, &[0]);
    assert_eq!(q.current_index, None);
    assert_eq!(q.play_order, [] as [usize; 0]);
}

#[test]
fn cut_increments_version() {
    let mut q = make_queue(2);
    let v0 = q.version;
    cut_rows(&mut q, &[0]);
    assert!(q.version > v0);
}

#[test]
fn cut_multiple() {
    let mut q = make_queue(5);
    cut_rows(&mut q, &[1, 3]);
    assert_eq!(q.play_order.len(), 3);
}

#[test]
fn cut_deduplicates() {
    let mut q = make_queue(3);
    cut_rows(&mut q, &[1, 1, 1]);
    assert_eq!(q.play_order.len(), 2);
}

#[test]
fn cut_of_nothing_is_noop() {
    let mut q = make_queue(3);
    let v0 = q.version;
    cut_rows(&mut q, &[]);
    assert_eq!(q.version, v0);
    assert_eq!(q.play_order.len(), 3);
}

// ── move_rows ───────────────────────────────────────────────────────

#[test]
fn move_rows_out_of_bounds() {
    let mut q = make_queue(3);
    assert!(!q.move_rows(&[0], 10));
    assert!(!q.move_rows(&[10], 0));
}

#[test]
fn move_rows_forward_adjusts_current() {
    let mut q = make_queue(4);
    q.current_index = Some(1);
    // The row ahead of the current one moves past it, so the current one steps up.
    q.move_rows(&[0], 2);
    assert_eq!(q.current_index, Some(0));
}

#[test]
fn move_rows_backward_adjusts_current() {
    let mut q = make_queue(4);
    q.current_index = Some(1);
    // A row from behind lands ahead of the current one, so the current one steps down.
    q.move_rows(&[3], 0);
    assert_eq!(q.current_index, Some(2));
}

#[test]
fn move_current_track() {
    let mut q = make_queue(4);
    q.current_index = Some(1);
    q.move_rows(&[1], 3);
    assert_eq!(q.current_index, Some(3));
}

// ── clear ───────────────────────────────────────────────────────────

#[test]
fn clear_resets_all() {
    let mut q = make_queue(3);
    q.current_index = Some(1);
    q.clear();

    assert_eq!(q.tracks, [] as [i64; 0]);
    assert_eq!(q.play_order, [] as [usize; 0]);
    assert_eq!(q.original_order, [] as [usize; 0]);
    assert_eq!(q.current_index, None);
}

// ── skip_to_index ───────────────────────────────────────────────────

#[test]
fn skip_to_index_valid() {
    let mut q = make_queue(3);
    let track = q.skip_to_index(2);
    assert!(track.is_some());
    assert_eq!(q.current_index, Some(2));
}

#[test]
fn skip_to_index_out_of_bounds() {
    let mut q = make_queue(3);
    assert!(q.skip_to_index(10).is_none());
}

// ── advance ─────────────────────────────────────────────────────────

#[test]
fn advance_off_stops_at_end() {
    let mut q = make_queue(2);
    q.current_index = Some(1);
    q.repeat_mode = RepeatMode::Off;
    assert!(q.advance().is_none());
}

#[test]
fn advance_all_wraps() {
    let mut q = make_queue(3);
    q.current_index = Some(2);
    q.repeat_mode = RepeatMode::All;
    let track = q.advance();
    assert!(track.is_some());
    assert_eq!(q.current_index, Some(0));
}

#[test]
fn advance_one_repeats_current() {
    let mut q = make_queue(3);
    q.current_index = Some(1);
    q.repeat_mode = RepeatMode::One;
    let track = q.advance();
    assert!(track.is_some());
    assert_eq!(q.current_index, Some(1));
}

#[test]
fn advance_empty_queue() {
    let mut q = QueueState::default();
    assert!(q.advance().is_none());
}

// ── advance_skip ────────────────────────────────────────────────────

#[test]
fn advance_skip_one_advances_within_queue() {
    let mut q = make_queue(3);
    q.current_index = Some(1);
    q.repeat_mode = RepeatMode::One;
    let track = q.advance_skip();
    assert!(track.is_some());
    assert_eq!(q.current_index, Some(2));
}

#[test]
fn advance_skip_one_wraps_at_end() {
    let mut q = make_queue(3);
    q.current_index = Some(2);
    q.repeat_mode = RepeatMode::One;
    let track = q.advance_skip();
    assert!(track.is_some());
    assert_eq!(q.current_index, Some(0));
}

#[test]
fn advance_skip_all_wraps() {
    let mut q = make_queue(3);
    q.current_index = Some(2);
    q.repeat_mode = RepeatMode::All;
    let track = q.advance_skip();
    assert!(track.is_some());
    assert_eq!(q.current_index, Some(0));
}

#[test]
fn advance_skip_off_stops_at_end() {
    let mut q = make_queue(2);
    q.current_index = Some(1);
    q.repeat_mode = RepeatMode::Off;
    assert!(q.advance_skip().is_none());
}

// ── set_repeat_mode ─────────────────────────────────────────────────

/// A panel re-sends the mode it already shows, and a bump there re-publishes the whole queue to
/// every subscriber for nothing.
#[test]
fn setting_the_repeat_mode_already_in_force_leaves_the_version_alone() {
    let mut q = make_queue(3);
    q.repeat_mode = RepeatMode::All;
    let before = q.version;

    q.set_repeat_mode(RepeatMode::All);

    assert_eq!(q.version, before);
}

/// `with_state_emit` gates the queue re-emit on the version, so a move that skipped the bump would
/// leave the transport bar's repeat button showing the mode it just left.
#[test]
fn a_new_repeat_mode_bumps_the_version() {
    let mut q = make_queue(3);
    let before = q.version;

    q.set_repeat_mode(RepeatMode::One);

    assert_ne!(q.version, before);
}

// ── previous ────────────────────────────────────────────────────────

#[test]
fn previous_goes_back() {
    let mut q = make_queue(3);
    q.current_index = Some(2);
    let track = q.previous();
    assert!(track.is_some());
    assert_eq!(q.current_index, Some(1));
}

#[test]
fn previous_all_wraps_to_last() {
    let mut q = make_queue(3);
    q.current_index = Some(0);
    q.repeat_mode = RepeatMode::All;
    let track = q.previous();
    assert!(track.is_some());
    assert_eq!(q.current_index, Some(2));
}

#[test]
fn previous_one_wraps_to_last() {
    let mut q = make_queue(3);
    q.current_index = Some(0);
    q.repeat_mode = RepeatMode::One;
    let track = q.previous();
    assert!(track.is_some());
    assert_eq!(q.current_index, Some(2));
}

#[test]
fn previous_off_stays_at_zero() {
    let mut q = make_queue(3);
    q.current_index = Some(0);
    q.repeat_mode = RepeatMode::Off;
    let track = q.previous();
    assert!(track.is_some());
    assert_eq!(q.current_index, Some(0));
}

// ── peek_next ───────────────────────────────────────────────────────

#[test]
fn peek_next_does_not_mutate() {
    let mut q = make_queue(3);
    q.current_index = Some(0);
    let version_before = q.version;
    let _ = q.peek_next();
    assert_eq!(q.current_index, Some(0));
    assert_eq!(q.version, version_before);
}

#[test]
fn peek_next_off_at_end_returns_none() {
    let mut q = make_queue(2);
    q.current_index = Some(1);
    q.repeat_mode = RepeatMode::Off;
    assert!(q.peek_next().is_none());
}

#[test]
fn peek_next_all_at_end_returns_first() -> Result<(), AppError> {
    let mut q = make_queue(3);
    q.current_index = Some(2);
    q.repeat_mode = RepeatMode::All;
    let track = q.peek_next().ok_or_else(|| AppError::validation_msg("peek_next None"))?;
    assert_eq!(track, 1);
    Ok(())
}

#[test]
fn peek_next_one_returns_current() -> Result<(), AppError> {
    let mut q = make_queue(3);
    q.current_index = Some(1);
    q.repeat_mode = RepeatMode::One;
    let track = q.peek_next().ok_or_else(|| AppError::validation_msg("peek_next None"))?;
    assert_eq!(track, 2); // tracks[play_order[1]] = tracks[1], id=2
    Ok(())
}

// ── shuffle ─────────────────────────────────────────────────────────

#[test]
fn begin_shuffle_returns_len_and_current() {
    let mut q = make_queue(5);
    q.current_index = Some(2);
    let (len, current) = q.begin_shuffle();
    assert_eq!(len, 5);
    assert_eq!(current, Some(2));
}

#[test]
fn begin_shuffle_no_current() {
    let q = make_queue(3);
    // current_index is None by default after add_tracks (we didn't set it).
    let (len, current) = q.begin_shuffle();
    assert_eq!(len, 3);
    assert_eq!(current, None);
}

#[test]
fn apply_shuffle_order_reorders() {
    let mut q = make_queue(3);
    q.current_index = Some(1);
    // Shuffle: put current (1) first, then 2, then 0
    q.apply_shuffle_order(&[1, 2, 0]);

    assert_eq!(q.play_order, vec![1, 2, 0]);
    assert_eq!(q.current_index, Some(0));
    assert!(q.shuffle_enabled);
}

#[test]
fn unshuffle_restores_original_order() {
    let mut q = make_queue(3);
    q.current_index = Some(1);
    // Shuffle
    q.apply_shuffle_order(&[1, 2, 0]);
    // Current track (id=2) is now at play_order index 0
    q.unshuffle();

    assert_eq!(q.play_order, vec![0, 1, 2]);
    assert!(!q.shuffle_enabled);
    // Current track (id=2) should be at original position 1
    assert_eq!(q.current_index, Some(1));
}

// ── cycle_repeat_mode ───────────────────────────────────────────────

#[test]
fn cycle_repeat_mode_sequence() {
    let mut q = QueueState::default();
    assert_eq!(q.repeat_mode, RepeatMode::Off);
    q.cycle_repeat_mode();
    assert_eq!(q.repeat_mode, RepeatMode::All);
    q.cycle_repeat_mode();
    assert_eq!(q.repeat_mode, RepeatMode::One);
    q.cycle_repeat_mode();
    assert_eq!(q.repeat_mode, RepeatMode::Off);
}

// ── to_persistable ──────────────────────────────────────────────────

#[test]
fn to_persistable_maps_track_ids() {
    let mut q = make_queue(3);
    q.current_index = Some(1);

    let p = q.to_persistable();
    assert_eq!(p.track_ids, vec![1, 2, 3]);
    assert_eq!(p.current_index, 1);
}

// ── play_ids ────────────────────────────────────────────────────────

#[test]
fn play_ids_returns_correct_sequence() {
    let mut q = make_queue(3);
    // Reverse the play order
    q.play_order = vec![2, 0, 1];
    assert_eq!(*q.play_ids(), [3, 1, 2]);
}

/// What a row does to the queue.
type Edit = fn(&mut QueueState);

/// The ids `q` publishes once `act` has run, asked for first so a cache is held across it.
fn published_after(mut q: QueueState, act: Edit) -> Vec<i64> {
    let _held = q.play_ids();
    act(&mut q);
    q.play_ids().to_vec()
}

/// [`make_queue`]'s three tracks played in the order 3, 1, 2.
fn shuffled_three() -> QueueState {
    let mut q = make_queue(3);
    q.apply_shuffle_order(&[2, 0, 1]);
    q
}

/// Two tracks playing the second, which an anchored shuffle can only put first, whatever the draw.
fn on_the_second_of_two() -> QueueState {
    let mut q = make_queue(2);
    q.current_index = Some(1);
    q
}

/// The ids are cached until the order moves, so a mutator that kept them would publish an order
/// the queue no longer holds, to the queue panel, Up Next and `queue.json` alike.
#[test]
fn every_change_to_the_order_publishes_the_new_order() {
    let rows: [(&str, QueueState, Edit, &[i64]); 10] = [
        ("add_tracks", make_queue(3), |q| q.add_tracks(&[4]), &[1, 2, 3, 4]),
        ("insert_next", make_queue(3), |q| q.insert_next(&[4]), &[4, 1, 2, 3]),
        (
            "cut",
            make_queue(3),
            |q| {
                cut_rows(q, &[0]);
            },
            &[2, 3],
        ),
        (
            "cut of two rows",
            make_queue(3),
            |q| {
                cut_rows(q, &[0, 2]);
            },
            &[2],
        ),
        (
            "move_rows",
            make_queue(3),
            |q| {
                q.move_rows(&[0], 2);
            },
            &[2, 3, 1],
        ),
        ("clear", make_queue(3), QueueState::clear, &[]),
        ("apply_shuffle_order", make_queue(3), |q| q.apply_shuffle_order(&[2, 0, 1]), &[3, 1, 2]),
        (
            "shuffle_play_order_in_place",
            on_the_second_of_two(),
            |q| q.shuffle_play_order_in_place(&mut rand::rng(), true),
            &[2, 1],
        ),
        ("unshuffle", shuffled_three(), QueueState::unshuffle, &[1, 2, 3]),
        (
            "prune_missing",
            make_queue(3),
            |q| {
                q.prune_missing(&HashSet::from([2]));
            },
            &[1, 3],
        ),
    ];
    for (what, q, act, expected) in rows {
        assert_eq!(published_after(q, act), expected, "{what}");
    }
}

/// An advance moves only the index, so it republishes the allocation already shared rather than
/// building a library-sized array under the state lock on every track change.
#[test]
fn moving_the_index_alone_republishes_the_ids_already_shared() {
    let rows: [(&str, Edit); 6] = [
        ("advance", |q| {
            q.advance();
        }),
        ("advance_skip", |q| {
            q.advance_skip();
        }),
        ("previous", |q| {
            q.previous();
        }),
        ("skip_to_index", |q| {
            q.skip_to_index(2);
        }),
        ("set_repeat_mode", |q| q.set_repeat_mode(RepeatMode::All)),
        ("cycle_repeat_mode", QueueState::cycle_repeat_mode),
    ];
    for (what, act) in rows {
        let mut q = make_queue(3);
        q.current_index = Some(1);
        let before = q.play_ids();

        act(&mut q);

        assert!(Arc::ptr_eq(&before, &q.play_ids()), "{what} built the ids again");
    }
}

// ── current_id ──────────────────────────────────────────────────────

#[test]
fn current_id_returns_none_when_empty() {
    let q = QueueState::default();
    assert!(q.current_id().is_none());
}

#[test]
fn current_id_returns_none_for_negative_index() {
    let q = make_queue(3);
    // current_index is None by default
    assert!(q.current_id().is_none());
}

// ── prune_missing ───────────────────────────────────────────────────

#[test]
fn prune_missing_empty_set_is_noop() {
    let mut q = make_queue(3);
    q.current_index = Some(1);
    let v0 = q.version;
    let outcome = q.prune_missing(&HashSet::new());

    assert_eq!(outcome.removed, 0);
    assert!(!outcome.playing_was_removed);
    assert_eq!(q.play_order, vec![0, 1, 2]);
    assert_eq!(q.current_index, Some(1));
    assert_eq!(q.version, v0);
}

#[test]
fn prune_missing_no_matches_is_noop() {
    let mut q = make_queue(3);
    let v0 = q.version;
    let outcome = q.prune_missing(&HashSet::from([99, 100]));

    assert_eq!(outcome.removed, 0);
    assert_eq!(q.play_order, vec![0, 1, 2]);
    assert_eq!(q.version, v0);
}

#[test]
fn prune_missing_keeps_current_when_other_removed() -> Result<(), AppError> {
    // tracks 1..=5, current = play_order[2] = track id 3. Prune ids {1, 5}.
    // Expected: the rows of 2, 3 and 4 survive in their own slots, current_index
    // moves to 1 (still pointing at id 3), `playing_was_removed = false`.
    let mut q = make_queue(5);
    q.current_index = Some(2);

    let outcome = q.prune_missing(&HashSet::from([1, 5]));

    assert_eq!(outcome.removed, 2);
    assert!(!outcome.playing_was_removed);
    assert_eq!(q.play_order, vec![1, 2, 3]);
    assert_eq!(q.original_order, vec![1, 2, 3]);
    let current =
        q.current_id().ok_or_else(|| AppError::validation_msg("current_id None after prune"))?;
    assert_eq!(current, 3);
    Ok(())
}

#[test]
fn prune_missing_advances_when_current_removed() -> Result<(), AppError> {
    // tracks 1..=3, current = play_order[1] = id 2. Prune {2}.
    // Expected: rows [1, 3] survive, current_index = 1 (next survivor,
    // which is id 3), `playing_was_removed = true`.
    let mut q = make_queue(3);
    q.current_index = Some(1);

    let outcome = q.prune_missing(&HashSet::from([2]));

    assert!(outcome.playing_was_removed);
    assert_eq!(outcome.removed, 1);
    assert_eq!(*q.play_ids(), [1, 3]);
    let current =
        q.current_id().ok_or_else(|| AppError::validation_msg("current_id None after prune"))?;
    assert_eq!(current, 3);
    Ok(())
}

#[test]
fn prune_missing_clamps_to_last_survivor_when_tail_removed() -> Result<(), AppError> {
    // tracks 1..=4, current = 3 (id 4). Prune {3, 4}.
    // Expected: surviving [1, 2], no surviving slot at or after old current,
    // so we clamp to the last survivor (index 1, id 2). playing_was_removed
    // is true.
    let mut q = make_queue(4);
    q.current_index = Some(3);

    let outcome = q.prune_missing(&HashSet::from([3, 4]));

    assert!(outcome.playing_was_removed);
    assert_eq!(q.current_index, Some(1));
    let current =
        q.current_id().ok_or_else(|| AppError::validation_msg("current_id None after prune"))?;
    assert_eq!(current, 2);
    Ok(())
}

#[test]
fn prune_missing_everything_empties_queue() {
    let mut q = make_queue(3);
    q.current_index = Some(0);

    let outcome = q.prune_missing(&HashSet::from([1, 2, 3]));

    assert_eq!(outcome.removed, 3);
    assert!(outcome.playing_was_removed);
    assert_eq!(q.play_order, [] as [usize; 0]);
    assert_eq!(q.original_order, [] as [usize; 0]);
    assert_eq!(q.current_index, None);
}

#[test]
fn prune_missing_keeps_the_shuffled_order_of_the_survivors() {
    // tracks 1..=4 with a shuffled play_order. Pruning id 1 must drop the
    // play_order entry that pointed at it and leave every other one where it was.
    let mut q = make_queue(4);
    // Hand-craft a shuffle: [t3, t1, t4, t2] in play order.
    q.play_order = vec![2, 0, 3, 1];
    q.shuffle_enabled = true;
    q.current_index = Some(0); // playing t3

    let outcome = q.prune_missing(&HashSet::from([1]));

    assert_eq!(outcome.removed, 1);
    assert!(!outcome.playing_was_removed);
    assert_eq!(q.play_order, vec![2, 3, 1]);
    assert_eq!(q.original_order, vec![1, 2, 3]);
}

// ── current_id ──────────────────────────────────────────────────────

#[test]
fn current_id_returns_track() -> Result<(), AppError> {
    let mut q = make_queue(3);
    q.current_index = Some(1);
    let track = q.current_id().ok_or_else(|| AppError::validation_msg("current_id None"))?;
    assert_eq!(track, 2);
    Ok(())
}

// ── window_slots ────────────────────────────────────────────────────

/// The two slots behind the current one, it and the three a Next and an auto-skip run through, cut
/// at the ends of a queue that doesn't wrap. Ten slots, so only the edges under test cut it.
#[test]
fn the_window_runs_from_two_slots_before_the_current_one_to_three_after_it() {
    let rows: [(&str, usize, Option<usize>, &[usize]); 9] = [
        ("at the first slot", 10, Some(0), &[0, 1, 2, 3]),
        ("one slot in", 10, Some(1), &[0, 1, 2, 3, 4]),
        ("two slots in", 10, Some(2), &[0, 1, 2, 3, 4, 5]),
        ("ending on the last slot", 10, Some(6), &[4, 5, 6, 7, 8, 9]),
        ("one slot past the end", 10, Some(7), &[5, 6, 7, 8, 9]),
        ("at the last slot", 10, Some(9), &[7, 8, 9]),
        ("with nothing current", 10, None, &[0, 1, 2]),
        ("over a single track", 1, Some(0), &[0]),
        ("over an empty queue", 0, None, &[]),
    ];
    for (what, len, current, expected) in rows {
        let slots: Vec<usize> = window_slots(len, current, false).collect();

        assert_eq!(slots, expected, "{what}");
    }
}

/// Wrapping, the window carries on past either end as Previous and a manual Next do. A queue
/// shorter than the window names a slot twice, which `window_ids` folds.
#[test]
fn a_wrapping_window_carries_on_past_either_end_of_the_queue() {
    let rows: [(&str, usize, Option<usize>, &[usize]); 6] = [
        ("at the first slot", 10, Some(0), &[8, 9, 0, 1, 2, 3]),
        ("at the last slot", 10, Some(9), &[7, 8, 9, 0, 1, 2]),
        ("with nothing current", 10, None, &[7, 8, 9, 0, 1, 2]),
        ("over a queue shorter than the window", 3, Some(0), &[1, 2, 0, 1, 2, 0]),
        ("over a single track", 1, Some(0), &[0, 0, 0, 0, 0, 0]),
        ("over an empty queue", 0, None, &[]),
    ];
    for (what, len, current, expected) in rows {
        let slots: Vec<usize> = window_slots(len, current, true).collect();

        assert_eq!(slots, expected, "{what}");
    }
}

// ── window_ids ──────────────────────────────────────────────────────

/// Repeat decides whether the window reaches past the last track and back past the first, as it
/// decides for Next and Previous. Repeat-one wraps too: its manual Next does.
#[test]
fn the_window_reaches_past_either_end_only_under_a_repeat() {
    let rows = [
        (RepeatMode::Off, Some(4), vec![3, 4, 5]),
        (RepeatMode::All, Some(4), vec![3, 4, 5, 1, 2]),
        (RepeatMode::One, Some(4), vec![3, 4, 5, 1, 2]),
        (RepeatMode::Off, Some(0), vec![1, 2, 3, 4]),
        (RepeatMode::All, Some(0), vec![4, 5, 1, 2, 3]),
        (RepeatMode::One, Some(0), vec![4, 5, 1, 2, 3]),
    ];
    for (mode, current, expected) in rows {
        let mut q = make_queue(5);
        q.current_index = current;
        q.repeat_mode = mode;

        assert_eq!(q.window_ids(), expected, "{mode:?} at slot {current:?}");
    }
}

/// The window holds one record per track, so a track queued twice inside it is fetched once.
#[test]
fn a_track_queued_twice_inside_the_window_is_named_once() {
    let mut q = QueueState::default();
    q.add_tracks(&[1, 2, 1, 3]);
    q.current_index = Some(0);

    assert_eq!(q.window_ids(), vec![1, 2, 3]);
}

/// A transition moves through the play order, so a shuffled queue's window is the tracks around
/// the current one as they will play, not as they were added.
#[test]
fn the_window_follows_the_play_order() {
    let mut q = make_queue(5);
    q.apply_shuffle_order(&[4, 3, 2, 1, 0]);

    assert_eq!(q.window_ids(), vec![5, 4, 3, 2]);
}

/// Anchored at the row a jump lands on, not at the one playing.
#[test]
fn the_window_around_a_row_is_the_one_held_once_it_plays() {
    let mut q = make_queue(10);
    q.current_index = Some(0);

    assert_eq!(q.window_ids_around(Some(7)), vec![6, 7, 8, 9, 10]);
}

// ── neighbours ──────────────────────────────────────────────────────

#[test]
fn a_rows_neighbours_are_the_rows_either_side_of_it() {
    let rows = [
        ("inside the queue", 5, RepeatMode::Off, 2, [Some(2), Some(4)]),
        ("at its start", 5, RepeatMode::Off, 0, [None, Some(2)]),
        ("at its end", 5, RepeatMode::Off, 4, [Some(4), None]),
        ("at its start, repeating all", 5, RepeatMode::All, 0, [Some(5), Some(2)]),
        ("at its end, repeating all", 5, RepeatMode::All, 4, [Some(4), Some(1)]),
        ("at its end, repeating one", 5, RepeatMode::One, 4, [Some(4), Some(1)]),
        ("one of two, repeating all", 2, RepeatMode::All, 0, [Some(2), Some(2)]),
        ("alone, repeating all", 1, RepeatMode::All, 0, [None, None]),
    ];
    for (what, len, mode, row, expected) in rows {
        let mut q = make_queue(len);
        q.repeat_mode = mode;

        assert_eq!(q.neighbours(row), expected, "{what}");
    }
}

#[test]
fn a_rows_neighbours_follow_the_play_order() {
    let mut q = make_queue(5);
    q.apply_shuffle_order(&[4, 3, 2, 1, 0]);

    assert_eq!(q.neighbours(1), [Some(5), Some(3)]);
}
