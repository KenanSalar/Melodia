//! Orchestrator tests — target the testable `write_tag_edit` core (no
//! `AppState`, no player) against a `test_pool` and real fixtures copied out of
//! `test-assets/` into a `TempDir`. Never write to the checked-in asset.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tempfile::TempDir;

use super::{reloads_playing_lyrics, write_tag_edit};
use crate::library::import::import_files;
use tunebirch_artwork::media::image::artwork;
use tunebirch_core::entities::artist::ArtistCredit;
use tunebirch_core::entities::genre::GenreList;
use tunebirch_core::entities::scan::FileStamp;
use tunebirch_core::entities::tags::{ArtworkEdit, FieldEdit, TagEdit};
use tunebirch_core::error::AppError;
use tunebirch_core::utils::self_writes::SelfWrites;
use tunebirch_store::database::DbPool;
use tunebirch_store::database::queries;
use tunebirch_store::database::queries::fixtures::{
    execute, fetch_one, insert_test_track, set_test_artwork,
};
use tunebirch_store::media::ingest::metadata::{compute_file_hash, date_modified_from_metadata};
use tunebirch_store::media::ingest::scanner::file_is_current;
use tunebirch_testkit::ASSETS_DIR;

fn assets_dir() -> PathBuf {
    PathBuf::from(ASSETS_DIR)
}

/// Copy a checked-in fixture into `tmp` and hand back the working copy.
fn stage(tmp: &TempDir, name: &str) -> Result<PathBuf, AppError> {
    let src = assets_dir().join(name);
    let dst = tmp.path().join(name);
    std::fs::copy(&src, &dst)?;
    Ok(dst)
}

async fn seed_track(db: &DbPool, path: &str) -> Result<i64, AppError> {
    insert_test_track(db, path, "Old Title", "Old Artist", "Old Album", "Rock").await
}

#[tokio::test]
async fn single_track_edit_updates_row_and_preserves_stats() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    let folder = tmp.path().to_string_lossy().into_owned();
    queries::folder::insert_folder(&db, &folder, true).await?;

    let path = stage(&tmp, "silence.mp3")?;
    let path_str = path.to_string_lossy().into_owned();
    let id = seed_track(&db, &path_str).await?;

    // Playback state that a metadata refresh must preserve.
    execute(
        &db,
        &format!("UPDATE tracks SET play_count = 5, rating = 4, is_favorite = 1 WHERE id = {id}"),
    )
    .await?;
    let old_hash: String =
        fetch_one(&db, &format!("SELECT file_hash FROM tracks WHERE id = {id}")).await?;

    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let cover_cache = artwork::new_cover_cache();
    let self_writes = Arc::new(SelfWrites::default());

    let edit =
        TagEdit { album: FieldEdit::Set("Brand New Album".to_owned()), ..TagEdit::default() };
    let (report, updated) =
        write_tag_edit(&db, &artwork_dir, &cover_cache, &self_writes, &[id], &edit, None).await?;

    assert_eq!(report.updated, 1);
    assert_eq!(updated, vec![id]);
    assert_eq!(report.failures, [] as [(String, String); 0]);

    let (album, play_count, rating, is_favorite, new_hash): (String, i64, i64, i64, String) =
        fetch_one(
            &db,
            &format!(
                "SELECT album, play_count, rating, is_favorite, file_hash \
                 FROM tracks WHERE id = {id}"
            ),
        )
        .await?;

    assert_eq!(album, "Brand New Album");
    assert_eq!(play_count, 5, "play_count must survive the metadata refresh");
    assert_eq!(rating, 4, "rating must survive the metadata refresh");
    assert_eq!(is_favorite, 1, "is_favorite must survive the metadata refresh");
    assert_ne!(new_hash, old_hash, "a tag write rewrites the file, so file_hash changes");
    Ok(())
}

