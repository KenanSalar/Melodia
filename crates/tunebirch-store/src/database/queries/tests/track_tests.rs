use std::collections::HashSet;

use lofty::file::FileType;

use crate::database::DbPool;
use crate::database::bulk::IDS_AFTER_HEAD;
use crate::database::queries;
use crate::database::queries::fixtures::*;
use crate::database::sql::{self, Sql};
use tunebirch_core::entities::smart_criteria::Draw;
use tunebirch_core::entities::track::TrackMeta;
use tunebirch_core::entities::track_list::{
    MostPlayedTotals, SortDir, TrackListScope, TrackOrder, TrackSortField,
};
use tunebirch_core::error::AppError;
use tunebirch_core::utils::needle::{Needle, fold_needle};

async fn seed_db() -> Result<DbPool, AppError> {
    let db = DbPool::test_pool().await?;
    queries::folder::insert_folder(&db, "/music", true).await?;
    insert_test_track(&db, "/music/alpha.mp3", "Alpha", "Zeta Artist", "B Album", "Pop").await?;
    insert_test_track(&db, "/music/beta.mp3", "Beta", "Alpha Artist", "A Album", "Rock").await?;
    insert_test_track(&db, "/music/gamma.mp3", "Gamma", "Alpha Artist", "A Album", "Rock").await?;
    Ok(db)
}

/// [`seed_db`]'s three tracks, inserted **back-to-front** so that rowid order
/// is the reverse of `sort_key` order. Identical in every other respect.
///
/// The two ordering pins below need it, and neither works without it.
/// `seed_db` inserts already sorted, so there rowid order and `sort_key` order
/// are the same sequence and an assertion over it is satisfied by a bare table
/// scan — the `ORDER BY` can go missing with nothing failing, which is exactly
/// what happened to the test this one replaced.
///
/// `seed_db` itself can't just be reversed:
/// [`the_hero_mosaic_leads_with_the_covers_the_most_played_tab_shows`] reads its
/// insertion order as the rowid order its tiebreakers have to *beat*, so
/// flipping it would hand that test the answer it exists to prove.
async fn seed_db_inserted_backwards() -> Result<DbPool, AppError> {
    let db = DbPool::test_pool().await?;
    queries::folder::insert_folder(&db, "/music", true).await?;
    insert_test_track(&db, "/music/gamma.mp3", "Gamma", "Alpha Artist", "A Album", "Rock").await?;
    insert_test_track(&db, "/music/beta.mp3", "Beta", "Alpha Artist", "A Album", "Rock").await?;
    insert_test_track(&db, "/music/alpha.mp3", "Alpha", "Zeta Artist", "B Album", "Pop").await?;
    Ok(db)
}

async fn first_track_id(db: &DbPool) -> Result<i64, AppError> {
    db.read(|conn| sql::fetch_one(conn, "SELECT id FROM tracks LIMIT 1", ())).await
}

async fn ids_in_insert_order(db: &DbPool) -> Result<Vec<i64>, AppError> {
    db.read(|conn| sql::fetch_all(conn, "SELECT id FROM tracks ORDER BY id", ())).await
}

async fn hash_of(db: &DbPool, id: i64) -> Result<Option<String>, AppError> {
    db.read(move |conn| sql::fetch_one(conn, "SELECT file_hash FROM tracks WHERE id = ?", (id,)))
        .await
}

/// Clears a track's hash, as a row from before hashing reads.
async fn clear_hash(db: &DbPool, id: i64) -> Result<(), AppError> {
    db.write(move |conn| {
        sql::execute(conn, "UPDATE tracks SET file_hash = NULL WHERE id = ?", (id,))
    })
    .await?;
    Ok(())
}

/// Alpha played in January, Beta in June.
async fn play_alpha_then_beta(db: &DbPool) -> Result<(), AppError> {
    execute(
        db,
        "UPDATE tracks SET last_played = '2026-01-01T00:00:00+00:00' WHERE title = 'Alpha'; \
         UPDATE tracks SET last_played = '2026-06-01T00:00:00+00:00' WHERE title = 'Beta'",
    )
    .await
}

/// The whole-table fetches hand back one fixed order, and both retained-row
/// views document it as the order they permute *from*. It stopped being a
/// default when `track_list_order_by`'s other arms went — nothing asks for
/// anything else — so this is now the only ordering claim SQL makes about a
/// track list, and the one worth pinning.
///
/// Seeded backwards, because the ordinary fixture cannot pin it — see
/// [`seed_db_inserted_backwards`].
#[tokio::test]
async fn a_whole_table_fetch_comes_back_in_sort_key_order() -> Result<(), AppError> {
    let db = seed_db_inserted_backwards().await?;
    let tracks = queries::track::get_all_tracks(&db).await?;
    let titles: Vec<&str> = tracks.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["Alpha", "Beta", "Gamma"]);
    Ok(())
}

#[tokio::test]
async fn get_tracks_by_album() -> Result<(), AppError> {
    let db = seed_db().await?;
    let album_id: i64 = db
        .read(|conn| sql::fetch_one(conn, "SELECT id FROM albums WHERE name = 'A Album'", ()))
        .await?;
    let tracks = queries::track::get_tracks_by_album(&db, album_id).await?;
    assert_eq!(tracks.len(), 2);
    Ok(())
}

#[tokio::test]
async fn get_tracks_by_artist() -> Result<(), AppError> {
    let db = seed_db().await?;
    let artist_id: i64 = db
        .read(|conn| sql::fetch_one(conn, "SELECT id FROM artists WHERE name = 'Alpha Artist'", ()))
        .await?;
    let tracks = queries::track::get_tracks_by_artist(&db, artist_id).await?;
    assert_eq!(tracks.len(), 2);
    Ok(())
}

#[tokio::test]
async fn get_tracks_by_genre() -> Result<(), AppError> {
    let db = seed_db().await?;
    let genre_id: i64 = db
        .read(|conn| sql::fetch_one(conn, "SELECT id FROM genres WHERE name = 'Rock'", ()))
        .await?;
    let tracks = queries::track::get_tracks_by_genre(&db, genre_id).await?;
    assert_eq!(tracks.len(), 2);
    Ok(())
}

#[tokio::test]
async fn get_track_by_id_happy_path() -> Result<(), AppError> {
    let db = seed_db().await?;
    let id = first_track_id(&db).await?;
    let t = queries::track::get_track_by_id(&db, id).await?;
    assert_eq!(t.id, id);
    Ok(())
}

#[tokio::test]
async fn get_track_by_id_not_found() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let result = queries::track::get_track_by_id(&db, 99999).await;
    assert!(result.is_err());
    Ok(())
}

#[tokio::test]
async fn get_tracks_by_ids_preserves_order() -> Result<(), AppError> {
    let db = seed_db().await?;
    let all = queries::track::get_all_tracks(&db).await?;
    let ids: Vec<i64> = vec![all[2].id, all[0].id, all[1].id];
    let result = queries::track::get_tracks_by_ids(&db, &ids).await?;
    assert_eq!(result.len(), 3);
    assert_eq!(result[0].id, all[2].id);
    assert_eq!(result[1].id, all[0].id);
    assert_eq!(result[2].id, all[1].id);
    Ok(())
}

#[tokio::test]
async fn get_tracks_by_ids_skips_missing() -> Result<(), AppError> {
    let db = seed_db().await?;
    let all = queries::track::get_all_tracks(&db).await?;
    let ids = vec![all[0].id, 99999];
    let result = queries::track::get_tracks_by_ids(&db, &ids).await?;
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].id, all[0].id);
    Ok(())
}

/// `TrackMeta` is the one of `entities::track`'s five hand-maintained `SELECT` lists that no
/// test selects, and a list that has drifted from its `FromRow` struct fails at fetch time
/// with nothing at compile time to catch it. The whole struct is compared rather than the
/// call: `Ok` says the columns exist, not that the fields received them.
#[tokio::test]
async fn the_chip_row_projection_reads_every_column_it_declares() -> Result<(), AppError> {
    let db = seed_db().await?;
    let id = id_of(&db, "Alpha").await?;

    let meta = queries::track::get_track_meta(&db, id).await?;

    assert_eq!(
        meta,
        Some(TrackMeta {
            id,
            codec: Some("Mpeg".to_owned()),
            bitrate: Some(320),
            sample_rate: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            year: Some(2024),
            genre: Some("Pop".to_owned()),
        })
    );
    Ok(())
}

/// A miss is `None` and not an error, which is what lets the chip row paint empty where its
/// `get_track_by_id` neighbour raises for the same input. The return type holds that much on
/// its own; what this adds is that the predicate selects by the id it was handed, since a
/// broken one hands back the first row in the table and reads as a hit.
#[tokio::test]
async fn a_missing_id_has_no_chip_row() -> Result<(), AppError> {
    let db = seed_db().await?;
    assert_eq!(queries::track::get_track_meta(&db, 99999).await?, None);
    Ok(())
}

