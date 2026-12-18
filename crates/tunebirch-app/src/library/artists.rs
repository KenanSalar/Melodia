//! Artist reads, and the start of a picture lookup. The grid's ids and cards are
//! `library::keyset`'s.

use crate::services;
use crate::state::AppState;
use tunebirch_core::entities::{album, artist};
use tunebirch_core::error::AppError;
use tunebirch_store::database::{DbPool, queries};

/// Looks the missing artist pictures up now, for the switch turned back on, rather than at the
/// next scan.
pub fn look_up_missing_images(state: &AppState) {
    services::artist_images::spawn_fetch(state);
}

/// Stats for a single artist, or `AppError::NotFound` if the id is gone.
pub async fn get_artist_detail(db: &DbPool, id: i64) -> Result<artist::ArtistStats, AppError> {
    queries::artist::get_artist_by_id(db, id).await
}

/// In the Albums grid's `AlbumStats` shape, for the Artist Detail header's Albums section.
pub async fn get_artist_albums(
    db: &DbPool,
    artist_id: i64,
) -> Result<Vec<album::AlbumStats>, AppError> {
    queries::album::get_albums_by_artist(db, artist_id).await
}
