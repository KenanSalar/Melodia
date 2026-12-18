//! Writing a sheet back into the track's files: Save to file's, a nudge moving its times, and the
//! timing editor's.
//!
//! **A sidecar's sheet goes back into its sidecar**, which outranks the tag, so writing it into the
//! tag would show nothing. Every other sheet goes into the tag.

use std::io::Write as _;
use std::path::PathBuf;

use super::nudge::{self, KeptNudge, SheetPrint};
use super::{LocalText, LyricsKey, TextHome, ensure_enabled, local_text, reload_if_playing, sheet};
use crate::state::AppState;
use tunebirch_core::entities::lyrics::{Lyrics, LyricsSource, Nudge};
use tunebirch_core::entities::tags::{FieldEdit, TagEdit};
use tunebirch_core::entities::track::TrackSummary;
use tunebirch_core::error::AppError;
use tunebirch_core::utils::atomic_file;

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
    let Some(kept) = kept else {
        let local = read_home(state, track).await?;
        return write_to_tag(state, track.id, local.text).await;
    };
    write_home(state, track, Expected::Sheet(kept.print), |text| sheet::shifted(text, kept.nudge))
        .await?;
    nudge::forget(state, track.id).await;
    Ok(())
}

/// What a save expects the track's lyrics on disk still to be, so it never writes over an edit made
/// outside the app since the panel read them.
pub(super) enum Expected {
    /// The sheet a nudge was set on.
    Sheet(SheetPrint),
    /// The text a draft opened on, byte for byte.
    Text(TextPrint),
}

impl Expected {
    fn holds(&self, on_disk: &LocalText) -> bool {
        match self {
            Self::Sheet(print) => sheet::parse(&on_disk.text, on_disk.home.source())
                .is_some_and(|sheet| SheetPrint::of(&sheet) == *print),
            Self::Text(print) => TextPrint::of(&on_disk.text) == *print,
        }
    }

    /// Whether a refusal reloads the panel to show the file as it now is. A draft's text is the
    /// sheet on screen, so a reload would close the timing editor.
    fn reloads_on_mismatch(&self) -> bool {
        matches!(self, Self::Sheet(_))
    }
}

/// What a sheet's text hashes to, held in place of a second copy of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TextPrint([u8; 16]);

impl TextPrint {
    pub(super) fn of(text: &str) -> Self {
        let mut print = [0; 16];
        blake3::Hasher::new().update(text.as_bytes()).finalize_xof().fill(&mut print);
        Self(print)
    }
}

/// Writes `rewrite` of the track's lyrics back where they were read, refused where they are no
/// longer what `expected` says.
pub(super) async fn write_home(
    state: &AppState,
    track: &TrackSummary,
    expected: Expected,
    rewrite: impl FnOnce(&str) -> Result<String, AppError>,
) -> Result<(), AppError> {
    let local = read_home(state, track).await?;
    if !expected.holds(&local) {
        if expected.reloads_on_mismatch() {
            reload_if_playing(state, &[track.id]);
        }
        return Err(AppError::io_other("The lyrics changed on disk, so nothing was saved"));
    }
    let text = rewrite(&local.text)?;
    match local.home {
        TextHome::Sidecar(file) => {
            rewrite_sidecar(state, file, text).await?;
            reload_if_playing(state, &[track.id]);
        }
        TextHome::Tag | TextHome::Store => write_to_tag(state, track.id, text).await?,
    }
    Ok(())
}

async fn read_home(state: &AppState, track: &TrackSummary) -> Result<LocalText, AppError> {
    local_text(state, LyricsKey::from(track))
        .await?
        .ok_or_else(|| AppError::io_other("No lyrics are left on disk to save"))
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

#[cfg(test)]
#[path = "tests/save_tests.rs"]
mod tests;