#[tokio::test]
async fn get_track_file_path_happy_path() -> Result<(), AppError> {
    let db = seed_db().await?;
    let id = id_of(&db, "Beta").await?;
    assert_eq!(
        queries::track::get_track_file_path(&db, id).await?.as_deref(),
        Some("/music/beta.mp3")
    );
    Ok(())
}

#[tokio::test]
async fn get_track_file_path_not_found() -> Result<(), AppError> {
    let db = seed_db().await?;
    assert_eq!(queries::track::get_track_file_path(&db, 99999).await?, None);
    Ok(())
}

/// The diagnostics bundle reports this as library shape, so a reader treats it as fact about
/// the user's install. Both partitions: an empty library reads zero rather than failing.
#[tokio::test]
async fn count_tracks_counts_the_whole_table() -> Result<(), AppError> {
    let db = seed_db().await?;
    assert_eq!(queries::track::count_tracks(&db).await?, 3);
    Ok(())
}

#[tokio::test]
async fn count_tracks_on_an_empty_library_is_zero() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    assert_eq!(queries::track::count_tracks(&db).await?, 0);
    Ok(())
}

#[tokio::test]
async fn update_play_count_increments() -> Result<(), AppError> {
    let db = seed_db().await?;
    let id = first_track_id(&db).await?;

    queries::track::update_play_count(&db, id).await?;
    queries::track::update_play_count(&db, id).await?;

    let t = queries::track::get_track_by_id(&db, id).await?;
    assert_eq!(t.play_count, 2);
    assert!(t.last_played.is_some());
    Ok(())
}

#[tokio::test]
async fn update_skip_count_increments() -> Result<(), AppError> {
    let db = seed_db().await?;
    let id = first_track_id(&db).await?;

    queries::track::update_skip_count(&db, id).await?;

    let t = queries::track::get_track_by_id(&db, id).await?;
    assert_eq!(t.skip_count, 1);
    Ok(())
}

#[tokio::test]
async fn update_last_position() -> Result<(), AppError> {
    let db = seed_db().await?;
    let id = first_track_id(&db).await?;

    queries::track::update_last_position(&db, id, 45_000).await?;

    let t = queries::track::get_track_by_id(&db, id).await?;
    assert_eq!(t.last_position, 45_000);
    Ok(())
}

#[tokio::test]
async fn get_tracks_in_directory_direct_only() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    // `get_tracks_in_directory` bounds its range with the native separator, so a hardcoded `/`
    // wouldn't match on Windows.
    let sep = std::path::MAIN_SEPARATOR_STR;
    let dir = format!("{sep}music");
    let direct = format!("{dir}{sep}song.mp3");
    let nested = format!("{dir}{sep}sub{sep}nested.mp3");

    queries::folder::insert_folder(&db, &dir, true).await?;
    insert_test_track(&db, &direct, "Direct", "A", "B", "C").await?;
    insert_test_track(&db, &nested, "Nested", "A", "B", "C").await?;

    let tracks = queries::track::get_tracks_in_directory(&db, &dir).await?;
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].row.title, "Direct");
    Ok(())
}

#[tokio::test]
async fn get_track_ids_by_paths() -> Result<(), AppError> {
    let db = seed_db().await?;
    let paths = vec![
        "/music/alpha.mp3".to_owned(),
        "/music/beta.mp3".to_owned(),
        "/nonexistent.mp3".to_owned(),
    ];
    let found = queries::track::get_track_ids_by_paths(&db, &paths).await?;
    assert_eq!(found.ids("/music/alpha.mp3").count(), 1);
    assert_eq!(found.ids("/music/beta.mp3").count(), 1);
    assert!(!found.contains("/nonexistent.mp3"));
    Ok(())
}

#[tokio::test]
async fn get_track_ids_by_hashes() -> Result<(), AppError> {
    let db = seed_db().await?;
    // `make_test_metadata` sets file_hash = blake3(title), so each seeded
    // track's hash is deterministic from its title.
    let alpha = blake3::hash(b"Alpha").to_hex().to_string();
    let beta = blake3::hash(b"Beta").to_hex().to_string();
    let unknown = blake3::hash(b"Nope").to_hex().to_string();

    let found = queries::track::get_track_ids_by_hashes(
        &db,
        vec![alpha.clone(), beta.clone(), unknown.clone()],
    )
    .await?;

    assert!(found.contains(&alpha));
    assert!(found.contains(&beta));
    assert!(!found.contains(&unknown));

    // The alpha hash resolves to the same id as the alpha path.
    let by_path =
        queries::track::get_track_ids_by_paths(&db, &["/music/alpha.mp3".to_owned()]).await?;
    assert_eq!(
        found.ids(&alpha).collect::<Vec<_>>(),
        by_path.ids("/music/alpha.mp3").collect::<Vec<_>>()
    );
    Ok(())
}

// --- Batch hash update tests ---

#[tokio::test]
async fn batch_update_hashes_sets_values() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    queries::folder::insert_folder(&db, "/music", true).await?;
    let id = insert_test_track(&db, "/music/song.mp3", "Song", "Art", "Alb", "Rock").await?;

    // Clear the hash to simulate an old track
    clear_hash(&db, id).await?;

    let new_hash = "e".repeat(64);
    let mtime = Some("2025-01-01T00:00:00+00:00".to_owned());
    queries::track::batch_update_hashes(&db, vec![(id, new_hash.clone(), mtime.clone())]).await?;

    let row: (Option<String>, Option<String>) = db
        .read(move |conn| {
            sql::fetch_one(conn, "SELECT file_hash, date_modified FROM tracks WHERE id = ?", (id,))
        })
        .await?;
    assert_eq!(row.0.as_deref(), Some(new_hash.as_str()));
    assert_eq!(row.1, mtime);
    Ok(())
}

#[tokio::test]
async fn get_unhashed_track_paths_finds_null_hashes() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    queries::folder::insert_folder(&db, "/music", true).await?;
    let id = insert_test_track(&db, "/music/song.mp3", "Song", "Art", "Alb", "Rock").await?;

    // Clear the hash
    clear_hash(&db, id).await?;

    let unhashed = queries::track::get_unhashed_track_paths(&db).await?;
    assert_eq!(unhashed.len(), 1);
    assert_eq!(unhashed[0].0, id);
    assert_eq!(unhashed[0].1, "/music/song.mp3");
    Ok(())
}

// --- Favorites tests ---

#[tokio::test]
async fn set_favorite_flips_flag() -> Result<(), AppError> {
    let db = seed_db().await?;
    let id = first_track_id(&db).await?;

    // Initially not favorite
    let t = queries::track::get_track_by_id(&db, id).await?;
    assert!(!t.is_favorite);

    // Set to favorite
    queries::track::set_favorite(&db, &[id], true).await?;
    let t = queries::track::get_track_by_id(&db, id).await?;
    assert!(t.is_favorite);

    // Set back to not favorite
    queries::track::set_favorite(&db, &[id], false).await?;
    let t = queries::track::get_track_by_id(&db, id).await?;
    assert!(!t.is_favorite);
    Ok(())
}

#[tokio::test]
async fn set_favorite_empty_ids_is_noop() -> Result<(), AppError> {
    let db = seed_db().await?;
    // Should not error
    queries::track::set_favorite(&db, &[], true).await?;
    Ok(())
}

/// Every selection also names a track the library doesn't hold, as one deleted under the menu
/// would.
#[tokio::test]
async fn unfavoriting_answers_only_the_tracks_that_carried_a_heart() -> Result<(), AppError> {
    /// Positions in the seed's tracks.
    type Rows = &'static [usize];
    const NO_SUCH_TRACK: i64 = 9_999;
    let rows: [(&str, Rows, Rows, Rows); 3] = [
        ("a mixed selection", &[0, 2], &[0, 1, 2], &[0, 2]),
        ("a selection with no heart", &[], &[0, 1], &[]),
        ("a heart outside the selection", &[1], &[0, 2], &[]),
    ];
    for (what, hearted, handed, expected) in rows {
        let db = seed_db().await?;
        let ids: Vec<i64> =
            queries::track::get_all_tracks(&db).await?.iter().map(|t| t.id).collect();
        let pick = |rows: &[usize]| -> Vec<i64> { rows.iter().map(|&row| ids[row]).collect() };
        queries::track::set_favorite(&db, &pick(hearted), true).await?;
        let mut handed = pick(handed);
        handed.push(NO_SUCH_TRACK);

        let mut cleared = queries::track::unfavorite(&db, handed).await?;

        cleared.sort_unstable();
        assert_eq!(cleared, pick(expected), "{what}");
    }
    Ok(())
}