#[tokio::test]
async fn batch_edit_reports_failure_and_commits_the_rest() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    let folder = tmp.path().to_string_lossy().into_owned();
    queries::folder::insert_folder(&db, &folder, true).await?;

    let good = stage(&tmp, "silence.mp3")?;
    let good_str = good.to_string_lossy().into_owned();
    let good_id = seed_track(&db, &good_str).await?;

    // A DB row whose file does not exist on disk — the write fails at read.
    let ghost_str = tmp.path().join("ghost.mp3").to_string_lossy().into_owned();
    let ghost_id = seed_track(&db, &ghost_str).await?;

    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let cover_cache = artwork::new_cover_cache();
    let self_writes = Arc::new(SelfWrites::default());

    let edit = TagEdit { title: FieldEdit::Set("Renamed".to_owned()), ..TagEdit::default() };
    let (report, updated) = write_tag_edit(
        &db,
        &artwork_dir,
        &cover_cache,
        &self_writes,
        &[good_id, ghost_id],
        &edit,
        None,
    )
    .await?;

    assert_eq!(report.updated, 1);
    assert_eq!(updated, vec![good_id]);
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].0, ghost_str);

    let title: String =
        fetch_one(&db, &format!("SELECT title FROM tracks WHERE id = {good_id}")).await?;
    assert_eq!(title, "Renamed", "the good row still committed its refresh");
    Ok(())
}

#[tokio::test]
async fn album_rename_moves_track_to_new_album_id() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    let folder = tmp.path().to_string_lossy().into_owned();
    queries::folder::insert_folder(&db, &folder, true).await?;

    let path = stage(&tmp, "silence.flac")?;
    let path_str = path.to_string_lossy().into_owned();
    let id = seed_track(&db, &path_str).await?;

    let old_album_id: i64 =
        fetch_one(&db, &format!("SELECT album_id FROM tracks WHERE id = {id}")).await?;

    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let cover_cache = artwork::new_cover_cache();
    let self_writes = Arc::new(SelfWrites::default());

    let edit = TagEdit {
        album: FieldEdit::Set("A Totally Different Album".to_owned()),
        ..TagEdit::default()
    };
    write_tag_edit(&db, &artwork_dir, &cover_cache, &self_writes, &[id], &edit, None).await?;

    let new_album_id: i64 =
        fetch_one(&db, &format!("SELECT album_id FROM tracks WHERE id = {id}")).await?;
    assert_ne!(new_album_id, old_album_id, "the album rename must repoint album_id");

    let name: String =
        fetch_one(&db, &format!("SELECT name FROM albums WHERE id = {new_album_id}")).await?;
    assert_eq!(name, "A Totally Different Album");
    Ok(())
}

/// Seed the file's own genre so a later re-extract has nothing to disagree with. Without it the
/// fixture's tags decide where the track lands and "the parent did not move" proves nothing.
async fn set_genre(
    db: &DbPool,
    artwork_dir: &Path,
    cover_cache: &artwork::CoverCache,
    self_writes: &Arc<SelfWrites>,
    id: i64,
    genre: &str,
) -> Result<(String, i64), AppError> {
    let edit =
        TagEdit { genres: FieldEdit::Set(GenreList::from_name(genre)), ..TagEdit::default() };
    write_tag_edit(db, artwork_dir, cover_cache, self_writes, &[id], &edit, None).await?;

    let row: (String, i64) =
        fetch_one(db, &format!("SELECT genre, genre_id FROM tracks WHERE id = {id}")).await?;
    assert_eq!(row.0, genre, "the genre write has to land, or the caller is testing nothing");
    Ok(row)
}

