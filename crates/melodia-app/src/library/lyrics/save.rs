//! Save to file: the sheet on screen written into the track's files, a nudge moving its times.
//!
//! **A nudged sidecar sheet goes back into its sidecar**, which outranks the tag, so writing it into
//! the tag would show nothing. Every other sheet goes into the tag.

use std::io::Write as _;
use std::path::PathBuf;

use super::nudge::{self, KeptNudge, SheetPrint};
use super::{LyricsKey, TextHome, ensure_enabled, local_text, sheet};
use crate::state::AppState;
use melodia_core::entities::lyrics::{Lyrics, LyricsSource, Nudge};
use melodia_core::entities::tags::{FieldEdit, TagEdit};
use melodia_core::entities::track::TrackSummary;
use melodia_core::error::AppError;
use melodia_core::utils::atomic_file;
use melodia_engine::player::engine::state::is_playing_one_of;

/// Whether the menu offers Save to file for a sheet, asked again as its nudge moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveOffer {
    source: LyricsSource,
    /// A cue sheet's track owns no file, its image's tag stating the whole disc.
    owns_file: bool,
}

impl SaveOffer {
    #[must_use]
    pub fn of(track: &TrackSummary, sheet: &Lyrics) -> Self {
        Self { source: sheet.source, owns_file: !track.is_sheet_track() }
    }

    /// As written, a tag's own sheet has nowhere new to go. A sidecar's does: it is the user's
    /// file, but not the one that travels with the track.
    #[must_use]
    pub fn offered(self, nudge: Nudge) -> bool {
        self.owns_file && (nudge != Nudge::AS_WRITTEN || self.source != LyricsSource::Tag)
    }
}

/// Writes the track's sheet into its files, its times moved by `kept` where it carries a nudge,
/// which is then forgotten. Refused with lyrics off, and where the sheet on disk is no longer the
/// one the nudge was set on.
pub async fn save_to_file(
    state: &AppState,
    track: &TrackSummary,
    kept: Option<KeptNudge>,
) -> Result<(), AppError> {
    ensure_enabled(state)?;
    let Some(local) = local_text(state, LyricsKey::from(track)).await? else {
        return Err(AppError::io_other("No lyrics are left on disk to save"));
    };
    let Some(kept) = kept else {
        return write_to_tag(state, track.id, local.text).await;
    };

    let on_disk = sheet::parse(&local.text, local.home.source());
    if on_disk.is_none_or(|sheet| SheetPrint::of(&sheet) != kept.print) {
        // Edited outside the app since the panel read it, so it shows the file as it now is.
        reload_if_playing(state, track.id);
        return Err(AppError::io_other("The lyrics changed on disk, so nothing was saved"));
    }
    let Some(text) = sheet::shifted(&local.text, kept.nudge) else {
        return Err(AppError::io_other("A TTML sheet's timing can't be saved yet"));
    };
    match local.home {
        TextHome::Sidecar(file) => {
            rewrite_sidecar(state, file, text).await?;
            reload_if_playing(state, track.id);
        }
        TextHome::Tag | TextHome::Store => write_to_tag(state, track.id, text).await?,
    }
    nudge::forget(state, track.id).await;
    Ok(())
}

/// An ordinary tag edit, so the scan pipeline re-reads the file and the playing track's panel
/// reloads.
async fn write_to_tag(state: &AppState, track_id: i64, text: String) -> Result<(), AppError> {
    let edit = TagEdit { lyrics: FieldEdit::Set(text), ..TagEdit::default() };
    let report = crate::library::tags::apply_tag_edit(state, vec![track_id], edit, None).await?;

    // A per-file refusal comes back inside the `Ok`, and would otherwise read as a save.
    if let Some((_, reason)) = report.failures.first() {
        return Err(AppError::io_other(reason.clone()));
    }
    if report.updated == 0 {
        return Err(AppError::io_other("The lyrics could not be written to the file"));
    }
    Ok(())
}

/// Through `rewrite_with_sync`, so the user's file keeps its permissions, a symlink to it stays
/// a link, and a read-only file is refused.
async fn rewrite_sidecar(state: &AppState, file: PathBuf, text: String) -> Result<(), AppError> {
    state
        .runtime
        .spawn_blocking(move || {
            atomic_file::rewrite_with_sync(&file, |copy, _| {
                copy.set_len(0)?;
                copy.write_all(text.as_bytes())?;
                Ok(())
            })
        })
        .await
        .map_err(AppError::io_source)?
}

/// What `apply_tag_edit` bumps for a tag write, for a change to the sheet that made none.
fn reload_if_playing(state: &AppState, track_id: i64) {
    if is_playing_one_of(&state.player_state, &[track_id]) {
        state.playing_lyrics_changed.bump();
    }
}
