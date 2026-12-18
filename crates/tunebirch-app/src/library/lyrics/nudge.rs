//! A listener's nudge for a track's timed sheet, kept against a print of the sheet it was set on:
//! another sheet for the track, from anywhere, prints differently and reads as none, so nothing
//! that writes lyrics has to clear it.

use tunebirch_core::entities::lyrics::{LyricLine, Lyrics, LyricsOutcome, Nudge};
use tunebirch_core::error::{AppError, describe};
use tunebirch_store::database::queries::lyrics_nudge::{self, StoredNudge};

use super::ensure_enabled;
use crate::state::AppState;

/// What a sheet's timing and words hash to. The source is no part of it, and neither is the
/// romanization, derived from the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheetPrint([u8; 16]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptNudge {
    pub print: SheetPrint,
    pub nudge: Nudge,
}

impl SheetPrint {
    #[must_use]
    pub fn of(sheet: &Lyrics) -> Self {
        let mut hasher = blake3::Hasher::new();
        for line in &sheet.lines {
            hash_line(&mut hasher, line);
        }
        let mut print = [0; 16];
        hasher.finalize_xof().fill(&mut print);
        Self(print)
    }
}

/// Every field tagged or length-prefixed, so no two sheets feed the hash the same bytes.
fn hash_line(hasher: &mut blake3::Hasher, line: &LyricLine) {
    hash_stamp(hasher, line.at_ms);
    hash_stamp(hasher, line.end_ms);
    hash_text(hasher, &line.text);
    match &line.translation {
        None => {
            hasher.update(&[0]);
        }
        Some(gloss) => {
            hasher.update(&[1]);
            hash_text(hasher, gloss);
        }
    }
    hasher.update(&(line.words.len() as u64).to_le_bytes());
    for word in &line.words {
        hasher.update(&(word.start as u64).to_le_bytes());
        hasher.update(&word.at_ms.to_le_bytes());
    }
}

fn hash_stamp(hasher: &mut blake3::Hasher, stamp: Option<i64>) {
    match stamp {
        None => hasher.update(&[0]),
        Some(ms) => hasher.update(&[1]).update(&ms.to_le_bytes()),
    };
}

fn hash_text(hasher: &mut blake3::Hasher, text: &str) {
    hasher.update(&(text.len() as u64).to_le_bytes()).update(text.as_bytes());
}

/// What is kept for the track. A read that fails is logged and reads as none, the sheet still
/// drawing as written.
pub(super) async fn kept(state: &AppState, track_id: i64) -> Option<KeptNudge> {
    let stored = match lyrics_nudge::read(&state.db, track_id).await {
        Ok(stored) => stored?,
        Err(e) => {
            log::warn!("lyrics: nudge for {track_id} unread: {}", describe(&e));
            return None;
        }
    };
    let nudge = Nudge::try_from(stored.nudge_ms)
        .inspect_err(|e| log::warn!("lyrics: nudge for {track_id}: {}", describe(e)))
        .ok()?;
    Some(KeptNudge { print: SheetPrint(stored.sheet), nudge })
}

impl KeptNudge {
    /// Whether it was set on `sheet` rather than on one the track has had since.
    pub(super) fn set_on(&self, sheet: &Lyrics) -> bool {
        SheetPrint::of(sheet) == self.print
    }
}

pub(super) fn attach(mut outcome: LyricsOutcome, kept: Option<KeptNudge>) -> LyricsOutcome {
    if let (LyricsOutcome::Sheet(sheet), Some(kept)) = (&mut outcome, kept)
        && kept.set_on(sheet)
    {
        sheet.nudge = kept.nudge;
    }
    outcome
}

/// A nudge at [`Nudge::AS_WRITTEN`] deletes the row rather than keeping a zero. Refused with
/// lyrics off, as [`for_track`](super::for_track) is.
pub async fn keep_nudge(state: &AppState, track_id: i64, kept: KeptNudge) -> Result<(), AppError> {
    ensure_enabled(state)?;
    if kept.nudge == Nudge::AS_WRITTEN {
        return lyrics_nudge::forget(&state.db, track_id).await;
    }
    let stored = StoredNudge { sheet: kept.print.0, nudge_ms: i64::from(kept.nudge.millis()) };
    lyrics_nudge::keep(&state.db, track_id, stored).await
}

/// Drops the track's row once a save has written its nudge into the sheet. Best effort: a row left
/// behind prints a sheet the file no longer holds, so it reads as none.
pub(super) async fn forget(state: &AppState, track_id: i64) {
    if let Err(e) = lyrics_nudge::forget(&state.db, track_id).await {
        log::warn!("lyrics: nudge for {track_id} kept past its save: {}", describe(&e));
    }
}

#[cfg(test)]
#[path = "tests/nudge_tests.rs"]
mod tests;