/// A rating write reaches `commit_retag` on a single click, so both whole-table passes are gated
/// off it. What that gate has to be worth: an orphan left by something else survives, and the
/// re-extract it also skips does not take the cover with it.
#[tokio::test]
async fn a_rating_only_edit_sweeps_nothing_and_keeps_its_cover() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    let folder = tmp.path().to_string_lossy().into_owned();
    queries::folder::insert_folder(&db, &folder, true).await?;

    let path = stage(&tmp, "silence.flac")?;
    let id = seed_track(&db, &path.to_string_lossy()).await?;

    // An external cover the re-extract *would* find, so the artwork assertion below fails when
    // the skip stops happening rather than passing because there was no art to find either way.
    // Ahead of every write: `find_external_cover` memoizes per directory on the first pass, so a
    // cover dropped in later is one the cache has already answered `None` for.
    std::fs::copy(assets_dir().join("cover.jpg"), tmp.path().join("cover.jpg"))?;

    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let cover_cache = artwork::new_cover_cache();
    let self_writes = Arc::new(SelfWrites::default());

    let (_, genre_before) =
        set_genre(&db, &artwork_dir, &cover_cache, &self_writes, id, "Kept Genre").await?;

    // A cover on the row and an orphan beside it: the two things the gated passes would reach.
    set_test_artwork(&db, id, "/covers/kept.jpg").await?;
    execute(&db, "INSERT INTO genres (name) VALUES ('Stray Genre')").await?;

    let edit = TagEdit { rating: FieldEdit::Set(4), ..TagEdit::default() };
    let (report, _) =
        write_tag_edit(&db, &artwork_dir, &cover_cache, &self_writes, &[id], &edit, None).await?;
    assert_eq!(report.updated, 1);
    assert_eq!(report.failures, [] as [(String, String); 0]);

    let (artwork_path, genre_after, rating): (String, i64, i64) = fetch_one(
        &db,
        &format!("SELECT artwork_path, genre_id, rating FROM tracks WHERE id = {id}"),
    )
    .await?;

    assert_eq!(rating, 4, "the star still reaches the row through the re-extract");
    assert_eq!(artwork_path, "/covers/kept.jpg", "the skipped re-extract must not null the cover");
    assert_eq!(genre_after, genre_before, "a rating write re-homes nothing");

    let strays: i64 =
        fetch_one(&db, "SELECT COUNT(*) FROM genres WHERE name = 'Stray Genre'").await?;
    assert_eq!(strays, 1, "a rating write must not pay for a whole-table orphan sweep");
    Ok(())
}

/// The other half of the gate: an edit that really does re-home the track still sweeps the parent
/// it emptied. A field dropping out of `moves_between_parents` leaves orphans and nothing else
/// notices, `prune_orphans` being the only thing in the tree that deletes an emptied row.
#[tokio::test]
async fn a_genre_edit_still_sweeps_the_genre_it_emptied() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    let folder = tmp.path().to_string_lossy().into_owned();
    queries::folder::insert_folder(&db, &folder, true).await?;

    let path = stage(&tmp, "silence.flac")?;
    let id = seed_track(&db, &path.to_string_lossy()).await?;

    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let cover_cache = artwork::new_cover_cache();
    let self_writes = Arc::new(SelfWrites::default());

    let (_, emptied_id) =
        set_genre(&db, &artwork_dir, &cover_cache, &self_writes, id, "Genre Before").await?;
    let (_, landed_id) =
        set_genre(&db, &artwork_dir, &cover_cache, &self_writes, id, "Genre After").await?;

    assert_ne!(landed_id, emptied_id, "the genre rename must repoint genre_id");

    let survivors: i64 =
        fetch_one(&db, &format!("SELECT COUNT(*) FROM genres WHERE id = {emptied_id}")).await?;
    assert_eq!(survivors, 0, "the genre the move emptied is swept in the same transaction");
    Ok(())
}

