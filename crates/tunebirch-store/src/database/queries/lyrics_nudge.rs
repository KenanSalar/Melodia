//! A listener's timing nudge for a track's lyrics, one row per track, applying only while its print
//! matches the track's sheet (`library::lyrics::nudge`).

use std::collections::HashMap;

use rusqlite::Transaction;

use crate::database::rows::by_name;
use crate::database::sql::{self, Sql};
use crate::database::{DbPool, MAX_BINDS_PER_STATEMENT, values_placeholders};
use tunebirch_core::error::AppError;

#[derive(Debug, Clone, Copy)]
pub struct StoredNudge {
    pub sheet: [u8; 16],
    pub nudge_ms: i64,
}

by_name!(StoredNudge { sheet, nudge_ms });

pub async fn read(db: &DbPool, track_id: i64) -> Result<Option<StoredNudge>, AppError> {
    db.read(move |conn| {
        sql::fetch_optional(
            conn,
            "SELECT sheet, nudge_ms FROM lyrics_nudges WHERE track_id = ?",
            (track_id,),
        )
    })
    .await
}

/// Replaces the track's nudge. A track deleted since its sheet was drawn is skipped rather than
/// failing the foreign key.
pub async fn keep(db: &DbPool, track_id: i64, nudge: StoredNudge) -> Result<(), AppError> {
    db.write(move |conn| {
        sql::execute(
            conn,
            "INSERT OR REPLACE INTO lyrics_nudges (track_id, sheet, nudge_ms) \
             SELECT id, ?2, ?3 FROM tracks WHERE id = ?1",
            (track_id, nudge.sheet, nudge.nudge_ms),
        )
    })
    .await?;
    Ok(())
}

pub async fn forget(db: &DbPool, track_id: i64) -> Result<(), AppError> {
    db.write(move |conn| {
        sql::execute(conn, "DELETE FROM lyrics_nudges WHERE track_id = ?", (track_id,))
    })
    .await?;
    Ok(())
}

/// Gives each keeper with no nudge of its own its spares', ahead of their delete cascading them
/// away. Lowest spare first, since the first insert wins, sorted here as an `ORDER BY` holds per
/// chunk only.
pub(crate) fn carry_to_keepers(
    tx: &Transaction<'_>,
    keeper_of: &HashMap<i64, i64>,
) -> Result<(), AppError> {
    const BINDS_PER_PAIR: usize = 2;
    let mut pairs: Vec<(i64, i64)> =
        keeper_of.iter().map(|(&spare, &keeper)| (spare, keeper)).collect();
    pairs.sort_unstable();

    for chunk in pairs.chunks(MAX_BINDS_PER_STATEMENT / BINDS_PER_PAIR) {
        let rows = values_placeholders(chunk.len(), BINDS_PER_PAIR);
        let mut sql = Sql::vouched(format!(
            "WITH v(spare, keeper) AS (VALUES {rows}) \
             INSERT OR IGNORE INTO lyrics_nudges (track_id, sheet, nudge_ms) \
             SELECT v.keeper, n.sheet, n.nudge_ms \
             FROM v JOIN lyrics_nudges n ON n.track_id = v.spare ORDER BY v.spare"
        ));
        for (spare, keeper) in chunk {
            sql.bind(*spare).bind(*keeper);
        }
        sql.execute(tx)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests/lyrics_nudge_tests.rs"]
mod tests;
