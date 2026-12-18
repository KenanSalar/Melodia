//! The renames inside the old folder: the database, its backups, its logs and a tarball install's
//! files, each under its new name before the folder itself moves.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use tunebirch_core::brand;
use tunebirch_core::config::Paths;
use tunebirch_core::error::describe;

use super::{Stop, rename_if_present};

const OLD_DATABASE: &str = "melodia.db";
const DATABASE_SIDECARS: [&str; 2] = ["-wal", "-shm"];

const OLD_BACKUP_PREFIX: &str = "melodia-v";
const BACKUP_SUFFIX: &str = ".db";
const BACKUP_TMP_SUFFIX: &str = ".tmp";
/// What older versions wrote loose beside the database, before `backups/`.
const OLD_LOOSE_BACKUP_PREFIX: &str = "melodia.db.backup-v";
const OLD_INITIAL_BACKUP: &str = "melodia.db.pre-migration-backup";

const OLD_LOG_PREFIX: &str = "melodia_r";

pub(super) const OLD_BINARY: &str = "Melodia";
/// What the old updater stages beside a tarball install's binary, which the new one reaps only
/// under the new name.
const OLD_STAGED: [&str; 5] = [
    "Melodia.old",
    "Melodia.new",
    "Melodia.new.meta.json",
    "Melodia.new.tar.gz",
    "Melodia.new.tar.gz.meta.json",
];
const LICENSE_FILES: [&str; 2] = ["LICENSE", "licenses"];

pub(super) fn old_database(old: &Path) -> PathBuf {
    old.join(OLD_DATABASE)
}

pub(super) fn rename_all(old: &Path, new: &Path, warnings: &mut Vec<String>) -> Result<(), Stop> {
    let layout = Paths::rooted_at(old.to_path_buf());
    rename_database(old, &layout.db_path)?;
    rename_backups(old, &layout.backups_dir).map_err(Stop::Defer)?;
    rename_logs(&layout.logs_dir, warnings);
    clear_tarball_install(old, new).map_err(Stop::Defer)
}

/// The name an entry of the old folder lands under in the new one, `None` for one the move drops.
/// A loose backup lands as the backups folder it is filed into.
pub(super) fn landing_name(old: &Path, entry: &OsStr) -> Option<PathBuf> {
    let Some(name) = entry.to_str() else {
        return Some(entry.into());
    };
    if OLD_STAGED.contains(&name) {
        return None;
    }
    let layout = Paths::rooted_at(old.to_path_buf());
    let landing = if name == OLD_BINARY {
        PathBuf::from(brand::NAME)
    } else if loose_backup_version(name).is_some() {
        layout.backups_dir.file_name()?.into()
    } else if let Some(suffix) = database_suffix(name) {
        with_suffix(Path::new(layout.db_path.file_name()?), suffix)
    } else {
        PathBuf::from(name)
    };
    Some(landing)
}

/// A tarball install's own file, which an install already in the new folder supersedes.
pub(super) fn is_install_file(name: &Path) -> bool {
    name == Path::new(brand::NAME) || LICENSE_FILES.iter().any(|license| name == Path::new(license))
}

/// What the updater stages beside a tarball install's binary, the binary's name and a suffix.
/// Nothing a merge brings is named so, the database's name being lower-case.
pub(super) fn is_staged_update(name: &Path) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix(brand::NAME))
        .is_some_and(|suffix| suffix.starts_with('.'))
}

/// The main file last, so the database never opens under a name its `-wal` doesn't share. A
/// failure puts the set back, and halts the boot where it can't.
fn rename_database(old: &Path, new_db: &Path) -> Result<(), Stop> {
    let pairs = DATABASE_SIDECARS
        .into_iter()
        .chain([""])
        .map(|suffix| (with_suffix(&old_database(old), suffix), with_suffix(new_db, suffix)));

    let mut renamed: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (from, to) in pairs {
        match rename_if_present(&from, &to) {
            Ok(true) => renamed.push((from, to)),
            Ok(false) => {}
            Err(error) => {
                for (from, to) in renamed.iter().rev() {
                    std::fs::rename(to, from).map_err(Stop::Halt)?;
                }
                return Err(Stop::Defer(error));
            }
        }
    }
    Ok(())
}