/// A cover `Replace` across a same-album batch: every track row **and** the
/// shared album row must end on the cached picked cover, and the memoized FK
/// resolve must hand both tracks one `album_id`. Guards the `skip_artwork` branch
/// (the re-extract's per-track cover work is discarded here) and
/// `apply_replace_artwork`.
#[tokio::test]
async fn replace_artwork_lands_on_every_track_and_the_shared_album() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    let folder = tmp.path().to_string_lossy().into_owned();
    queries::folder::insert_folder(&db, &folder, true).await?;

    let a = stage(&tmp, "silence.flac")?;
    let b = stage(&tmp, "silence.mp3")?;
    let a_id = seed_track(&db, &a.to_string_lossy()).await?;
    let b_id = seed_track(&db, &b.to_string_lossy()).await?;

    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let cover_cache = artwork::new_cover_cache();
    let self_writes = Arc::new(SelfWrites::default());

    // Write a deterministic shared artist/album so the re-extract lands both
    // files in one album regardless of the fixtures' own tags — then the memo
    // and the Replace roll-up have a single album to converge on.
    let edit = TagEdit {
        artist: FieldEdit::Set(ArtistCredit::from_name("Shared Artist")),
        album: FieldEdit::Set("Shared Album".to_owned()),
        artwork: ArtworkEdit::Replace,
        ..TagEdit::default()
    };
    let source = assets_dir().join("cover.jpg");
    let (report, updated) = write_tag_edit(
        &db,
        &artwork_dir,
        &cover_cache,
        &self_writes,
        &[a_id, b_id],
        &edit,
        Some(source.as_path()),
    )
    .await?;

    assert_eq!(report.updated, 2);
    assert_eq!(updated, vec![a_id, b_id]);
    assert_eq!(report.failures, [] as [(String, String); 0]);

    // Bind to non-null types (both columns are set after a successful Replace),
    // so a NULL would fail the test rather than needing an `expect`.
    let (art_a, album_a): (String, i64) =
        fetch_one(&db, &format!("SELECT artwork_path, album_id FROM tracks WHERE id = {a_id}"))
            .await?;
    let (art_b, album_b): (String, i64) =
        fetch_one(&db, &format!("SELECT artwork_path, album_id FROM tracks WHERE id = {b_id}"))
            .await?;

    assert_eq!(art_a, art_b, "both tracks share the replaced cover");
    assert!(
        tmp.path().join(&art_a).starts_with(&artwork_dir),
        "the cover is cached under the artwork dir"
    );
    assert_eq!(album_a, album_b, "same-album batch resolves to one album_id");

    let album_art: String =
        fetch_one(&db, &format!("SELECT artwork_path FROM albums WHERE id = {album_a}")).await?;
    assert_eq!(album_art, art_a, "the album card gets the replaced cover too");

    Ok(())
}

/// The module doc's warning, executed. A tag write rewrites the file, so the row owes a fresh
/// hash, size and mtime *together*. Refresh the mtime and leave the hash behind and
/// `file_is_current` reads the row as current from then on, so no later scan repairs it: the
/// stale hash is then what a cross-device move would be matched on, and the match that carries a
/// rating and a play count across a delete fails.
#[tokio::test]
async fn a_tag_edit_leaves_the_row_describing_the_file_it_wrote() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    let folder = tmp.path().to_string_lossy().into_owned();
    queries::folder::insert_folder(&db, &folder, true).await?;

    let path = stage(&tmp, "silence.mp3")?;
    let path_str = path.to_string_lossy().into_owned();
    let id = seed_track(&db, &path_str).await?;

    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let edit = TagEdit { title: FieldEdit::Set("Rewritten".to_owned()), ..TagEdit::default() };
    write_tag_edit(
        &db,
        &artwork_dir,
        &artwork::new_cover_cache(),
        &Arc::new(SelfWrites::default()),
        &[id],
        &edit,
        None,
    )
    .await?;

    let (hash, size, mtime): (String, i64, String) = fetch_one(
        &db,
        &format!("SELECT file_hash, file_size, date_modified FROM tracks WHERE id = {id}"),
    )
    .await?;

    let on_disk = std::fs::metadata(&path)?;
    assert_eq!(hash, compute_file_hash(&path)?, "the row's hash is the file's, or a move is lost");
    assert_eq!(u64::try_from(size).ok(), Some(on_disk.len()));
    assert_eq!(Some(mtime.as_str()), date_modified_from_metadata(&on_disk).as_deref());

    // And so the incremental filter agrees the row is current, which is exactly what makes any
    // one of the three being stale permanent rather than self-correcting.
    let row = FileStamp { file_size: Some(size), date_modified: Some(mtime) };
    assert!(file_is_current(&path, row.borrowed()), "the next scan must have nothing left to do");
    Ok(())
}