/// One heart still on after a removal is a track the user just took out of Favorites.
#[tokio::test]
async fn unfavoriting_takes_every_heart_it_answers() -> Result<(), AppError> {
    let db = seed_db().await?;
    let ids: Vec<i64> = queries::track::get_all_tracks(&db).await?.iter().map(|t| t.id).collect();
    queries::track::set_favorite(&db, &ids, true).await?;

    queries::track::unfavorite(&db, ids[..2].to_vec()).await?;

    let hearted: Vec<i64> = db
        .read(|conn| sql::fetch_all(conn, "SELECT id FROM tracks WHERE is_favorite = 1", ()))
        .await?;
    assert_eq!(hearted, [ids[2]]);
    Ok(())
}

#[tokio::test]
async fn set_rating_updates_value() -> Result<(), AppError> {
    let db = seed_db().await?;
    let id = first_track_id(&db).await?;

    // Default rating is 0 (unrated).
    let t = queries::track::get_track_by_id(&db, id).await?;
    assert_eq!(t.rating, 0);

    queries::track::set_rating(&db, &[id], 4).await?;
    let t = queries::track::get_track_by_id(&db, id).await?;
    assert_eq!(t.rating, 4);

    // Clearing back to 0 works.
    queries::track::set_rating(&db, &[id], 0).await?;
    let t = queries::track::get_track_by_id(&db, id).await?;
    assert_eq!(t.rating, 0);
    Ok(())
}

#[tokio::test]
async fn set_rating_targets_only_given_ids() -> Result<(), AppError> {
    let db = seed_db().await?;
    let all = queries::track::get_all_tracks(&db).await?;
    assert_eq!(all.len(), 3, "test setup: the seed's three tracks");

    queries::track::set_rating(&db, &[all[0].id], 5).await?;

    let rated = queries::track::get_track_by_id(&db, all[0].id).await?;
    assert_eq!(rated.rating, 5);
    // Untargeted rows stay at the default 0.
    for other in &all[1..] {
        let t = queries::track::get_track_by_id(&db, other.id).await?;
        assert_eq!(t.rating, 0, "id {} must be untouched", other.id);
    }
    Ok(())
}

#[tokio::test]
async fn set_rating_empty_ids_is_noop() -> Result<(), AppError> {
    let db = seed_db().await?;
    // Should not error.
    queries::track::set_rating(&db, &[], 3).await?;
    Ok(())
}

/// One id past what a statement carries beside its value, so the write spans two chunks and a
/// loop that ran only its first would leave the last track unrated.
#[tokio::test]
async fn set_rating_rates_every_id_past_one_statements_budget() -> Result<(), AppError> {
    let tracks = IDS_AFTER_HEAD + 1;
    let (db, ids) = numbered_library(tracks).await?;

    queries::track::set_rating(&db, &ids, 4).await?;

    assert_eq!(rows_counted(&db, "rating", 4).await?, i64::try_from(tracks).unwrap_or(i64::MAX));
    Ok(())
}

#[tokio::test]
async fn get_favorite_stats_orders_artwork_by_play_count() -> Result<(), AppError> {
    let db = seed_db().await?;
    let all = queries::track::get_all_tracks(&db).await?;
    let ids: Vec<i64> = all.iter().map(|t| t.id).collect();
    queries::track::set_favorite(&db, &ids, true).await?;

    // Distinct artworks — first pass returns these in play_count DESC order.
    execute(
        &db,
        "UPDATE tracks SET artwork_path = '/art/alpha.jpg', play_count = 1 WHERE title = 'Alpha';
         UPDATE tracks SET artwork_path = '/art/beta.jpg', play_count = 9 WHERE title = 'Beta';
         UPDATE tracks SET artwork_path = '/art/gamma.jpg', play_count = 5 WHERE title = 'Gamma'",
    )
    .await?;

    let stats = queries::track::get_favorite_stats(&db).await?;
    assert_eq!(stats.count, 3);
    // Distinct artworks only, ordered by play_count DESC — the SQL does *not*
    // duplicate paths to reach 4, `compose_cover` having a layout per count.
    assert_eq!(
        stats.artwork_paths,
        vec!["/art/beta.jpg".to_owned(), "/art/gamma.jpg".to_owned(), "/art/alpha.jpg".to_owned(),],
        "artwork_paths must be the distinct set in play_count DESC order"
    );
    Ok(())
}

#[tokio::test]
async fn get_favorite_stats_returns_distinct_artworks_no_duplicates() -> Result<(), AppError> {
    let db = seed_db().await?;
    let all = queries::track::get_all_tracks(&db).await?;
    let ids: Vec<i64> = all.iter().map(|t| t.id).collect();
    queries::track::set_favorite(&db, &ids, true).await?;

    // All three seed tracks share one artwork_path (single-album-heavy
    // library). The SQL must return that one distinct artwork *once*, not
    // duplicate it to fill 4 slots — `compose_cover` draws a lone cover
    // full-bleed rather than tiling it four times.
    execute(
        &db,
        "UPDATE tracks SET artwork_path = '/art/single.jpg' WHERE title IN ('Alpha', 'Beta', 'Gamma')",
    )
    .await?;

    let stats = queries::track::get_favorite_stats(&db).await?;
    assert_eq!(stats.count, 3);
    assert_eq!(
        stats.artwork_paths,
        vec!["/art/single.jpg".to_owned()],
        "only the one distinct artwork is returned; the mosaic component handles padding"
    );
    Ok(())
}

#[tokio::test]
async fn get_favorite_stats_empty_when_favorites_have_no_artwork() -> Result<(), AppError> {
    let db = seed_db().await?;
    let all = queries::track::get_all_tracks(&db).await?;
    let ids: Vec<i64> = all.iter().map(|t| t.id).collect();
    queries::track::set_favorite(&db, &ids, true).await?;

    // Seed leaves artwork_path as NULL — favorites exist but none have
    // covers. The mosaic should render no tiles so the FavoritesView's
    // outer `favorite_border` placeholder is what the user sees.
    //
    // One of them carries `''` instead: the scan path treats an empty
    // artwork_path as "no cover" in the same breath as NULL
    // (`ingest::flush_artwork_backfill`), so it is a value
    // that reaches this table — and it must not take a slot it can't paint.
    execute(&db, "UPDATE tracks SET artwork_path = '' WHERE title = 'Alpha'").await?;

    let stats = queries::track::get_favorite_stats(&db).await?;
    assert_eq!(stats.count, 3);
    assert!(
        stats.artwork_paths.is_empty(),
        "no artworks among favorites ⇒ empty list, got {:?}",
        stats.artwork_paths
    );
    Ok(())
}

/// The Songs band's spread, which `ui::hero_folds::fold_tracks` used to count off the resident
/// rows. Beta and Gamma share one artist and one album; the untagged Delta is credited to the
/// unknown artist, as every scan credits one, and has no album; Alpha's own pair is no favourite's.
#[tokio::test]
async fn the_favorite_spread_counts_each_artist_and_album_of_the_favorites_once()
-> Result<(), AppError> {
    let db = seed_db().await?;
    insert_test_track(&db, "/music/delta.mp3", "Delta", "", "", "").await?;
    let favorites =
        [id_of(&db, "Beta").await?, id_of(&db, "Gamma").await?, id_of(&db, "Delta").await?];
    queries::track::set_favorite(&db, &favorites, true).await?;

    let stats = queries::track::get_favorite_stats(&db).await?;

    assert_eq!((stats.count, stats.artists, stats.albums), (3, 2, 1));
    Ok(())
}

