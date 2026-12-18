//! What a scan's repair does to a library reference whose stored file is not where it says.

use std::path::Path;

use tempfile::TempDir;

use super::forget_missing;
use crate::state::HoldCount;
use tunebirch_core::config::{Paths, stored_artwork_path};
use tunebirch_core::error::AppError;
use tunebirch_store::database::queries::fixtures::{
    execute, fetch_one, insert_test_track, quoted, set_test_artwork,
};
use tunebirch_store::database::{DbPool, queries};

const STORED_NAME: &str = "33fb807d1f1b7cbb.jpg";

/// A data root with its stores created, one folder and one track in it.
struct Library {
    db: DbPool,
    paths: Paths,
    track: i64,
    restoring: HoldCount,
    tmp: TempDir,
}

impl Library {
    async fn new() -> Result<Self, AppError> {
        let tmp = TempDir::new()?;
        let paths = Paths::rooted_at(tmp.path().to_path_buf());
        paths.create_dirs()?;
        let db = DbPool::test_pool().await?;
        let music = tmp.path().join("music");
        queries::folder::insert_folder(&db, &as_str(&music), true).await?;
        let track =
            insert_test_track(&db, &as_str(&music.join("a.mp3")), "A", "Artist", "Album", "Rock")
                .await?;
        Ok(Self { db, paths, track, restoring: HoldCount::new(), tmp })
    }

    /// Stored as a writer stores it, relative to the data folder, which the check has to resolve.
    async fn set_cover(&self, track: i64, file: &Path) -> Result<(), AppError> {
        set_test_artwork(&self.db, track, &stored_artwork_path(file)).await
    }

    async fn cover(&self) -> Result<Option<String>, AppError> {
        let id = self.track;
        fetch_one(&self.db, &format!("SELECT artwork_path FROM tracks WHERE id = {id}")).await
    }
}

fn as_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[tokio::test]
async fn a_reference_to_a_file_still_in_the_store_is_left_alone() -> Result<(), AppError> {
    let library = Library::new().await?;
    let stored = library.paths.artwork_dir.join(STORED_NAME);
    std::fs::write(&stored, b"a cover")?;
    library.set_cover(library.track, &stored).await?;

    let notice = forget_missing(&library.db, &library.paths, &library.restoring).await?;

    assert_eq!(
        (notice.is_some(), library.cover().await?),
        (false, Some(stored_artwork_path(&stored)))
    );
    Ok(())
}

/// Every refill fills an empty column and leaves a set one alone, and the scan's size and mtime
/// gate never re-reads an unchanged track, so only clearing the row lets a scan put it back.
#[tokio::test]
async fn a_reference_to_a_file_gone_from_every_store_is_cleared() -> Result<(), AppError> {
    let library = Library::new().await?;
    library.set_cover(library.track, &library.paths.artwork_dir.join(STORED_NAME)).await?;

    forget_missing(&library.db, &library.paths, &library.restoring).await?;

    assert_eq!(library.cover().await?, None);
    Ok(())
}

/// The notice says covers are being restored for as long as the scan putting them back runs,
/// and a scan that stops or fails part way must not leave it up.
#[tokio::test]
async fn the_restore_notice_is_up_exactly_as_long_as_it_is_held() -> Result<(), AppError> {
    let library = Library::new().await?;
    library.set_cover(library.track, &library.paths.artwork_dir.join(STORED_NAME)).await?;

    let notice = forget_missing(&library.db, &library.paths, &library.restoring).await?;
    let while_held = library.restoring.is_held();
    drop(notice);

    assert_eq!((while_held, library.restoring.is_held()), (true, false));
    Ok(())
}

/// The roll-ups run in the clearing transaction, so a cover another of the album's tracks still
/// holds is back before the scan starts rather than after it.
#[tokio::test]
async fn clearing_a_cover_hands_the_album_one_a_sibling_still_holds() -> Result<(), AppError> {
    let library = Library::new().await?;
    let gone = library.paths.artwork_dir.join(STORED_NAME);
    let held = library.paths.artwork_dir.join("4cccaf4d4b4cea11.jpg");
    std::fs::write(&held, b"a cover")?;
    let sibling = insert_test_track(
        &library.db,
        &as_str(&library.tmp.path().join("music").join("b.mp3")),
        "B",
        "Artist",
        "Album",
        "Rock",
    )
    .await?;
    library.set_cover(library.track, &gone).await?;
    library.set_cover(sibling, &held).await?;
    let gone_cover = quoted(&stored_artwork_path(&gone));
    execute(
        &library.db,
        &format!("UPDATE albums SET artwork_path = {gone_cover} WHERE name = 'Album'"),
    )
    .await?;

    forget_missing(&library.db, &library.paths, &library.restoring).await?;

    let album: Option<String> =
        fetch_one(&library.db, "SELECT artwork_path FROM albums WHERE name = 'Album'").await?;
    assert_eq!(album, Some(stored_artwork_path(&held)));
    Ok(())
}