/// The batched half of an artwork `Remove`: no external cover beside the file, so the
/// re-extract finds nothing and the row's path is nulled. The metadata UPDATE's `COALESCE`
/// cannot express that, which is why the removal is a second statement at all.
#[tokio::test]
async fn removing_a_cover_with_no_fallback_nulls_the_row() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    let folder = tmp.path().to_string_lossy().into_owned();
    queries::folder::insert_folder(&db, &folder, true).await?;

    let path = stage(&tmp, "silence-cover.flac")?;
    let id = seed_track(&db, &path.to_string_lossy()).await?;
    set_test_artwork(&db, id, "/cached/old.jpg").await?;

    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let edit = TagEdit { artwork: ArtworkEdit::Remove, ..TagEdit::default() };
    let (report, _) = write_tag_edit(
        &db,
        &artwork_dir,
        &artwork::new_cover_cache(),
        &Arc::new(SelfWrites::default()),
        &[id],
        &edit,
        None,
    )
    .await?;
    assert_eq!(report.updated, 1);

    let art: Option<String> =
        fetch_one(&db, &format!("SELECT artwork_path FROM tracks WHERE id = {id}")).await?;
    assert_eq!(art, None, "nothing is left pointing at the removed cover");
    Ok(())
}

/// The per-track half of the same `Remove`: a `cover.jpg` beside the file outlives the embedded
/// art, so the row keeps a cover rather than being nulled with its neighbours.
#[tokio::test]
async fn removing_a_cover_falls_back_to_the_one_beside_the_file() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    let folder = tmp.path().to_string_lossy().into_owned();
    queries::folder::insert_folder(&db, &folder, true).await?;

    let path = stage(&tmp, "silence-cover.flac")?;
    stage(&tmp, "cover.jpg")?;
    let id = seed_track(&db, &path.to_string_lossy()).await?;

    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let edit = TagEdit { artwork: ArtworkEdit::Remove, ..TagEdit::default() };
    write_tag_edit(
        &db,
        &artwork_dir,
        &artwork::new_cover_cache(),
        &Arc::new(SelfWrites::default()),
        &[id],
        &edit,
        None,
    )
    .await?;

    let art: String =
        fetch_one(&db, &format!("SELECT artwork_path FROM tracks WHERE id = {id}")).await?;
    assert!(
        tmp.path().join(&art).starts_with(&artwork_dir),
        "the external cover is cached and kept, not nulled: {art}"
    );
    Ok(())
}

async fn playlist_thumbnail(db: &DbPool, playlist: i64) -> Result<Option<String>, AppError> {
    Ok(queries::playlist::get_playlist_by_id(db, playlist).await?.thumbnail_path)
}

/// A playlist's automatic thumbnail is its first track's cover, and a cover edit reaches the
/// playlist without an edit to it. Left alone, the playlist keeps showing the removed cover, and
/// keeps its file out of the sweep's reach.
#[tokio::test]
async fn removing_a_playlists_first_cover_moves_its_thumbnail_to_the_next() -> Result<(), AppError>
{
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    queries::folder::insert_folder(&db, &tmp.path().to_string_lossy(), true).await?;
    let first = seed_track(&db, &stage(&tmp, "silence-cover.flac")?.to_string_lossy()).await?;
    let second = seed_track(&db, &tmp.path().join("second.flac").to_string_lossy()).await?;
    set_test_artwork(&db, first, "/cached/first.jpg").await?;
    set_test_artwork(&db, second, "/cached/second.jpg").await?;
    let playlist = queries::playlist::create_playlist(&db, "Mix", None).await?;
    queries::playlist::add_tracks_to_playlist(&db, playlist.id, vec![first, second]).await?;
    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let edit = TagEdit { artwork: ArtworkEdit::Remove, ..TagEdit::default() };

    write_tag_edit(
        &db,
        &artwork_dir,
        &artwork::new_cover_cache(),
        &Arc::new(SelfWrites::default()),
        &[first],
        &edit,
        None,
    )
    .await?;

    assert_eq!(playlist_thumbnail(&db, playlist.id).await?.as_deref(), Some("/cached/second.jpg"));
    Ok(())
}