/// The hero mosaic and the Most Played tab are the same list seen two ways, so
/// they have to resolve a tie the same way. The mosaic used to rank distinct
/// covers by `MAX(play_count)` under a tiebreaker of its own, and the grid broke
/// ties not at all — so on a tie they picked different winners, and the grid's
/// own order could move between refreshes. Both now read `MOST_PLAYED_ORDER`.
#[tokio::test]
async fn the_hero_mosaic_leads_with_the_covers_the_most_played_tab_shows() -> Result<(), AppError> {
    let db = seed_db().await?;
    let all = queries::track::get_all_tracks(&db).await?;
    let ids: Vec<i64> = all.iter().map(|t| t.id).collect();
    queries::track::set_favorite(&db, &ids, true).await?;

    // Alpha and Beta are level on plays and Beta was played more recently, so
    // Beta leads. Gamma is a favorite nobody has played, carrying a cover of
    // its own — it's what pads the mosaic once the played covers run out. Every
    // cover here is distinct, so "first four" and "first four distinct" coincide
    // and the assertions below can stay about ordering.
    //
    // Which of the pair is the recent one is the whole fixture, because both
    // orders this has to reject put *Alpha* first. Drop the tiebreakers and
    // `SQLite` sorts the tied pair into a temp B-tree in rowid order, i.e. the
    // order `seed_db` inserted them. Restore the mosaic's old `MAX(date_added)
    // DESC` and it follows insertion too — so `date_added` is written here
    // against recency rather than left to the seed, and a fixture with Alpha as
    // the recent one would pass against all three queries and pin nothing.
    execute(
        &db,
        "UPDATE tracks SET artwork_path = '/art/alpha.jpg', play_count = 4, \
         last_played = '2026-01-01T00:00:00+00:00', date_added = '2026-05-01T00:00:00+00:00' \
         WHERE title = 'Alpha'; \
         UPDATE tracks SET artwork_path = '/art/beta.jpg', play_count = 4, \
         last_played = '2026-06-01T00:00:00+00:00', date_added = '2026-01-01T00:00:00+00:00' \
         WHERE title = 'Beta'; \
         UPDATE tracks SET artwork_path = '/art/gamma.jpg' WHERE title = 'Gamma'",
    )
    .await?;

    let ranked = queries::track::most_played_favorite_ids(&db, &Needle::default()).await?;
    let grid = queries::track::get_most_played_by_ids(&db, ranked).await?;
    let titles: Vec<&str> = grid.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Beta", "Alpha"],
        "a tie on play_count breaks toward the track played most recently"
    );

    // Derived from the grid rather than restated, so the day the two clauses
    // drift apart again this fails here instead of only on screen.
    let mut expected: Vec<String> = grid.iter().filter_map(|t| t.artwork_path.clone()).collect();
    expected.push("/art/gamma.jpg".to_owned());

    let stats = queries::track::get_favorite_stats(&db).await?;
    assert_eq!(
        stats.artwork_paths, expected,
        "the mosaic must lead with the Most Played tab's covers in its order, then pad from the \
         favorites that tab excludes"
    );
    Ok(())
}

#[tokio::test]
async fn get_recently_played_orders_newest_first_and_excludes_null() -> Result<(), AppError> {
    let db = seed_db().await?;

    // Distinct, lexically-ordered RFC-3339 timestamps on two tracks; leave
    // Gamma's `last_played` NULL (never played) so it must be excluded.
    play_alpha_then_beta(&db).await?;

    let rows = queries::track::get_recently_played(&db, 200).await?;
    let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["Beta", "Alpha"],
        "newest-played first; the NULL-last_played track is excluded"
    );
    Ok(())
}

#[tokio::test]
async fn get_recently_played_respects_limit() -> Result<(), AppError> {
    let db = seed_db().await?;
    play_alpha_then_beta(&db).await?;

    let rows = queries::track::get_recently_played(&db, 1).await?;
    assert_eq!(rows.len(), 1, "LIMIT caps the result set");
    assert_eq!(rows[0].title, "Beta", "the single row is the most recent");
    Ok(())
}

/// One flush stamps every play in its batch with the same `last_played`, and the page shows this
/// order as it stands, so the id settles the tie and the cap keeps whichever it puts first.
#[tokio::test]
async fn get_recently_played_breaks_a_shared_stamp_toward_the_higher_id() -> Result<(), AppError> {
    let db = seed_db().await?;
    execute(
        &db,
        "UPDATE tracks SET last_played = '2026-06-01T00:00:00+00:00' \
         WHERE title IN ('Alpha', 'Beta')",
    )
    .await?;

    let rows = queries::track::get_recently_played(&db, 200).await?;

    let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, ["Beta", "Alpha"], "Beta was inserted after Alpha");
    Ok(())
}

#[tokio::test]
async fn the_most_played_ranking_orders_by_count_and_excludes_zero() -> Result<(), AppError> {
    let db = seed_db().await?;
    insert_test_track(&db, "/music/delta.mp3", "Delta", "Zeta Artist", "B Album", "Pop").await?;

    // Beta highest; Alpha and Delta tie on count and are separated by recency
    // alone; Gamma left at play_count 0 (must be excluded). The tie is the part
    // worth having — `play_count DESC` on its own leaves it to the planner, and
    // this strip re-fetches on every `stats_changed` tick, so the cards could
    // reshuffle with nothing about the library having moved.
    //
    // Alpha is the recent one on purpose. Without the tiebreakers this query
    // walks the partial `idx_tracks_play_count` backwards, which hands back a
    // tied group newest-rowid-first — so Delta, inserted last, is what the
    // un-tiebroken order puts ahead, and only a fixture pointing the other way
    // can tell the two apart.
    execute(
        &db,
        "UPDATE tracks SET play_count = 3, last_played = '2026-06-01T00:00:00+00:00' \
         WHERE title = 'Alpha'; \
         UPDATE tracks SET play_count = 3, last_played = '2026-01-01T00:00:00+00:00' \
         WHERE title = 'Delta'; \
         UPDATE tracks SET play_count = 9 WHERE title = 'Beta'",
    )
    .await?;

    let ranked = queries::track::most_played_ids(&db, &Needle::default()).await?;

    let rows = queries::track::get_most_played_by_ids(&db, ranked).await?;
    let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Beta", "Alpha", "Delta"],
        "play_count DESC, then most-recently-played first; the play_count == 0 track is \
         excluded (no favorite filter)"
    );
    Ok(())
}

/// The tab this feeds is a paged grid, so it takes the whole set — the
/// `LIMIT 10` it once carried was sized for the ten-card carousel it replaced, and
/// re-adding one is a ceiling the user can scroll into with nothing saying why
/// the list stops. Seeded past that old cap so a reintroduced `LIMIT` fails here
/// rather than only on a library large enough to notice.
#[tokio::test]
async fn the_most_played_ranking_is_not_capped() -> Result<(), AppError> {
    const PLAYED: i64 = 12;

    let db = seed_db().await?;
    for n in 0..PLAYED {
        let path = format!("/music/played-{n}.mp3");
        insert_test_track(&db, &path, &format!("Played {n}"), "Zeta Artist", "B Album", "Pop")
            .await?;
        db.write(move |conn| {
            sql::execute(
                conn,
                "UPDATE tracks SET play_count = ? WHERE file_path = ?",
                (n + 1, path),
            )
        })
        .await?;
    }

    let ranked = queries::track::most_played_ids(&db, &Needle::default()).await?;

    assert_eq!(
        i64::try_from(ranked.len()).unwrap_or(-1),
        PLAYED,
        "every played track must come back — the seeded set is `play_count > 0` and the three \
         `seed_db` rows are left at zero"
    );
    Ok(())
}

/// The band states what its tab ranks, so an unplayed favourite counts toward neither total, and
/// a played track that is no favourite counts toward the library's alone.
#[tokio::test]
async fn each_most_played_total_adds_up_the_tracks_its_tab_ranks() -> Result<(), AppError> {
    let db = seed_db().await?;
    execute(
        &db,
        "UPDATE tracks SET play_count = 2 WHERE title = 'Alpha'; \
         UPDATE tracks SET play_count = 5, duration_ms = 60000 WHERE title = 'Beta'; \
         UPDATE tracks SET is_favorite = TRUE WHERE title IN ('Beta', 'Gamma')",
    )
    .await?;

    let totals = (
        queries::track::most_played_totals(&db).await?,
        queries::track::most_played_favorite_totals(&db).await?,
    );

    assert_eq!(
        totals,
        (
            MostPlayedTotals { tracks: 2, duration_ms: 240_000, plays: 7 },
            MostPlayedTotals { tracks: 1, duration_ms: 60_000, plays: 5 },
        )
    );
    Ok(())
}

/// Both rankings narrow on every field the Songs filter searches, not only the two a card draws:
/// on Recently Played the grid and the recency list sit under one search bar, so a narrower match
/// would let one query show a genre's tracks in the list and none of its cards.
#[tokio::test]
async fn both_most_played_rankings_filter_on_every_searched_field() -> Result<(), AppError> {
    let db = seed_db().await?;
    let alpha = id_of(&db, "Alpha").await?;
    queries::track::set_favorite(&db, &[alpha], true).await?;
    queries::track::add_play_counts(&db, &[(alpha, 5)], "2026-10-18T00:00:00Z").await?;
    let cases: [(&str, &[i64]); 4] =
        [("b album", &[alpha]), ("pop", &[alpha]), ("2024", &[alpha]), ("zzz", &[])];

    for (needle, expected) in cases {
        let folded = fold_needle(needle);
        let all = queries::track::most_played_ids(&db, &folded).await?;
        let favorites = queries::track::most_played_favorite_ids(&db, &folded).await?;

        assert_eq!(all, expected, "the whole-library ranking under {needle:?}");
        assert_eq!(favorites, expected, "the favorites ranking under {needle:?}");
    }
    Ok(())
}

