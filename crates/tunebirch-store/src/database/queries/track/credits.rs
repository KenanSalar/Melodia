//! A track's people and genres read as rows, for the editor and the lyrics lookup.

use std::collections::HashMap;

use crate::database::{DbPool, chunked_in_query, sql};
use tunebirch_core::entities::artist::{ArtistCredit, CreditedArtist};
use tunebirch_core::entities::credits::{CreditRole, RoleCredit, RoleCredits};
use tunebirch_core::entities::genre::GenreList;
use tunebirch_core::error::AppError;

/// Each track's ordered artist credit, plus the credit its album carries, for Edit-Tags over a
/// selection; a single track reads its credit off the file. Two queries, the credits hanging off
/// different parents that one join would multiply.
pub async fn get_track_credits_by_ids(
    db: &DbPool,
    ids: &[i64],
) -> Result<HashMap<i64, (ArtistCredit, ArtistCredit)>, AppError> {
    let capacity = ids.len();
    let ids = ids.to_vec();
    let (track_rows, album_rows) = db
        .read(move |conn| {
            let track_rows: Vec<(i64, String, String)> =
                chunked_in_query(conn, &ids, |placeholders| {
                    format!(
                        "SELECT ta.track_id, a.name, ta.join_phrase \
                         FROM track_artists ta JOIN artists a ON a.id = ta.artist_id \
                         WHERE ta.track_id IN ({placeholders}) ORDER BY ta.track_id, ta.position"
                    )
                })?;
            let album_rows: Vec<(i64, String, String)> =
                chunked_in_query(conn, &ids, |placeholders| {
                    format!(
                        "SELECT t.id, a.name, aa.join_phrase \
                         FROM tracks t \
                         JOIN album_artists aa ON aa.album_id = t.album_id \
                         JOIN artists a ON a.id = aa.artist_id \
                         WHERE t.id IN ({placeholders}) ORDER BY t.id, aa.position"
                    )
                })?;
            Ok((track_rows, album_rows))
        })
        .await?;

    let mut out: HashMap<i64, (ArtistCredit, ArtistCredit)> = HashMap::with_capacity(capacity);
    for (id, artists) in group_credits(track_rows) {
        out.entry(id).or_default().0 = ArtistCredit::new(artists);
    }
    for (id, artists) in group_credits(album_rows) {
        out.entry(id).or_default().1 = ArtistCredit::new(artists);
    }
    Ok(out)
}

/// Every track's role credits, keyed by track id.
///
/// A role this build doesn't know is skipped: a newer version's database can hold one, and
/// dropping it beats inventing a variant.
pub async fn get_track_role_credits_by_ids(
    db: &DbPool,
    ids: &[i64],
) -> Result<HashMap<i64, RoleCredits>, AppError> {
    let ids = ids.to_vec();
    let rows: Vec<(i64, String, String, String)> = db
        .read(move |conn| {
            chunked_in_query(conn, &ids, |placeholders| {
                format!(
                    "SELECT tc.track_id, a.name, tc.role, tc.detail \
                     FROM track_credits tc JOIN artists a ON a.id = tc.artist_id \
                     WHERE tc.track_id IN ({placeholders}) ORDER BY tc.track_id, tc.position"
                )
            })
        })
        .await?;

    let mut grouped: HashMap<i64, Vec<RoleCredit>> = HashMap::new();
    for (id, name, role, detail) in rows {
        let Some(role) = CreditRole::from_db_str(&role) else {
            continue;
        };
        grouped.entry(id).or_default().push(RoleCredit { role, name, detail });
    }
    Ok(grouped.into_iter().map(|(id, credits)| (id, RoleCredits::new(credits))).collect())
}

/// Every track's genres, keyed by track id, read as rows for `get_tag_edit_rows_by_ids`' reason.
pub async fn get_track_genres_by_ids(
    db: &DbPool,
    ids: &[i64],
) -> Result<HashMap<i64, GenreList>, AppError> {
    let ids = ids.to_vec();
    let rows: Vec<(i64, String)> = db
        .read(move |conn| {
            chunked_in_query(conn, &ids, |placeholders| {
                format!(
                    "SELECT tg.track_id, g.name \
                     FROM track_genres tg JOIN genres g ON g.id = tg.genre_id \
                     WHERE tg.track_id IN ({placeholders}) ORDER BY tg.track_id, tg.position"
                )
            })
        })
        .await?;

    let mut grouped: HashMap<i64, Vec<String>> = HashMap::new();
    for (id, name) in rows {
        grouped.entry(id).or_default().push(name);
    }
    Ok(grouped.into_iter().map(|(id, names)| (id, GenreList::new(names))).collect())
}

/// One track's ordered artist credit without the album's, for the lyrics lookup.
pub async fn get_track_credit(db: &DbPool, id: i64) -> Result<ArtistCredit, AppError> {
    let rows: Vec<(String, String)> = db
        .read(move |conn| {
            sql::fetch_all(
                conn,
                "SELECT a.name, ta.join_phrase \
                 FROM track_artists ta JOIN artists a ON a.id = ta.artist_id \
                 WHERE ta.track_id = ? ORDER BY ta.position",
                (id,),
            )
        })
        .await?;

    Ok(ArtistCredit::new(
        rows.into_iter().map(|(name, join_phrase)| CreditedArtist { name, join_phrase }).collect(),
    ))
}

/// Collapse `(parent id, name, join phrase)` rows into one credit per parent, keeping the order
/// the query returned them in.
fn group_credits(rows: Vec<(i64, String, String)>) -> HashMap<i64, Vec<CreditedArtist>> {
    let mut grouped: HashMap<i64, Vec<CreditedArtist>> = HashMap::new();
    for (id, name, join_phrase) in rows {
        grouped.entry(id).or_default().push(CreditedArtist { name, join_phrase });
    }
    grouped
}