#[tokio::test]
async fn replacing_a_playlists_first_cover_carries_its_thumbnail_along() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    queries::folder::insert_folder(&db, &tmp.path().to_string_lossy(), true).await?;
    let first = seed_track(&db, &stage(&tmp, "silence.flac")?.to_string_lossy()).await?;
    set_test_artwork(&db, first, "/cached/old.jpg").await?;
    let playlist = queries::playlist::create_playlist(&db, "Mix", None).await?;
    queries::playlist::add_tracks_to_playlist(&db, playlist.id, vec![first]).await?;
    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let edit = TagEdit { artwork: ArtworkEdit::Replace, ..TagEdit::default() };
    let source = assets_dir().join("cover.jpg");

    write_tag_edit(
        &db,
        &artwork_dir,
        &artwork::new_cover_cache(),
        &Arc::new(SelfWrites::default()),
        &[first],
        &edit,
        Some(source.as_path()),
    )
    .await?;

    let shown = playlist_thumbnail(&db, playlist.id).await?;
    assert!(
        shown.as_deref().is_some_and(|path| tmp.path().join(path).starts_with(&artwork_dir)),
        "the playlist still shows {shown:?} rather than the replaced cover"
    );
    Ok(())
}

/// A `Replace` whose picked image never arrived fails the whole edit, and it fails before the
/// write pass rather than partway through it. Every file in the batch is still the one the user
/// had.
#[tokio::test]
async fn a_replace_with_no_source_touches_no_file() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    let folder = tmp.path().to_string_lossy().into_owned();
    queries::folder::insert_folder(&db, &folder, true).await?;

    let path = stage(&tmp, "silence.mp3")?;
    let id = seed_track(&db, &path.to_string_lossy()).await?;
    let before = compute_file_hash(&path)?;

    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let edit = TagEdit { artwork: ArtworkEdit::Replace, ..TagEdit::default() };
    let result = write_tag_edit(
        &db,
        &artwork_dir,
        &artwork::new_cover_cache(),
        &Arc::new(SelfWrites::default()),
        &[id],
        &edit,
        None,
    )
    .await;

    assert!(matches!(result, Err(AppError::Metadata { .. })));
    assert_eq!(compute_file_hash(&path)?, before, "the file was rewritten by a failed edit");
    Ok(())
}

/// A track dropped in from outside every library folder sits under the folder its import made,
/// which no library lookup answers. The edit rewrites its file all the same, so the row has to take
/// it, under the folder it already has: reported instead, it would keep tags the file no longer
/// carries, and no scan visits an import's folder to repair it.
#[tokio::test]
async fn a_track_imported_from_outside_the_library_takes_the_edit() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    // The library folder is a sibling of where the file actually sits.
    let elsewhere = tmp.path().join("elsewhere");
    std::fs::create_dir(&elsewhere)?;
    queries::folder::insert_folder(&db, &elsewhere.to_string_lossy(), true).await?;

    let path = stage(&tmp, "silence.mp3")?;
    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let cover_cache = artwork::new_cover_cache();
    let imported =
        import_files(&db, &artwork_dir, &cover_cache, &[path.to_string_lossy().into_owned()])
            .await?;
    let [id] = imported.opened.concat()[..] else {
        return Err(AppError::not_found_msg("expected exactly the one imported track"));
    };
    let folder_query = format!(
        "SELECT t.folder_id, f.is_enabled FROM tracks t \
         JOIN folders f ON f.id = t.folder_id WHERE t.id = {id}"
    );
    let (folder_before, is_library_folder): (i64, bool) = fetch_one(&db, &folder_query).await?;
    assert!(!is_library_folder, "the import files it under a folder made for its own directory");

    let edit = TagEdit { title: FieldEdit::Set("Nowhere".to_owned()), ..TagEdit::default() };
    let (report, updated) = write_tag_edit(
        &db,
        &artwork_dir,
        &cover_cache,
        &Arc::new(SelfWrites::default()),
        &[id],
        &edit,
        None,
    )
    .await?;

    assert_eq!(report.updated, 1);
    assert_eq!(updated, [id]);
    let title: String =
        fetch_one(&db, &format!("SELECT title FROM tracks WHERE id = {id}")).await?;
    assert_eq!(title, "Nowhere");
    let (folder_after, _): (i64, bool) = fetch_one(&db, &folder_query).await?;
    assert_eq!(
        folder_after, folder_before,
        "a tag edit moves no file, so its row keeps its folder"
    );
    Ok(())
}

