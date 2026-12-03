//! A play's replace of a queue built by hand, held so its undo can put back the queue and what was
//! playing over it.

use super::{PlayerAction, PlayerState, restore_station};
use crate::player::engine::queue::ClearedQueue;
use crate::player::engine::types::{PlaybackSource, PlaybackStatus};
use melodia_playback::player::playback::replaygain::GainPair;

/// What a play took: the queue, moved, and the playback it ended.
#[derive(Debug)]
pub struct ReplacedQueue {
    queue: ClearedQueue,
    playback: HeldPlayback,
}

/// The source itself rather than a queue row, a playing track whose row has left being in none.
#[derive(Debug)]
struct HeldPlayback {
    source: Option<PlaybackSource>,
    status: PlaybackStatus,
    position_ms: u64,
    duration_ms: u64,
    automatic_pair: GainPair,
    music_start_ms: u64,
}

impl PlayerState {
    /// Makes `ids` the queue with the row at `start` current, handing back what undoes it where
    /// [`QueueState::replace`](crate::player::engine::queue::QueueState::replace) held the old one.
    pub fn replace_queue(&mut self, ids: &[i64], start: usize) -> Option<ReplacedQueue> {
        let playback = HeldPlayback {
            source: self.source.clone(),
            status: self.status,
            position_ms: self.position_ms,
            duration_ms: self.duration_ms,
            automatic_pair: self.automatic_pair,
            music_start_ms: self.music_start_ms,
        };
        let queue = self.queue.replace(ids, start)?;
        Some(ReplacedQueue { queue, playback })
    }

    /// Puts back the queue a replace took and returns to what was playing: a track where it was,
    /// paused again if it was, a stopped one seated and stopped. A station comes back paused, since
    /// re-tuning is network work this lock can't wait on, and play reopens it. A start still waiting
    /// on its record comes back stopped with its row current for Play, whether it was to start
    /// paused being known only to the window task.
    pub fn restore_replaced_queue<R: rand::Rng + ?Sized>(
        &mut self,
        replaced: ReplacedQueue,
        rng: &mut R,
    ) -> Vec<PlayerAction> {
        let ReplacedQueue { queue, playback } = replaced;
        self.queue.restore_replaced(queue, rng);
        let actions = self.resume_held(playback);
        self.close_gap_unless_seated();
        actions
    }

    fn resume_held(&mut self, held: HeldPlayback) -> Vec<PlayerAction> {
        let HeldPlayback {
            source,
            status,
            position_ms,
            duration_ms,
            automatic_pair,
            music_start_ms,
        } = held;
        match (source, status) {
            (
                Some(PlaybackSource::Track(track)),
                PlaybackStatus::Playing | PlaybackStatus::Paused,
            ) => {
                let mut actions =
                    self.resume_track(track, position_ms, automatic_pair, music_start_ms);
                self.restore_paused(status == PlaybackStatus::Paused, &mut actions);
                actions
            }
            (Some(PlaybackSource::Station(station)), _) => {
                let mut actions = self.build_stop_actions(0);
                actions.extend(restore_station(self, station));
                actions
            }
            (seated, _) => {
                let actions = self.build_stop_actions(0);
                self.source = seated;
                self.position_ms = position_ms;
                self.duration_ms = duration_ms;
                actions
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/replaced_tests.rs"]
mod tests;