/// Recently Played's ranking spans the whole library, so its cards' hearts are only right if each
/// row carries its own track's flag rather than the one the Favorites ranking is filtered on.
#[tokio::test]
async fn the_whole_library_ranking_reports_each_tracks_own_heart() -> Result<(), AppError> {
    let db = seed_db().await?;
    execute(
        &db,
        "UPDATE tracks SET play_count = 2, is_favorite = TRUE WHERE title = 'Alpha'; \
         UPDATE tracks SET play_count = 1 WHERE title = 'Beta'",
    )
    .await?;

    let ranked = queries::track::most_played_ids(&db, &Needle::default()).await?;

    let rows = queries::track::get_most_played_by_ids(&db, ranked).await?;
    let hearts: Vec<(&str, bool)> =
        rows.iter().map(|r| (r.title.as_str(), r.is_favorite)).collect();
    assert_eq!(hearts, [("Alpha", true), ("Beta", false)]);
    Ok(())
}

// --- Tag-edit query tests ---

#[tokio::test]
async fn get_tag_edit_rows_by_ids_projects_and_preserves_order() -> Result<(), AppError> {
    let db = seed_db().await?;
    // ids ascending == insert order: Alpha, Beta, Gamma.
    let ids = ids_in_insert_order(&db).await?;

    // Patch the fields `make_test_metadata` leaves empty so the projection is exercised.
    let first = ids[0];
    db.write(move |conn| {
        sql::execute(
            conn,
            "UPDATE tracks SET isrc = ?, comment = ?, bpm = ?, original_year = ? WHERE id = ?",
            ("GBAYE0601498", "A comment", 128.5_f64, 1999_i32, first),
        )
    })
    .await?;

    // Request reversed so a plain re-read couldn't accidentally pass.
    let rows = queries::track::get_tag_edit_rows_by_ids(&db, &[ids[1], ids[0]]).await?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, ids[1]);
    assert_eq!(rows[1].id, ids[0]);

    let alpha = &rows[1];
    assert_eq!(alpha.title, "Alpha");
    assert_eq!(alpha.isrc.as_deref(), Some("GBAYE0601498"));
    assert_eq!(alpha.comment.as_deref(), Some("A comment"));
    assert_eq!(alpha.original_year, Some(1999));
    assert!(matches!(alpha.bpm, Some(b) if (b - 128.5).abs() < 1e-9));
    // A technical column reads straight off `tracks`.
    assert_eq!(alpha.codec.as_deref(), Some("Mpeg"));
    assert_eq!(alpha.bitrate, Some(320));
    assert_eq!(alpha.duration_ms, 180_000);
    Ok(())
}

#[tokio::test]
async fn get_whole_file_paths_by_ids_returns_pairs_in_input_order() -> Result<(), AppError> {
    let db = seed_db().await?;
    let ids = ids_in_insert_order(&db).await?;

    let pairs = queries::track::get_whole_file_paths_by_ids(&db, &[ids[2], ids[0]]).await?;
    assert_eq!(pairs.len(), 2);
    assert_eq!(pairs[0], (ids[2], "/music/gamma.mp3".to_owned()));
    assert_eq!(pairs[1], (ids[0], "/music/alpha.mp3".to_owned()));

    let empty = queries::track::get_whole_file_paths_by_ids(&db, &[]).await?;
    assert_eq!(empty, [] as [(i64, String); 0]);
    Ok(())
}

#[tokio::test]
async fn set_track_artwork_overwrites_and_nulls() -> Result<(), AppError> {
    let db = seed_db().await?;
    let id = first_track_id(&db).await?;

    // Set an authoritative path within a transaction.
    db.transaction(move |tx| queries::track::set_track_artwork(tx, &[id], Some("/covers/new.jpg")))
        .await?;

    assert_eq!(artwork_of(&db, id).await?.as_deref(), Some("/covers/new.jpg"));

    // `None` genuinely nulls it — no COALESCE keeping the old value.
    db.transaction(move |tx| queries::track::set_track_artwork(tx, &[id], None)).await?;

    assert!(artwork_of(&db, id).await?.is_none());
    Ok(())
}

async fn artwork_of(db: &DbPool, id: i64) -> Result<Option<String>, AppError> {
    db.read(move |conn| sql::fetch_one(conn, "SELECT artwork_path FROM tracks WHERE id = ?", (id,)))
        .await
}

/// **The keyset page is strictly past `after_id`, and the strictness is the whole of it.** The
/// rating import writes ratings back between pages, so a row leaves `rating = 0` as it is
/// handled; an `id >= ?` would re-serve the last row of every page, and one that stayed unrated
/// (a file with no rating tag) would be handed back forever.
#[tokio::test]
async fn an_unrated_page_starts_past_the_id_it_was_given() -> Result<(), AppError> {
    let db = seed_db().await?;
    let ids: Vec<i64> =
        queries::track::get_all_tracks(&db).await?.into_iter().map(|t| t.id).collect();
    let mut ordered = ids.clone();
    ordered.sort_unstable();

    let whole = queries::track::get_unrated_track_paths_after(&db, 0, 10).await?;
    assert_eq!(whole.len(), 3, "every seeded row is unrated");

    let after_first = queries::track::get_unrated_track_paths_after(&db, ordered[0], 10).await?;

    assert_eq!(
        after_first.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [ordered[1], ordered[2]],
        "the row named must not come back in the page after it"
    );
    Ok(())
}

/// The other half of that work-list: a row that has been rated leaves it. `rating = 0` is the
/// only marker there is, so a filter reading anything else hands the import the whole library on
/// every page.
#[tokio::test]
async fn a_rated_track_is_off_the_import_work_list() -> Result<(), AppError> {
    let db = seed_db().await?;
    let ids: Vec<i64> =
        queries::track::get_all_tracks(&db).await?.into_iter().map(|t| t.id).collect();
    queries::track::set_rating(&db, &ids[..1], 4).await?;

    let unrated = queries::track::get_unrated_track_paths_after(&db, 0, 10).await?;

    assert_eq!(unrated.len(), 2);
    assert!(!unrated.iter().any(|(id, _)| *id == ids[0]), "the rated row is not work");
    Ok(())
}

/// A folder is named by the user and `_` is a pattern's single-character wildcard, so matching by
/// pattern reaches into the siblings either side of it. Built from [`MAIN_SEPARATOR_STR`] rather
/// than a spelled `/`, since this query's bounds end in the native separator and a hand-written one
/// only ever fails on the platform nobody ran it on.
#[tokio::test]
async fn a_folder_named_with_an_underscore_does_not_reach_its_siblings() -> Result<(), AppError> {
    use std::path::MAIN_SEPARATOR_STR as SEP;

    let db = DbPool::test_pool().await?;
    let root = format!("{SEP}music");
    queries::folder::insert_folder(&db, &root, true).await?;
    let asked = format!("{root}{SEP}my_music");
    let sibling = format!("{root}{SEP}myXmusic");
    insert_test_track(&db, &format!("{asked}{SEP}a.mp3"), "A", "Artist", "Album", "Rock").await?;
    insert_test_track(&db, &format!("{sibling}{SEP}b.mp3"), "B", "Artist", "Album", "Rock").await?;

    let rows = queries::track::get_tracks_in_directory(&db, &asked).await?;

    assert_eq!(rows.iter().map(|r| r.row.title.as_str()).collect::<Vec<_>>(), ["A"]);
    Ok(())
}

/// The same for `%`, which matches any run at all — a folder carrying one would answer with most
/// of the library.
#[tokio::test]
async fn a_folder_named_with_a_percent_does_not_reach_its_siblings() -> Result<(), AppError> {
    use std::path::MAIN_SEPARATOR_STR as SEP;

    let db = DbPool::test_pool().await?;
    let root = format!("{SEP}music");
    queries::folder::insert_folder(&db, &root, true).await?;
    let asked = format!("{root}{SEP}100% Live");
    let sibling = format!("{root}{SEP}100 Proof Live");
    insert_test_track(&db, &format!("{asked}{SEP}a.mp3"), "A", "Artist", "Album", "Rock").await?;
    insert_test_track(&db, &format!("{sibling}{SEP}b.mp3"), "B", "Artist", "Album", "Rock").await?;

    let rows = queries::track::get_tracks_in_directory(&db, &asked).await?;

    assert_eq!(rows.iter().map(|r| r.row.title.as_str()).collect::<Vec<_>>(), ["A"]);
    Ok(())
}

/// A library folder can be a drive root, whose path already ends in the separator. Doubled, it
/// matched no row, and Browse drew every file there as outside the library.
#[tokio::test]
async fn a_directory_at_a_root_lists_its_own_files() -> Result<(), AppError> {
    use std::path::MAIN_SEPARATOR_STR as SEP;

    for root in [format!("E:{SEP}"), SEP.to_owned()] {
        let db = DbPool::test_pool().await?;
        queries::folder::insert_folder(&db, &root, true).await?;
        insert_test_track(&db, &format!("{root}a.mp3"), "A", "Artist", "Album", "Rock").await?;
        let nested = format!("{root}sub{SEP}b.mp3");
        insert_test_track(&db, &nested, "B", "Artist", "Album", "Rock").await?;

        let rows = queries::track::get_tracks_in_directory(&db, &root).await?;

        let titles: Vec<&str> = rows.iter().map(|r| r.row.title.as_str()).collect();
        assert_eq!(titles, ["A"], "root {root:?}");
    }
    Ok(())
}