/// Opening the dialog and pressing Save without changing anything must reach no file. lofty
/// rewrites the tag whether or not anything differs, so without the guard a reflexive Save
/// rewrites every file in the selection, moves every mtime, and hands the watcher a batch of
/// changes the user never made.
#[tokio::test]
async fn an_edit_that_changes_nothing_rewrites_no_file() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    let folder = tmp.path().to_string_lossy().into_owned();
    queries::folder::insert_folder(&db, &folder, true).await?;

    let path = stage(&tmp, "silence.mp3")?;
    let id = seed_track(&db, &path.to_string_lossy()).await?;
    let before = compute_file_hash(&path)?;

    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let (report, updated) = write_tag_edit(
        &db,
        &artwork_dir,
        &artwork::new_cover_cache(),
        &Arc::new(SelfWrites::default()),
        &[id],
        &TagEdit::default(),
        None,
    )
    .await?;

    assert_eq!(compute_file_hash(&path)?, before, "a Save that changed nothing rewrote the file");
    assert_eq!(report.updated, 0);
    assert!(updated.is_empty(), "and left the caller nothing to resync or repaint");
    Ok(())
}

/// **The meeting point of the two halves of a cleared release field.** `upsert_album` coalesces
/// the NULL away — that is what stops one track saying nothing from blanking what its neighbours
/// said — so emptying a label is `clear_release_tags` running after the re-ingest. Neither half is
/// visible from the other, and the commit is the only place both run.
#[tokio::test]
async fn clearing_a_release_field_empties_the_column_the_upsert_cannot() -> Result<(), AppError> {
    let db = DbPool::test_pool().await?;
    let tmp = TempDir::new()?;
    let folder = tmp.path().to_string_lossy().into_owned();
    queries::folder::insert_folder(&db, &folder, true).await?;

    let path = stage(&tmp, "silence.flac")?;
    let path_str = path.to_string_lossy().into_owned();
    let id = seed_track(&db, &path_str).await?;

    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;
    let cover_cache = artwork::new_cover_cache();
    let self_writes = Arc::new(SelfWrites::default());

    // The album comes with them: a release field describes a release, and the fixture carries no
    // album tag of its own, so the re-ingest would leave the row pointing at nothing to write to.
    let set = TagEdit {
        album: FieldEdit::Set("Kind of Blue".to_owned()),
        label: FieldEdit::Set("ECM".to_owned()),
        catalog_number: FieldEdit::Set("ECM 1064".to_owned()),
        compilation: FieldEdit::Set(true),
        ..TagEdit::default()
    };
    write_tag_edit(&db, &artwork_dir, &cover_cache, &self_writes, &[id], &set, None).await?;
    assert_eq!(
        stored_release(&db, id).await?,
        (Some("ECM".to_owned()), Some("ECM 1064".to_owned()), true)
    );

    let cleared = TagEdit {
        label: FieldEdit::Clear,
        // A switch has no third state, so an un-ticked box arrives as `Set(false)`.
        compilation: FieldEdit::Set(false),
        ..TagEdit::default()
    };
    let (report, _) =
        write_tag_edit(&db, &artwork_dir, &cover_cache, &self_writes, &[id], &cleared, None)
            .await?;

    assert_eq!(report.failures, [] as [(String, String); 0]);
    assert_eq!(
        stored_release(&db, id).await?,
        (None, Some("ECM 1064".to_owned()), false),
        "the field the edit named goes, and only that one"
    );
    Ok(())
}

