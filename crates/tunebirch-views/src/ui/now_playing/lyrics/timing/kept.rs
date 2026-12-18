//! Timing changes kept per track for the session, which Edit timing on that track picks back up.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;

use tunebirch_app::library::lyrics::timing::Draft;
use tunebirch_core::entities::track::TrackSummary;
use tunebirch_core::utils::toast::{self, ToastKind};

/// How many tracks' changes are kept, each a whole sheet's text.
const MAX_KEPT: usize = 8;

#[derive(Default)]
pub(super) struct Kept {
    /// Oldest first.
    drafts: RefCell<VecDeque<(Arc<TrackSummary>, Draft)>>,
}

impl Kept {
    /// Keeps `draft` for `track` over any it had. Past [`MAX_KEPT`] the oldest is dropped, with a
    /// toast naming its track.
    pub(super) fn keep(&self, track: Arc<TrackSummary>, draft: Draft) {
        let mut drafts = self.drafts.borrow_mut();
        drafts.retain(|(kept, _)| kept.id != track.id);
        drafts.push_back((track, draft));
        if drafts.len() > MAX_KEPT
            && let Some((dropped, _)) = drafts.pop_front()
        {
            toast::notify(ToastKind::LyricsTimingEvicted, dropped.title.clone());
        }
    }

    pub(super) fn take(&self, track_id: i64) -> Option<Draft> {
        let mut drafts = self.drafts.borrow_mut();
        let at = drafts.iter().position(|(track, _)| track.id == track_id)?;
        drafts.remove(at).map(|(_, draft)| draft)
    }
}