/// One row either side of each end of the range. `.` and a space sort below the separator, so a
/// sibling sharing the folder's name starts under it, and the end is exclusive.
#[tokio::test]
async fn a_directory_lists_nothing_past_either_end_of_its_range() -> Result<(), AppError> {
    use std::path::MAIN_SEPARATOR_STR as SEP;

    let db = DbPool::test_pool().await?;
    let root = format!("{SEP}music");
    queries::folder::insert_folder(&db, &root, true).await?;
    let asked = format!("{root}{SEP}Abba");
    let rows_around_the_range = [
        (format!("{asked}.mp3"), "Below"),
        (format!("{asked} Live{SEP}x.mp3"), "Spaced"),
        (format!("{asked}{SEP}in.mp3"), "Inside"),
        (format!("{asked}{AFTER_SEPARATOR}"), "On the end"),
        (format!("{asked}{AFTER_SEPARATOR}{SEP}y.mp3"), "Past"),
    ];
    for (path, title) in &rows_around_the_range {
        insert_test_track(&db, path, title, "Artist", "Album", "Rock").await?;
    }

    let rows = queries::track::get_tracks_in_directory(&db, &asked).await?;

    assert_eq!(rows.iter().map(|r| r.row.title.as_str()).collect::<Vec<_>>(), ["Inside"]);
    Ok(())
}

/// `length` and `substr` count characters. A name wider in bytes is where counting anything else
/// cuts the remainder past its separator and reads a subfolder's file as this folder's own.
#[tokio::test]
async fn a_directory_with_a_non_ascii_name_lists_only_its_own_level() -> Result<(), AppError> {
    use std::path::MAIN_SEPARATOR_STR as SEP;

    let db = DbPool::test_pool().await?;
    let root = format!("{SEP}music");
    queries::folder::insert_folder(&db, &root, true).await?;
    let asked = format!("{root}{SEP}موسيقى");
    insert_test_track(&db, &format!("{asked}{SEP}a.mp3"), "A", "Artist", "Album", "Rock").await?;
    let nested = format!("{asked}{SEP}sub{SEP}b.mp3");
    insert_test_track(&db, &nested, "B", "Artist", "Album", "Rock").await?;

    let rows = queries::track::get_tracks_in_directory(&db, &asked).await?;

    assert_eq!(rows.iter().map(|r| r.row.title.as_str()).collect::<Vec<_>>(), ["A"]);
    Ok(())
}

/// **The backfill correlates each row to its own id, and one row cannot show that.** The single
/// UPDATE joins a `VALUES` list back onto `tracks` through two subqueries, so a mis-correlated
/// one — reading the first row of the list for every track — writes one file's hash onto all of
/// them. What that costs is the moved-file path: `file_hash` is what a cross-device move is
/// matched on, and matching the wrong row re-imports the file and drops its rating and play
/// count. Both columns, because the two subqueries can be crossed as easily as flattened.
#[tokio::test]
async fn a_hash_backfill_gives_each_row_its_own_values() -> Result<(), AppError> {
    let db = seed_db().await?;
    let mut ids: Vec<i64> =
        queries::track::get_all_tracks(&db).await?.into_iter().map(|t| t.id).collect();
    ids.sort_unstable();

    let updates = vec![
        (ids[0], "hash-first".to_owned(), Some("2021-01-01T00:00:00+00:00".to_owned())),
        (ids[1], "hash-second".to_owned(), Some("2022-02-02T00:00:00+00:00".to_owned())),
    ];
    queries::track::batch_update_hashes(&db, updates).await?;

    let rows: Vec<(i64, Option<String>, Option<String>)> = db
        .read(|conn| {
            sql::fetch_all(conn, "SELECT id, file_hash, date_modified FROM tracks ORDER BY id", ())
        })
        .await?;

    assert_eq!(rows[0].1.as_deref(), Some("hash-first"));
    assert_eq!(rows[0].2.as_deref(), Some("2021-01-01T00:00:00+00:00"));
    assert_eq!(rows[1].1.as_deref(), Some("hash-second"));
    assert_eq!(rows[1].2.as_deref(), Some("2022-02-02T00:00:00+00:00"));
    Ok(())
}

/// A row the batch did not name keeps what it had. The `WHERE id IN (SELECT id FROM v)` is what
/// holds that: without it the correlated subqueries answer `NULL` for every other track and the
/// UPDATE erases the hashes it was not asked about — which reads, later, as a library that needs
/// rehashing rather than as a bug here.
#[tokio::test]
async fn a_hash_backfill_leaves_the_rows_it_did_not_name_alone() -> Result<(), AppError> {
    let db = seed_db().await?;
    let mut ids: Vec<i64> =
        queries::track::get_all_tracks(&db).await?.into_iter().map(|t| t.id).collect();
    ids.sort_unstable();
    let untouched = hash_of(&db, ids[2]).await?;

    queries::track::batch_update_hashes(&db, vec![(ids[0], "hash-first".to_owned(), None)]).await?;

    let after = hash_of(&db, ids[2]).await?;
    assert_eq!(after, untouched, "a row outside the batch keeps the hash it had");
    Ok(())
}

// --- add_play_counts / add_skip_counts ---

const FLUSHED_AT: &str = "2026-09-14T12:00:00+00:00";

async fn seeded_ids(db: &DbPool) -> Result<Vec<i64>, AppError> {
    Ok(queries::track::get_all_tracks(db).await?.into_iter().map(|t| t.id).collect())
}

/// How many rows hold exactly `count` in the counter `column`.
async fn rows_counted(db: &DbPool, column: &str, count: i64) -> Result<i64, AppError> {
    let mut sql = Sql::vouched(format!("SELECT COUNT(*) FROM tracks WHERE {column} = ?"));
    sql.bind(count);
    db.read(move |conn| sql.fetch_one(conn)).await
}

/// Every track's play count and `last_played`, in insert order, which [`seed_db`] makes its sort
/// order too.
async fn play_stats(db: &DbPool) -> Result<Vec<(i32, Option<String>)>, AppError> {
    db.read(|conn| {
        sql::fetch_all(conn, "SELECT play_count, last_played FROM tracks ORDER BY id", ())
    })
    .await
}

/// One statement carries every row's own increment, so a bind landing on the wrong row hands one
/// track another's plays.
#[tokio::test]
async fn each_track_in_a_play_batch_gets_its_own_increment() -> Result<(), AppError> {
    let db = seed_db().await?;
    let ids = seeded_ids(&db).await?;

    queries::track::add_play_counts(&db, &[(ids[0], 1), (ids[1], 4), (ids[2], 2)], FLUSHED_AT)
        .await?;

    let counts: Vec<i32> = play_stats(&db).await?.into_iter().map(|(plays, _)| plays).collect();
    assert_eq!(counts, [1, 4, 2]);
    Ok(())
}

#[tokio::test]
async fn a_play_batch_stamps_last_played_on_the_tracks_it_names_and_no_other()
-> Result<(), AppError> {
    let db = seed_db().await?;
    let ids = seeded_ids(&db).await?;

    queries::track::add_play_counts(&db, &[(ids[0], 1), (ids[2], 1)], FLUSHED_AT).await?;

    let stamps: Vec<Option<String>> =
        play_stats(&db).await?.into_iter().map(|(_, stamp)| stamp).collect();
    assert_eq!(stamps, [Some(FLUSHED_AT.to_owned()), None, Some(FLUSHED_AT.to_owned())]);
    Ok(())
}

/// A track deleted between a play and the flush is still in the batch.
#[tokio::test]
async fn a_batch_naming_a_track_the_library_lacks_still_counts_the_rest() -> Result<(), AppError> {
    let db = seed_db().await?;
    let ids = seeded_ids(&db).await?;

    queries::track::add_skip_counts(&db, &[(9_999, 1), (ids[0], 2)]).await?;

    assert_eq!(queries::track::get_track_by_id(&db, ids[0]).await?.skip_count, 2);
    Ok(())
}

/// A play batch holds one row fewer per statement than a skip batch, its `last_played` stamp
/// taking a bind of its own, so the two split at different sizes.
#[tokio::test]
async fn a_play_batch_one_row_past_a_statement_counts_every_track() -> Result<(), AppError> {
    let (db, ids) = numbered_library(333).await?;
    let increments: Vec<(i64, u32)> = ids.iter().map(|&id| (id, 1)).collect();

    queries::track::add_play_counts(&db, &increments, FLUSHED_AT).await?;

    assert_eq!(rows_counted(&db, "play_count", 1).await?, 333);
    Ok(())
}

