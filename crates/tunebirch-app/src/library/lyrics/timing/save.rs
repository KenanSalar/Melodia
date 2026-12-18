//! A draft written back where its text was read.

use super::super::save::{Expected, TextPrint, write_home};
use super::super::{ensure_enabled, nudge};
use crate::state::AppState;
use tunebirch_core::entities::track::TrackSummary;
use tunebirch_core::error::AppError;

/// What a draft's save writes, owned so the draft can stay open while the write lands.
pub struct DraftSave {
    pub(super) text: String,
    pub(super) on_disk: TextPrint,
    pub(super) baked: bool,
}

impl DraftSave {
    /// Writes the draft back where its text was read, refused with lyrics off and where that text
    /// changed on disk since the draft opened. A kept nudge baked in at open is forgotten once
    /// written, as Save to file forgets one.
    pub async fn write(self, state: &AppState, track: &TrackSummary) -> Result<(), AppError> {
        ensure_enabled(state)?;
        let Self { text, on_disk, baked } = self;
        write_home(state, track, Expected::Text(on_disk), |_| Ok(text)).await?;
        if baked {
            nudge::forget(state, track.id).await;
        }
        Ok(())
    }
}
