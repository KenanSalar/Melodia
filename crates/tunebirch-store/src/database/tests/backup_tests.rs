use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use super::{create, file_name, prune};
use crate::database::queries;
use crate::database::queries::fixtures::insert_test_track;
use crate::database::{DbPool, sql};
use tunebirch_core::config::Paths;
use tunebirch_core::error::AppError;

/// A [`Paths`] rooted in a throwaway directory, with the subdirectories [`Paths::create_dirs`]
/// creates already in place. Creation is best-effort — a failure surfaces as a missing-file
/// error in the test body.
///
/// Per-crate rather than shared: the testkit names no workspace type, which is what keeps it a
/// leaf every other crate can dev-depend on without a cycle.
fn paths_in(dir: &Path) -> Paths {
    let paths = Paths::rooted_at(dir.to_path_buf());
    let _ = paths.create_dirs();
    paths
}

/// Everything in `dir`, sorted. Backup names are equal-width within a
/// generation, so lexicographic order is chronological order — the same
/// property retention leans on.
fn entry_names(dir: &Path) -> Result<Vec<String>, AppError> {
    let mut names: Vec<String> = std::fs::read_dir(dir)?
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    Ok(names)
}

/// A real, file-backed, migrated database in `dir`, opened as a launch opens it.
///
/// Deliberately not `DbPool::test_pool()`: production backs up a WAL database, and
/// an in-memory one has no `-wal` sidecar for the copy to fold in.
async fn open_db(dir: &Path) -> Result<(Paths, DbPool), AppError> {
    let paths = paths_in(dir);
    let db = crate::database::init_database(&paths).await?;
    Ok((paths, db))
}

/// How many tracks the backup at `path` holds, opened read-only as a restore would find it.
fn tracks_in(path: &Path) -> Result<i64, AppError> {
    let restored = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    sql::fetch_one(&restored, "SELECT COUNT(*) FROM tracks", ())
}

/// The question the whole module exists to answer: is the file it leaves behind
/// a database you could restore from?
///
/// The track is inserted and never checkpointed, so at the moment of the backup
/// it lives in the `-wal` sidecar rather than in `tunebirch.db`, and copying that
/// one file would lose it. Counting it back out of the copy is what says `VACUUM
/// INTO` folded the WAL in, and that the result stands alone with no sidecars of
/// its own.
#[tokio::test]
async fn a_backup_round_trips_as_an_openable_database() -> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let (paths, db) = open_db(tmp.path()).await?;
    queries::folder::insert_folder(&db, "/test", true).await?;
    insert_test_track(&db, "/test/song.mp3", "Song", "Art", "Alb", "Pop").await?;

    // A 32-byte WAL is the header alone. Anything past it is a frame a copy of
    // `tunebirch.db` on its own would have lost. Assert it, or a checkpoint
    // landing here first would leave the test passing and proving nothing.
    let wal = std::fs::metadata(tmp.path().join("tunebirch.db-wal"))?.len();
    assert!(wal > 32, "nothing was left in the WAL for the backup to fold in");

    let path = create(&db, &paths.backups_dir, 20_260_514_000_000).await?;
    assert_eq!(entry_names(&paths.backups_dir)?, ["tunebirch-v20260514000000.db"],);
    db.close().await;

    assert_eq!(tracks_in(&path)?, 1);
    Ok(())
}

/// The staging path reaches `VACUUM INTO` bound, so a `'` in it is only text. Spliced into the
/// statement, the first one would close the literal early and `SQLite` refuse the statement,
/// which `main` treats as fatal: no launch at all once a migration is pending.
///
/// Not a hypothetical directory: `TUNEBIRCH_DATA_DIR` makes the root the user's choice, and an
/// apostrophe in a home folder name is ordinary on Windows and macOS. Every other test here
/// roots in a bare `tempdir`, which never produces one.
#[tokio::test]
async fn a_backup_survives_an_apostrophe_in_its_own_path() -> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("someone's music");
    std::fs::create_dir_all(&root)?;

    let (paths, db) = open_db(&root).await?;
    queries::folder::insert_folder(&db, "/test", true).await?;
    insert_test_track(&db, "/test/song.mp3", "Song", "Art", "Alb", "Pop").await?;

    let path = create(&db, &paths.backups_dir, 20_260_906_000_000).await?;
    db.close().await;

    // Opening it is what separates a statement the engine ran from one it merely accepted.
    assert_eq!(tracks_in(&path)?, 1);
    Ok(())
}