#[tokio::test]
async fn a_skip_batch_one_row_past_a_statement_counts_every_track() -> Result<(), AppError> {
    let (db, ids) = numbered_library(334).await?;
    let increments: Vec<(i64, u32)> = ids.iter().map(|&id| (id, 1)).collect();

    queries::track::add_skip_counts(&db, &increments).await?;

    assert_eq!(rows_counted(&db, "skip_count", 1).await?, 334);
    Ok(())
}

async fn still_dated(db: &DbPool) -> Result<i64, AppError> {
    db.read(|conn| {
        sql::fetch_one(conn, "SELECT COUNT(*) FROM tracks WHERE date_modified IS NOT NULL", ())
    })
    .await
}

/// The column means "the mtime the stored row was parsed from", so NULL is honestly unknown —
/// `file_is_current` compares it to the file's own and a missing value cannot match one.
#[tokio::test]
async fn the_stale_pass_blanks_every_mtime_and_answers_with_what_it_moved() -> Result<(), AppError>
{
    let db = seed_db().await?;
    assert_eq!(still_dated(&db).await?, 3);

    assert_eq!(queries::track::mark_every_track_stale(&db).await?, 3);

    assert_eq!(still_dated(&db).await?, 0);
    Ok(())
}

/// **The tag backfill's retry costs one more UPDATE and nothing else.** A second pass finds
/// nothing to blank, so the sweep's `OnFailure::Retry` cannot put the library back in the queue on
/// every launch — and `backfill`'s own early return is what reads this zero.
#[tokio::test]
async fn a_second_stale_pass_finds_nothing_left_to_mark() -> Result<(), AppError> {
    let db = seed_db().await?;

    queries::track::mark_every_track_stale(&db).await?;

    assert_eq!(queries::track::mark_every_track_stale(&db).await?, 0);
    Ok(())
}

#[tokio::test]
async fn an_empty_library_marks_nothing_stale() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;

    assert_eq!(queries::track::mark_every_track_stale(&db).await?, 0);
    Ok(())
}

// === The search column, keysets and rows by id ===

async fn id_of(db: &DbPool, title: &str) -> Result<i64, AppError> {
    let title = title.to_owned();
    db.read(move |conn| sql::fetch_one(conn, "SELECT id FROM tracks WHERE title = ?", (title,)))
        .await
}

async fn search_texts(db: &DbPool) -> Result<Vec<String>, AppError> {
    db.read(|conn| sql::fetch_all(conn, "SELECT search_text FROM tracks ORDER BY id", ())).await
}

/// **The backfill owes exactly the rows a migration left empty.** Every write path fills the
/// column, so `''` is what a row from before it looks like, and one holding anything else is a row
/// a scan has written since: overwriting it would put back fields the scan replaced.
#[tokio::test]
async fn the_backfill_fills_the_empty_rows_and_only_those() -> Result<(), AppError> {
    let db = seed_db().await?;
    execute(
        &db,
        "UPDATE tracks SET search_text = '' WHERE title IN ('Alpha', 'Gamma'); \
         UPDATE tracks SET search_text = 'kept' WHERE title = 'Beta'",
    )
    .await?;

    let filled = queries::track::backfill_search_text(&db).await?;

    assert_eq!(filled, 2);
    assert_eq!(
        search_texts(&db).await?,
        ["alpha\nzeta artist\n\nb album\npop", "kept", "gamma\nalpha artist\n\na album\nrock"]
    );
    Ok(())
}

/// What makes the pass cheap enough to run on every launch.
#[tokio::test]
async fn a_filled_library_gives_the_backfill_nothing_to_do() -> Result<(), AppError> {
    let db = seed_db().await?;

    assert_eq!(queries::track::backfill_search_text(&db).await?, 0);
    Ok(())
}

/// **A row the backfill hasn't reached matches every needle**, so the window after an upgrade
/// widens a filtered list rather than hiding rows from it.
#[tokio::test]
async fn a_row_without_search_text_matches_every_needle() -> Result<(), AppError> {
    let db = seed_db().await?;
    execute(&db, "UPDATE tracks SET search_text = '' WHERE title = 'Gamma'").await?;
    let natural = TrackOrder { field: TrackSortField::Title, dir: SortDir::Asc };

    let ids =
        queries::track::track_ids(&db, TrackListScope::Library, natural, &fold_needle("zeta"))
            .await?;

    assert_eq!(ids, [id_of(&db, "Alpha").await?, id_of(&db, "Gamma").await?]);
    Ok(())
}

#[tokio::test]
async fn a_keyset_with_no_track_in_it_is_empty() -> Result<(), AppError> {
    let db = seed_db().await?;
    let natural = TrackOrder { field: TrackSortField::Title, dir: SortDir::Asc };

    let ids =
        queries::track::track_ids(&db, TrackListScope::Favorites, natural, &Needle::default())
            .await?;

    assert_eq!(ids, Vec::<i64>::new());
    Ok(())
}

/// One id packs with no separator to split on.
#[tokio::test]
async fn a_keyset_of_one_track_is_that_track() -> Result<(), AppError> {
    let db = seed_db().await?;
    let beta = id_of(&db, "Beta").await?;
    queries::track::set_favorite(&db, &[beta], true).await?;
    let natural = TrackOrder { field: TrackSortField::Title, dir: SortDir::Asc };

    let ids =
        queries::track::track_ids(&db, TrackListScope::Favorites, natural, &Needle::default())
            .await?;

    assert_eq!(ids, [beta]);
    Ok(())
}

/// The page a list draws comes back in the order the keyset holds it, a row deleted since the
/// keyset was read leaves a gap rather than an error, and an id asked twice comes back once, as
/// `get_track_summaries_by_ids` has always answered.
#[tokio::test]
async fn rows_by_id_come_back_in_the_order_asked_and_once_each() -> Result<(), AppError> {
    let db = seed_db().await?;
    let (alpha, beta, gamma) =
        (id_of(&db, "Alpha").await?, id_of(&db, "Beta").await?, id_of(&db, "Gamma").await?);

    let rows =
        queries::track::get_track_list_rows_by_ids(&db, vec![gamma, alpha, 999_999, gamma, beta])
            .await?;

    let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, ["Gamma", "Alpha", "Beta"]);
    Ok(())
}

#[tokio::test]
async fn the_favorite_ranking_holds_only_played_favorites_the_needle_matches()
-> Result<(), AppError> {
    let db = seed_db().await?;
    let (alpha, beta, gamma) =
        (id_of(&db, "Alpha").await?, id_of(&db, "Beta").await?, id_of(&db, "Gamma").await?);
    queries::track::set_favorite(&db, &[alpha, beta], true).await?;
    queries::track::add_play_counts(
        &db,
        &[(alpha, 2), (beta, 5), (gamma, 7)],
        "2026-10-18T00:00:00Z",
    )
    .await?;

    let ranked = queries::track::most_played_favorite_ids(&db, &fold_needle("zeta")).await?;

    assert_eq!(ranked, [alpha]);
    Ok(())
}

/// **A playlist's own order is its positions**, and descending is their exact reverse.
#[tokio::test]
async fn a_playlist_keyset_follows_its_positions() -> Result<(), AppError> {
    let db = seed_db().await?;
    let (alpha, beta, gamma) =
        (id_of(&db, "Alpha").await?, id_of(&db, "Beta").await?, id_of(&db, "Gamma").await?);
    let playlist = queries::playlist::create_playlist_with_tracks(
        &db,
        "Mix".to_owned(),
        None,
        vec![gamma, alpha, beta],
    )
    .await?;
    let scope = TrackListScope::Playlist(playlist, Draw::default());
    let by_position = |dir| TrackOrder { field: TrackSortField::Position, dir };
    let empty = Needle::default();

    let ascending =
        queries::track::track_ids(&db, scope, by_position(SortDir::Asc), &empty).await?;
    let descending =
        queries::track::track_ids(&db, scope, by_position(SortDir::Desc), &empty).await?;

    assert_eq!(ascending, [gamma, alpha, beta]);
    assert_eq!(descending, [beta, alpha, gamma]);
    Ok(())
}

