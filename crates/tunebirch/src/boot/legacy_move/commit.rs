//! The move's commit: the old folder renamed onto the new name or, where a tarball install already
//! made the new folder, emptied into it and removed.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tunebirch_core::error::describe;

use super::{Stop, inside, rename_if_present};

/// How long a refused rename is retried before the session runs from the old folder. Windows
/// refuses one while any file inside is open, as a log in an editor or an indexer's read.
#[cfg(windows)]
const RENAME_PATIENCE: Duration = Duration::from_secs(2);
#[cfg(not(windows))]
const RENAME_PATIENCE: Duration = Duration::ZERO;
const RENAME_RETRY: Duration = Duration::from_millis(100);

/// The first entry the move would land on in an existing new folder. An interrupted merge finds
/// none, what it moved having left the old folder.
pub(super) fn first_collision(old: &Path, new: &Path) -> io::Result<Option<PathBuf>> {
    if !std::fs::exists(new)? {
        return Ok(None);
    }
    for entry in std::fs::read_dir(old)? {
        let Some(name) = inside::landing_name(old, &entry?.file_name()) else {
            continue;
        };
        let landing = new.join(&name);
        // The old copy of an install's file is dropped rather than landed.
        if std::fs::exists(&landing)? && !inside::is_install_file(&name) {
            return Ok(Some(landing));
        }
    }
    Ok(None)
}

/// Whether `new` holds anything a merge brought, beyond what a tarball install and its updater put
/// there. A folder that can't be read answers no, rather than stopping every boot over it.
pub(super) fn merge_begun(new: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(new) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = PathBuf::from(entry.file_name());
        !inside::is_install_file(&name) && !inside::is_staged_update(&name)
    })
}

pub(super) fn commit(old: &Path, new: &Path, warnings: &mut Vec<String>) -> Result<(), Stop> {
    if std::fs::exists(new).map_err(Stop::Defer)? {
        merge(old, new, warnings)
    } else {
        rename_folder(old, new).map_err(Stop::Defer)
    }
}

fn rename_folder(old: &Path, new: &Path) -> io::Result<()> {
    let give_up_at = Instant::now() + RENAME_PATIENCE;
    loop {
        match std::fs::rename(old, new) {
            Ok(()) => return Ok(()),
            Err(e) if Instant::now() >= give_up_at => return Err(e),
            Err(_) => std::thread::sleep(RENAME_RETRY),
        }
    }
}

/// Every entry into `new`, the commit being the last one moved. A failure puts back what went, so
/// neither folder holds half the library, and halts the boot where it can't.
fn merge(old: &Path, new: &Path, warnings: &mut Vec<String>) -> Result<(), Stop> {
    let names = std::fs::read_dir(old)
        .and_then(|entries| {
            entries.map(|entry| Ok(entry?.file_name())).collect::<io::Result<Vec<_>>>()
        })
        .map_err(Stop::Defer)?;

    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    for name in names {
        let (from, to) = (old.join(&name), new.join(&name));
        if let Err(error) = rename_if_present(&from, &to) {
            for (from, to) in moved.iter().rev() {
                std::fs::rename(to, from).map_err(Stop::Halt)?;
            }
            return Err(Stop::Defer(error));
        }
        moved.push((from, to));
    }

    // Empty now, so a failure leaves only the folder, which the next boot finds empty and removes.
    if let Err(e) = std::fs::remove_dir(old) {
        warnings.push(format!("could not remove the emptied {}: {}", old.display(), describe(&e)));
    }
    Ok(())
}
