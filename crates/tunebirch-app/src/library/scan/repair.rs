//! What a scan does first: clear every reference to cover art whose stored file is gone, the
//! inverse of `tasks::artwork_sweep`. Every refill fills an empty column and leaves a set one
//! alone, and the size and mtime gate never re-reads an unchanged track, so a path to a deleted
//! file stops them all.

use rayon::prelude::*;

use crate::state::{AppState, Hold, HoldCount};
use tunebirch_core::config::Paths;
use tunebirch_core::error::AppError;
use tunebirch_store::database::{DbPool, queries};
use tunebirch_store::media::ingest::scan_pool::ScanPool;

/// Clears every library reference whose file is gone, answering with a hold on `restoring` to keep
/// while the scan puts the cleared covers back, or `None` when nothing was cleared.
pub(super) async fn forget_missing(
    db: &DbPool,
    paths: &Paths,
    restoring: &HoldCount,
) -> Result<Option<Hold>, AppError> {
    let gone = missing_references(db, paths).await?;
    if gone.is_empty() {
        return Ok(None);
    }

    let missing = gone.len();
    let cleared = queries::artwork::forget_paths(db, gone).await?;

    log::info!(
        "Artwork store is missing {missing} file(s); cleared {cleared} reference(s) to restore"
    );
    Ok(Some(restoring.hold()))
}

/// Starts a library reconcile when a cover the library names is gone, for a cache that found one
/// missing mid-session. Checked first, so a missing station logo, outside the library's columns,
/// doesn't start a walk with nothing to do.
pub async fn restore_missing_artwork(state: &AppState) -> Result<(), AppError> {
    if !missing_references(&state.db, &state.paths).await?.is_empty() {
        super::reconcile_watched_folders(state);
    }
    Ok(())
}

/// The library's artwork references whose file is gone, one `stat` per distinct path.
///
/// Only a definite not-found counts: a `stat` failing for any other reason is no proof the file is
/// gone, and clearing a reference costs a re-parse, or a custom playlist image outright.
async fn missing_references(db: &DbPool, paths: &Paths) -> Result<Vec<String>, AppError> {
    let referenced = queries::artwork::referenced_library_paths(db).await?;
    let paths = paths.clone();
    tokio::task::spawn_blocking(move || {
        ScanPool::for_files(referenced.len()).install(|| {
            referenced
                .into_par_iter()
                .filter(|stored| matches!(paths.artwork_file(stored).try_exists(), Ok(false)))
                .collect()
        })
    })
    .await
    .map_err(|e| AppError::scanner("Artwork check task failed", e))
}

#[cfg(test)]
#[path = "tests/repair_tests.rs"]
mod tests;
