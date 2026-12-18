//! A folder scan's last write.

use rusqlite::Transaction;

use super::cue_units::forget_sheets;
use super::{delete_tracks_by_paths_batch, prune_orphans, roll_up_covers};
use crate::database::DbPool;
use crate::database::queries::ingest::Ingested;
use crate::database::queries::{excluded_files, stats};
use tunebirch_core::entities::folder::Folder;
use tunebirch_core::error::AppError;

/// What a folder's complete walk didn't find, from
/// [`WalkIndex`](crate::media::ingest::scanner::WalkIndex).
#[derive(Default)]
pub struct Unwalked {
    /// The folder's rows, which the commit purges.
    pub tracks: Vec<String>,
    /// The folder's kept-out files, whose exclusions the commit forgets.
    pub exclusions: Vec<String>,
    /// The folder's cue sheets, whose stamps the commit forgets. Their images still walked have
    /// had their own rows back from the scan's chunks.
    pub sheets: Vec<String>,
}

impl Unwalked {
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.exclusions.is_empty() && self.sheets.is_empty()
    }

    pub fn absorb(&mut self, other: Self) {
        self.tracks.extend(other.tracks);
        self.exclusions.extend(other.exclusions);
        self.sheets.extend(other.sheets);
    }
}

/// Orphan pruning, the cover roll-ups and the stats recalc, in one transaction.
///
/// A stopped scan passes an empty [`Unwalked`]: an orphan may be a file moved to a path the stop
/// left unread, and purging it loses the rating and play count the next scan would have carried
/// across. It still owes the rest, since on the bulk path each chunk committed with the stats
/// triggers dropped and only the recalc here brings the counts back.
pub async fn commit_scan(
    db: &DbPool,
    folder: &Folder,
    unwalked: Unwalked,
    ingested: &Ingested,
) -> Result<(), AppError> {
    let ingested = *ingested;
    let (removed, forgotten) =
        db.transaction(move |tx| finish_on(tx, &unwalked, &ingested)).await?;

    if removed > 0 {
        log::info!("Removed {removed} orphaned tracks from folder {}", folder.path);
    }
    if forgotten > 0 {
        log::info!("Forgot {forgotten} kept-out files gone from folder {}", folder.path);
    }
    if ingested.moved > 0 {
        log::info!("Detected {} moved/renamed files", ingested.moved);
    }
    if ingested.updated > 0 {
        log::info!("Updated metadata for {} changed files", ingested.updated);
    }
    Ok(())
}

/// Purges what the folders of a pass held back, each having committed its own ingest already.
pub async fn purge_unwalked(db: &DbPool, unwalked: Unwalked) -> Result<(), AppError> {
    let ingested = Ingested::for_delta(unwalked.tracks.len());
    let (removed, forgotten) =
        db.transaction(move |tx| finish_on(tx, &unwalked, &ingested)).await?;
    log::info!("Removed {removed} orphaned tracks and forgot {forgotten} kept-out files");
    Ok(())
}

/// [`commit_scan`]'s transaction, answering the rows it purged and the exclusions it forgot.
fn finish_on(
    tx: &Transaction<'_>,
    unwalked: &Unwalked,
    ingested: &Ingested,
) -> Result<(u64, u64), AppError> {
    // On the bulk path the recalc below covers the purge, so its deletes skip the triggers.
    let is_bulk = ingested.is_bulk();
    let bulk_orphan_purge = is_bulk && !unwalked.tracks.is_empty();
    if bulk_orphan_purge {
        stats::disable_stats_triggers(tx)?;
    }
    // A row this scan re-pointed as moved has left its orphaned path, so only the delete counts.
    let removed = delete_tracks_by_paths_batch(tx, &unwalked.tracks)?;
    let exclusions: Vec<&str> = unwalked.exclusions.iter().map(String::as_str).collect();
    let forgotten = excluded_files::lift_on(tx, &exclusions)?;
    let sheets = forget_sheets(tx, &unwalked.sheets)?;
    if sheets > 0 {
        log::info!("Forgot {sheets} cue sheets gone from disk");
    }

    // A rescan that changed nothing skips the sweeps, which would only rewrite the same values.
    let any_changes = ingested.any() || removed > 0;

    if any_changes {
        roll_up_covers(tx)?;
        prune_orphans(tx)?;
    }
    // A small delta kept its triggers, so its counts are already right.
    if is_bulk {
        if any_changes {
            stats::recalculate_all_stats(tx)?;
        }
        if bulk_orphan_purge {
            stats::enable_stats_triggers(tx)?;
        }
    }
    Ok((removed, forgotten))
}

#[cfg(test)]
#[path = "../tests/scan_finish_tests.rs"]
mod tests;
