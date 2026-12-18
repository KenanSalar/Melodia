use std::path::Path;

use tunebirch_core::error::AppError;

use super::rename_backups;

fn entry_names(dir: &Path) -> Result<Vec<String>, AppError> {
    let mut names: Vec<String> = std::fs::read_dir(dir)?
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    Ok(names)
}

/// Loose backups from the versions that kept them beside the database land in `backups/` under
/// the new scheme, the one written before any migration as version 0.
///
/// The live database's name is the loose prefix minus one segment, so the decoys matter most: a
/// matcher loosened to `melodia.db.` would file the library away as a backup, and every other
/// assertion would still pass.
#[test]
fn legacy_backups_are_adopted() -> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let old = tmp.path();
    let backups = old.join("backups");
    std::fs::create_dir_all(&backups)?;

    let legacy = [
        "melodia.db.pre-migration-backup",
        "melodia.db.backup-v20260514000000",
        "melodia.db.backup-v20260612000000",
        "melodia.db.backup-v20260705000000",
        "melodia.db.backup-v20260708000000",
        "melodia.db.backup-v20260802000000",
    ];
    for name in legacy {
        std::fs::write(old.join(name), b"x")?;
    }
    // The database, plus the sidecars an unclean exit leaves beside it.
    let live = ["melodia.db", "melodia.db-wal", "melodia.db-shm"];
    for name in live {
        std::fs::write(old.join(name), b"x")?;
    }
    // Made by hand, so neither ours to move nor ours to delete.
    let manual = old.join("melodia.db.backup-checksum-20260803-015933");
    std::fs::write(&manual, b"x")?;
    // Kept already, so the loose copy of this version is dropped rather than moved over it.
    let already = backups.join("tunebirch-v20260802000000.db");
    std::fs::write(&already, b"the copy already in backups")?;

    rename_backups(old, &backups)?;

    for name in legacy {
        assert!(!old.join(name).exists(), "{name} was left loose");
    }
    for name in live {
        assert!(old.join(name).exists(), "the adoption took {name}");
    }
    assert!(manual.exists(), "a hand-made backup was swept up");
    assert_eq!(
        std::fs::read(&already)?,
        b"the copy already in backups",
        "adoption overwrote the copy already kept",
    );
    assert_eq!(
        entry_names(&backups)?,
        [
            "tunebirch-v0.db",
            "tunebirch-v20260514000000.db",
            "tunebirch-v20260612000000.db",
            "tunebirch-v20260705000000.db",
            "tunebirch-v20260708000000.db",
            "tunebirch-v20260802000000.db",
        ],
    );
    Ok(())
}