/// **A smart playlist's own order is its criteria's, and the cap applies before any other sort.**
/// Sorting the top two by title has to sort those two, not take two off the whole library sorted
/// by title.
#[tokio::test]
async fn a_smart_playlist_keyset_sorts_its_capped_membership() -> Result<(), AppError> {
    let db = seed_db().await?;
    let (alpha, beta, gamma) =
        (id_of(&db, "Alpha").await?, id_of(&db, "Beta").await?, id_of(&db, "Gamma").await?);
    queries::track::add_play_counts(
        &db,
        &[(alpha, 4), (beta, 1), (gamma, 9)],
        "2026-10-18T00:00:00Z",
    )
    .await?;
    let smart = queries::playlist::create_smart_playlist(
        &db,
        "Top two".to_owned(),
        None,
        r#"{"limit":{"count":2,"order":"play_count_desc"}}"#.to_owned(),
    )
    .await?;
    let scope = TrackListScope::Playlist(smart.id, Draw::default());
    let empty = Needle::default();

    let by_position = TrackOrder { field: TrackSortField::Position, dir: SortDir::Asc };
    let by_title = TrackOrder { field: TrackSortField::Title, dir: SortDir::Asc };
    let ranked = queries::track::track_ids(&db, scope, by_position, &empty).await?;
    let titled = queries::track::track_ids(&db, scope, by_title, &empty).await?;

    assert_eq!(ranked, [gamma, alpha]);
    assert_eq!(titled, [alpha, gamma]);
    Ok(())
}

/// A filtered list drops a hidden pick only once its scope stops holding the track: one a filter
/// merely hides stays picked. Each row asks a track the scope holds, one the library holds outside
/// it, and one the library lost.
#[tokio::test]
async fn a_scope_misses_exactly_the_picks_its_list_no_longer_holds() -> Result<(), AppError> {
    let db = seed_db().await?;
    let (alpha, beta, gamma) =
        (id_of(&db, "Alpha").await?, id_of(&db, "Beta").await?, id_of(&db, "Gamma").await?);
    let lost = 999_999;
    queries::track::set_favorite(&db, &[beta], true).await?;
    queries::track::add_play_counts(
        &db,
        &[(alpha, 4), (beta, 1), (gamma, 9)],
        "2026-10-18T00:00:00Z",
    )
    .await?;
    let mix =
        queries::playlist::create_playlist_with_tracks(&db, "Mix".to_owned(), None, vec![gamma])
            .await?;
    let rock = queries::playlist::create_smart_playlist(
        &db,
        "Rock".to_owned(),
        None,
        r#"{"rules":[{"field":"genre","op":"contains","value":{"kind":"text","value":"Rock"}}]}"#
            .to_owned(),
    )
    .await?;
    let top = queries::playlist::create_smart_playlist(
        &db,
        "Top one".to_owned(),
        None,
        r#"{"limit":{"count":1,"order":"play_count_desc"}}"#.to_owned(),
    )
    .await?;
    let playlist = |id| TrackListScope::Playlist(id, Draw::default());
    let rows = [
        ("the library", TrackListScope::Library, vec![alpha, lost], HashSet::from([lost])),
        (
            "favorites",
            TrackListScope::Favorites,
            vec![beta, alpha, lost],
            HashSet::from([alpha, lost]),
        ),
        ("a playlist", playlist(mix), vec![gamma, alpha, lost], HashSet::from([alpha, lost])),
        (
            "a smart playlist's rules",
            playlist(rock.id),
            vec![beta, alpha, lost],
            HashSet::from([alpha, lost]),
        ),
        (
            "a smart playlist's cap",
            playlist(top.id),
            vec![gamma, alpha, lost],
            HashSet::from([alpha, lost]),
        ),
    ];

    for (what, scope, asked, expected) in rows {
        let missing = queries::track::missing_from_scope(&db, scope, &asked).await?;

        assert_eq!(missing, expected, "{what}");
    }
    Ok(())
}

// --- the codec pages a one-shot sweep walks ---

/// A library at `/music`, folder 1, and a folder outside it at `/downloads`, folder 2.
async fn music_and_downloads() -> Result<DbPool, AppError> {
    let db = DbPool::test_pool().await?;
    queries::folder::insert_folder(&db, "/music", true).await?;
    queries::folder::insert_folder(&db, "/downloads", false).await?;
    Ok(db)
}

/// A row at `/music/<file_name>` read off fixture `fixture`, so it holds the codec the ingest
/// writes and a page is held to that rather than to a spelling of its own.
async fn filed(db: &DbPool, fixture: &str, file_name: &str) -> Result<i64, AppError> {
    let artwork = tempfile::tempdir()?;
    let fixture = std::path::Path::new(tunebirch_testkit::ASSETS_DIR).join(fixture);
    let cover_cache = tunebirch_artwork::media::image::artwork::new_cover_cache();
    let meta = crate::media::ingest::metadata::extract_metadata(
        &fixture,
        artwork.path(),
        &cover_cache,
        true,
    )?;
    insert_tagged_track(db, &format!("/music/{file_name}"), &meta).await
}

fn ids(page: &[(i64, String)]) -> Vec<i64> {
    page.iter().map(|(id, _)| *id).collect()
}

#[tokio::test]
async fn a_codec_page_finds_the_files_the_ingest_read_as_those_codecs() -> Result<(), AppError> {
    let db = music_and_downloads().await?;
    let wav = filed(&db, "silence.wav", "a.wav").await?;
    filed(&db, "silence.flac", "b.flac").await?;
    let aiff = filed(&db, "silence.aiff", "c.aiff").await?;
    filed(&db, "silence.m4a", "d.m4a").await?;

    let page =
        queries::track::get_whole_file_paths_after(&db, &[FileType::Wav, FileType::Aiff], 0, 100)
            .await?;

    assert_eq!(ids(&page), [wav, aiff]);
    Ok(())
}

/// The cue sheet probe reads the library's files alone.
#[tokio::test]
async fn the_library_page_leaves_out_a_file_opened_from_outside_it() -> Result<(), AppError> {
    let db = music_and_downloads().await?;
    let kept = filed(&db, "silence.wav", "a.wav").await?;
    let outside = filed(&db, "silence.wav", "b.wav").await?;
    execute(&db, &format!("UPDATE tracks SET folder_id = 2 WHERE id = {outside}")).await?;

    let page = queries::track::get_library_file_paths_after(&db, &[FileType::Wav], 0, 100).await?;

    assert_eq!(ids(&page), [kept]);
    Ok(())
}

#[tokio::test]
async fn the_whole_file_page_keeps_a_file_from_outside_the_library() -> Result<(), AppError> {
    let db = music_and_downloads().await?;
    let kept = filed(&db, "silence.wav", "a.wav").await?;
    let outside = filed(&db, "silence.wav", "b.wav").await?;
    execute(&db, &format!("UPDATE tracks SET folder_id = 2 WHERE id = {outside}")).await?;

    let page = queries::track::get_whole_file_paths_after(&db, &[FileType::Wav], 0, 100).await?;

    assert_eq!(ids(&page), [kept, outside]);
    Ok(())
}

/// A sheet's track owns no file, its image's tags stating the whole disc.
#[tokio::test]
async fn a_codec_page_leaves_out_the_tracks_a_cue_sheet_carves() -> Result<(), AppError> {
    let db = music_and_downloads().await?;
    let whole = filed(&db, "silence.wav", "a.wav").await?;
    let carved = filed(&db, "silence.wav", "b.wav").await?;
    execute(&db, &format!("UPDATE tracks SET cue_track = 1, cue_start = 0 WHERE id = {carved}"))
        .await?;

    let page = queries::track::get_whole_file_paths_after(&db, &[FileType::Wav], 0, 100).await?;

    assert_eq!(ids(&page), [whole]);
    Ok(())
}

#[tokio::test]
async fn a_codec_page_starts_past_the_id_it_is_given_and_holds_at_most_its_limit()
-> Result<(), AppError> {
    let db = music_and_downloads().await?;
    let first = filed(&db, "silence.wav", "a.wav").await?;
    let second = filed(&db, "silence.wav", "b.wav").await?;
    filed(&db, "silence.wav", "c.wav").await?;

    let page = queries::track::get_whole_file_paths_after(&db, &[FileType::Wav], first, 1).await?;

    assert_eq!(ids(&page), [second]);
    Ok(())
}

#[tokio::test]
async fn the_rated_mp4_page_holds_every_rated_whole_mp4() -> Result<(), AppError> {
    let db = music_and_downloads().await?;
    let rated = filed(&db, "silence.m4a", "a.m4a").await?;
    let rated_outside = filed(&db, "silence.m4a", "b.m4a").await?;
    let unrated = filed(&db, "silence.m4a", "c.m4a").await?;
    let rated_flac = filed(&db, "silence.flac", "d.flac").await?;
    queries::track::set_rating(&db, &[rated, rated_outside, rated_flac], 4).await?;
    execute(&db, &format!("UPDATE tracks SET folder_id = 2 WHERE id = {rated_outside}")).await?;

    let page = queries::track::get_rated_mp4_paths_after(&db, 0, 100).await?;

    assert_eq!(ids(&page), [rated, rated_outside], "never {unrated} or {rated_flac}");
    Ok(())
}
