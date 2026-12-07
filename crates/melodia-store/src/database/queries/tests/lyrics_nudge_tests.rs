//! A track's kept nudge: one row, gone with its track, and never the reason a write fails.

use super::*;
use crate::database::queries::fixtures::numbered_library;

async fn kept(db: &DbPool, track_id: i64) -> Result<Option<([u8; 16], i64)>, AppError> {
    Ok(read(db, track_id).await?.map(|stored| (stored.sheet, stored.nudge_ms)))
}

async fn delete_track(db: &DbPool, id: i64) -> Result<(), AppError> {
    db.write(move |conn| sql::execute(conn, "DELETE FROM tracks WHERE id = ?", (id,))).await?;
    Ok(())
}

#[tokio::test]
async fn a_kept_nudge_replaces_the_track_s_last() -> Result<(), AppError> {
    let (db, ids) = numbered_library(1).await?;
    keep(&db, ids[0], StoredNudge { sheet: [1; 16], nudge_ms: 300 }).await?;

    keep(&db, ids[0], StoredNudge { sheet: [2; 16], nudge_ms: -500 }).await?;

    assert_eq!(kept(&db, ids[0]).await?, Some(([2; 16], -500)));
    Ok(())
}

#[tokio::test]
async fn a_forgotten_nudge_reads_as_none() -> Result<(), AppError> {
    let (db, ids) = numbered_library(1).await?;
    keep(&db, ids[0], StoredNudge { sheet: [1; 16], nudge_ms: 300 }).await?;

    forget(&db, ids[0]).await?;

    assert_eq!(kept(&db, ids[0]).await?, None);
    Ok(())
}

/// The stepper's release keeps the nudge, which can land after a scan removed the track.
#[tokio::test]
async fn a_nudge_for_a_track_gone_since_is_dropped_rather_than_failing() -> Result<(), AppError> {
    let (db, ids) = numbered_library(1).await?;
    delete_track(&db, ids[0]).await?;

    keep(&db, ids[0], StoredNudge { sheet: [1; 16], nudge_ms: 300 }).await?;

    assert_eq!(kept(&db, ids[0]).await?, None);
    Ok(())
}

/// Counted across the table, a deleted track's id being free for the next insert.
#[tokio::test]
async fn a_removed_track_takes_its_nudge_with_it() -> Result<(), AppError> {
    let (db, ids) = numbered_library(1).await?;
    keep(&db, ids[0], StoredNudge { sheet: [1; 16], nudge_ms: 300 }).await?;

    delete_track(&db, ids[0]).await?;

    let rows: i64 =
        db.read(|conn| sql::fetch_one(conn, "SELECT COUNT(*) FROM lyrics_nudges", ())).await?;
    assert_eq!(rows, 0);
    Ok(())
}