/// A track's album row, as the two release columns this exercise touches plus the flag.
async fn stored_release(
    db: &DbPool,
    track_id: i64,
) -> Result<(Option<String>, Option<String>, bool), AppError> {
    fetch_one(
        db,
        &format!(
            "SELECT al.label, al.catalog_number, al.is_compilation \
             FROM tracks t JOIN albums al ON al.id = t.album_id WHERE t.id = {track_id}"
        ),
    )
    .await
}

/// A rename forgets the directory's answer, which the panel may be showing.
#[test]
fn a_lyrics_write_or_a_rename_reloads_the_playing_lyrics() {
    let lyrics = TagEdit { lyrics: FieldEdit::Set("words".into()), ..TagEdit::default() };
    let rename = TagEdit { title: FieldEdit::Set("New".into()), ..TagEdit::default() };
    let neither = TagEdit { comment: FieldEdit::Set("New".into()), ..TagEdit::default() };

    assert!(reloads_playing_lyrics(&lyrics), "a lyrics write");
    assert!(reloads_playing_lyrics(&rename), "a rename alone");
    assert!(!reloads_playing_lyrics(&neither), "an edit to neither");
}

/// Whether a batch's unsupported fields can be named in the toast or only counted.
///
/// The toast has room for one clause, so it is offered exactly when every file that refused
/// something refused the same fields in the same container. Anything else falls back to the count,
/// which is the honest answer rather than the first file's story told about all of them.
mod unsupported_agreement {
    use super::super::{TagEditReport, UnsupportedWrite};
    use tunebirch_core::entities::credits::CreditRole;
    use tunebirch_core::entities::tags::TagField;

    fn refused(
        path: &str,
        format: Option<&'static str>,
        fields: Vec<TagField>,
    ) -> UnsupportedWrite {
        UnsupportedWrite { path: path.to_owned(), format, fields }
    }

    fn report(unsupported: Vec<UnsupportedWrite>) -> TagEditReport {
        TagEditReport { unsupported, ..TagEditReport::default() }
    }

    #[test]
    fn one_container_refusing_one_set_of_fields_is_named_in_full() {
        let performer = vec![TagField::Credit(CreditRole::Performer)];
        let batch = report(vec![
            refused("/music/a.mp3", Some("MP3"), performer.clone()),
            refused("/music/b.mp3", Some("MP3"), performer.clone()),
        ]);

        assert_eq!(batch.unsupported_agreement(), Some(("MP3", performer.as_slice())));
    }

    /// A batch spanning two containers refuses different things for different reasons, and naming
    /// either one tells the user the other file is fine when it is not.
    #[test]
    fn two_containers_refusing_different_fields_are_only_counted() {
        let batch = report(vec![
            refused("/music/a.mp3", Some("MP3"), vec![TagField::Credit(CreditRole::Performer)]),
            refused("/music/b.m4a", Some("M4A"), vec![TagField::Credit(CreditRole::Arranger)]),
        ]);

        assert_eq!(batch.unsupported_agreement(), None);
    }

    /// One container can still refuse different fields per file, the edit being a diff against each
    /// file's own starting point.
    #[test]
    fn one_container_refusing_different_fields_per_file_is_only_counted() {
        let batch = report(vec![
            refused("/music/a.mp3", Some("MP3"), vec![TagField::Credit(CreditRole::Performer)]),
            refused("/music/b.mp3", Some("MP3"), vec![TagField::Lyrics]),
        ]);

        assert_eq!(batch.unsupported_agreement(), None);
    }

    /// A container lofty grew after this build has no name to put in the clause, so it costs the
    /// name and falls back on the count rather than printing a blank.
    #[test]
    fn a_container_this_build_cannot_name_is_counted_rather_than_named() {
        let batch = report(vec![refused("/music/a.xyz", None, vec![TagField::Lyrics])]);

        assert_eq!(batch.unsupported_agreement(), None);
    }

    /// The common case by far: every field landed, so there is nothing to agree about.
    #[test]
    fn a_report_with_nothing_unsupported_agrees_on_nothing() {
        assert_eq!(report(vec![]).unsupported_agreement(), None);
    }
}