/// A Windows profile folder can hold any letter, and the data folder sits under it. There the path
/// is converted to UTF-16 on its way to the file, where Linux hands over its bytes, and a failed
/// backup stops the launch.
#[tokio::test]
async fn a_backup_survives_a_non_ascii_letter_in_its_own_path() -> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("Müller 音楽 𝄞");
    std::fs::create_dir_all(&root)?;

    let (paths, db) = open_db(&root).await?;
    queries::folder::insert_folder(&db, "/test", true).await?;
    insert_test_track(&db, "/test/song.mp3", "Song", "Art", "Alb", "Pop").await?;

    let path = create(&db, &paths.backups_dir, 20_261_108_000_000).await?;
    db.close().await;

    assert_eq!(tracks_in(&path)?, 1);
    Ok(())
}

/// The writer's open creates the database file, so the existence check runs before it, or every
/// first launch backs up an empty schema.
#[tokio::test]
async fn a_fresh_database_is_not_backed_up() -> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let (paths, db) = open_db(tmp.path()).await?;
    db.close().await;
    assert!(
        entry_names(&paths.backups_dir)?.is_empty(),
        "a first launch backed up its own empty schema",
    );

    // Second launch: the schema is current, so there is still nothing pending
    // and still nothing to copy.
    let (paths, db) = open_db(tmp.path()).await?;
    db.close().await;
    assert_eq!(entry_names(&paths.backups_dir)?, [] as [String; 0]);
    Ok(())
}

/// Written out of order on purpose: a prune that trusted `read_dir` order rather
/// than the version in the name would pass on a sorted directory.
#[test]
fn prune_keeps_the_newest_and_deletes_the_rest() -> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    for version in [5, 1, 4, 2, 3] {
        std::fs::write(tmp.path().join(file_name(version)), b"x")?;
    }

    prune(tmp.path());

    assert_eq!(entry_names(tmp.path())?, ["tunebirch-v3.db", "tunebirch-v4.db", "tunebirch-v5.db"],);
    Ok(())
}

/// The safety property: pruning is gated on parsing a name back into the scheme
/// this module writes, not on the file merely sitting in the directory. The
/// mutation to catch is a sweep that deletes by age or by count alone.
#[test]
fn prune_never_touches_a_name_it_did_not_write() -> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let decoys = [
        "tunebirch.db",
        "tunebirch.db-wal",
        "tunebirch.db-shm",
        "tunebirch.db.backup-checksum-20260803-015933",
        "tunebirch-vNOPE.db",
        "tunebirch-vNOPE.db.tmp",
        "notes.txt",
    ];
    for name in decoys {
        std::fs::write(tmp.path().join(name), b"x")?;
    }
    for version in 1..=5 {
        std::fs::write(tmp.path().join(file_name(version)), b"x")?;
    }

    prune(tmp.path());

    for name in decoys {
        assert!(tmp.path().join(name).exists(), "prune deleted {name}");
    }
    Ok(())
}

/// `VACUUM INTO` fills its target incrementally, so a crash part-way leaves a
/// partial file. Staging it under `.tmp` is what keeps that file from wearing a
/// name that reads as a complete backup — which `create` would then skip over
/// forever, and a user could restore from.
#[tokio::test]
async fn an_interrupted_backup_leaves_nothing_to_restore_from() -> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let (paths, db) = open_db(tmp.path()).await?;

    let retried = paths.backups_dir.join("tunebirch-v7.db.tmp");
    let abandoned = paths.backups_dir.join("tunebirch-v9.db.tmp");
    std::fs::write(&retried, b"not a database")?;
    std::fs::write(&abandoned, b"not a database")?;

    create(&db, &paths.backups_dir, 7).await?;
    db.close().await;
    assert!(!retried.exists(), "create wrote around the staged copy");

    // Nobody retried version 9, so retention is what collects it — and it never
    // counted toward the retention limit on the way.
    prune(&paths.backups_dir);
    assert_eq!(entry_names(&paths.backups_dir)?, ["tunebirch-v7.db"]);
    Ok(())
}

/// A failed migration is rolled back, so a re-attempt finds the database at the
/// version the existing file already captured. Re-copying it would be identical
/// bytes, on every launch, for as long as the migration keeps failing.
#[tokio::test]
async fn create_skips_a_version_it_already_has() -> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let (paths, db) = open_db(tmp.path()).await?;

    let existing = paths.backups_dir.join(file_name(3));
    std::fs::write(&existing, b"the earlier attempt")?;

    create(&db, &paths.backups_dir, 3).await?;
    db.close().await;

    assert_eq!(std::fs::read(&existing)?, b"the earlier attempt");
    Ok(())
}
