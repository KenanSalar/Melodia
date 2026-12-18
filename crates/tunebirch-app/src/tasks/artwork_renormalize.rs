//! Brings an existing artwork store inside the size bounds the writers enforce, once:
//! [`tunebirch_artwork::media::image::artwork::store_image`] bounds only what a scan writes, and
//! `scanner::file_is_current` never re-derives an unchanged track's cover.
//!
//! **Not a migration.** It is a slow pass over a rebuildable cache, and a migration failure
//! is fatal at boot. Nothing is deleted here: a re-encoded cover lands under a new hash, and the
//! file it replaces is left for the sweep.

use std::path::{Path, PathBuf};

use crate::state::AppState;
use crate::tasks::{TaskSpawner, one_shot};
use tunebirch_artwork::media::image::artwork;
use tunebirch_core::config::{Paths, stored_artwork_path};
use tunebirch_core::error::{AppError, AppResult};
use tunebirch_store::database::DbPool;
use tunebirch_store::database::queries;

/// What the pass did, for one log line at the end.
#[derive(Default)]
struct Outcome {
    /// Files re-stored inside the bounds, their rows re-pointed.
    rewritten: u32,
    /// What those files weighed and what replaced them, which bounding can make the larger.
    bytes_before: u64,
    bytes_after: u64,
    /// Inside both bounds, over only the byte bound with nothing smaller to store, or unreadable.
    left_alone: u32,
}

/// [`one_shot::OnFailure::Mark`]: a half-normalized store is still correct, every row naming a
/// file that exists, and a retry each launch buys nothing a rescan wouldn't.
pub fn spawn(spawner: &TaskSpawner, state: &AppState) {
    one_shot::spawn(
        spawner,
        state,
        one_shot::Sweep {
            label: "Artwork renormalize",
            marker: "artwork_store_bounded",
            done: |flags| flags.artwork_store_bounded,
            mark: |flags| flags.artwork_store_bounded = true,
            on_failure: one_shot::OnFailure::Mark,
        },
        |state| async move { renormalize(&state.db, &state.paths).await },
    );
}

async fn renormalize(db: &DbPool, paths: &Paths) -> AppResult<()> {
    let stored = queries::artwork::referenced_paths(db).await?;
    if stored.is_empty() {
        return Ok(());
    }

    // Referenced store files only: an orphan is the sweep's, and an absolute value names a file
    // outside the stores. `store_image` re-checks the bounds, so handing it everything gives
    // pre-filtering's answer without a second copy of its rules.
    let in_stores: Vec<(String, PathBuf)> = stored
        .into_iter()
        .filter(|stored| Path::new(stored).is_relative())
        .map(|stored| {
            let file = paths.artwork_file(&stored);
            (stored, file)
        })
        .collect();
    let steps = tokio::task::spawn_blocking(move || restore_each(&in_stores))
        .await
        .map_err(AppError::io_source)?;

    let mut outcome = Outcome::default();
    let mut moves = Vec::new();
    for step in steps {
        match step {
            Step::Unchanged => outcome.left_alone += 1,
            Step::Rewritten { from, to, bytes_before, bytes_after } => {
                moves.push((from, to));
                outcome.rewritten += 1;
                outcome.bytes_before += bytes_before;
                outcome.bytes_after += bytes_after;
            }
        }
    }

    if moves.is_empty() {
        return Ok(());
    }

    // One transaction, so no row ever names a file the sweep below may retire.
    queries::artwork::repoint_all(db, moves).await?;
    log::info!(
        "Normalized {} stored cover(s), {} KiB to {} KiB ({} left alone)",
        outcome.rewritten,
        outcome.bytes_before / 1024,
        outcome.bytes_after / 1024,
        outcome.left_alone
    );

    // Awaited rather than left to the next scan: the originals become orphans only through the
    // re-points above, so no earlier sweep could see them.
    super::artwork_sweep::run(db, paths).await.map(drop)
}

/// One file's verdict.
enum Step {
    /// Inside both bounds, unreadable, or over only the byte bound with nothing smaller to store.
    Unchanged,
    Rewritten {
        from: String,
        to: String,
        bytes_before: u64,
        bytes_after: u64,
    },
}

/// **Blocking**, and serial where `retroactive_hash` fans out: each step holds a whole decoded
/// source, and `MAX_SOURCE_DIM` sets no useful ceiling on one of those per worker.
fn restore_each(in_stores: &[(String, PathBuf)]) -> Vec<Step> {
    in_stores.iter().map(|(stored, file)| restore_one(stored, file)).collect()
}

fn restore_one(stored: &str, file: &Path) -> Step {
    let Some(dir) = file.parent() else {
        return Step::Unchanged;
    };
    let Ok(bytes) = std::fs::read(file) else {
        // A row pointing at a file that isn't there is the sweep's problem, not this pass's.
        return Step::Unchanged;
    };
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("jpg");

    let Some(restored) = artwork::store_image(&bytes, ext, dir) else {
        return Step::Unchanged;
    };
    let to = stored_artwork_path(&restored);
    if to == stored {
        return Step::Unchanged;
    }

    let bytes_before = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let bytes_after = std::fs::metadata(&restored).map_or(0, |meta| meta.len());
    Step::Rewritten { from: stored.to_owned(), to, bytes_before, bytes_after }
}

#[cfg(test)]
#[path = "tests/artwork_renormalize_tests.rs"]
mod tests;