/// Each backup under the new scheme in `backups/`, its version parsed out of the old name rather
/// than its prefix trusted: the live database's name begins the loose scheme's.
fn rename_backups(old: &Path, backups: &Path) -> io::Result<()> {
    for name in names_in(old)? {
        if let Some(version) = loose_backup_version(&name) {
            std::fs::create_dir_all(backups)?;
            adopt(&old.join(&name), &backups.join(backup_name(version)))?;
        }
    }
    for name in names_in(backups)? {
        let path = backups.join(&name);
        if let Some(version) = backup_version(&name) {
            adopt(&path, &backups.join(backup_name(version)))?;
        } else if name.strip_suffix(BACKUP_TMP_SUFFIX).and_then(backup_version).is_some() {
            // A copy cut short, which the new scheme's retention would never recognise.
            std::fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// Drops `from` where `to` already holds that version, as retention keeps one copy of each.
fn adopt(from: &Path, to: &Path) -> io::Result<()> {
    if std::fs::exists(to)? { std::fs::remove_file(from) } else { std::fs::rename(from, to) }
}

/// Best effort, a log being no one's data: one that won't move keeps its old name, reported.
fn rename_logs(logs: &Path, warnings: &mut Vec<String>) {
    let names = match names_in(logs) {
        Ok(names) => names,
        Err(e) => {
            warnings.push(format!("could not list {}: {}", logs.display(), describe(&e)));
            return;
        }
    };
    for name in names {
        let Some(rest) = name.strip_prefix(OLD_LOG_PREFIX) else {
            continue;
        };
        let from = logs.join(&name);
        let to = logs.join(format!("{}_r{rest}", brand::SLUG));
        if let Err(e) = rename_if_present(&from, &to) {
            warnings.push(format!("kept {} under its old name: {}", from.display(), describe(&e)));
        }
    }
}

/// The binary takes the new name, or goes where an install in the new folder has its own, as the
/// licence files do.
fn clear_tarball_install(old: &Path, new: &Path) -> io::Result<()> {
    for name in OLD_STAGED {
        remove_if_present(&old.join(name))?;
    }
    let binary = old.join(OLD_BINARY);
    let renamed = old.join(brand::NAME);
    if std::fs::exists(new.join(brand::NAME))? {
        // Either name: a run cut short before the folder moved may have renamed it.
        remove_if_present(&binary)?;
        remove_if_present(&renamed)?;
    } else {
        rename_if_present(&binary, &renamed)?;
    }
    for name in LICENSE_FILES {
        if std::fs::exists(new.join(name))? {
            remove_if_present(&old.join(name))?;
        }
    }
    Ok(())
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    let removed =
        if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    match removed {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// The UTF-8 names in `dir`, none where it doesn't exist. Every old name is ASCII, so the rest
/// aren't ours.
fn names_in(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut names = Vec::new();
    for entry in entries {
        if let Ok(name) = entry?.file_name().into_string() {
            names.push(name);
        }
    }
    Ok(names)
}

/// The sidecar suffix of a database file's old name, `""` for the main file.
fn database_suffix(name: &str) -> Option<&str> {
    let suffix = name.strip_prefix(OLD_DATABASE)?;
    (suffix.is_empty() || DATABASE_SIDECARS.contains(&suffix)).then_some(suffix)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn backup_version(name: &str) -> Option<i64> {
    name.strip_prefix(OLD_BACKUP_PREFIX)?.strip_suffix(BACKUP_SUFFIX)?.parse().ok()
}

fn loose_backup_version(name: &str) -> Option<i64> {
    if name == OLD_INITIAL_BACKUP {
        // No migration applied yet, the empty schema retention retires first.
        return Some(0);
    }
    name.strip_prefix(OLD_LOOSE_BACKUP_PREFIX)?.parse().ok()
}

fn backup_name(version: i64) -> String {
    format!("{}-v{version}{BACKUP_SUFFIX}", brand::SLUG)
}

#[cfg(test)]
#[path = "../tests/legacy_move_inside_tests.rs"]
mod tests;
