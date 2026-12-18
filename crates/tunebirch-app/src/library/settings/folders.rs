//! The library's source folders: add, remove, list and watch. Scanning one is `library::scan`'s.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::library::scan;
use crate::services;
use crate::state::AppState;
use crate::tasks::{self, TaskSpawner};
use tunebirch_core::entities::folder;
use tunebirch_core::error::{AppError, describe};
use tunebirch_store::database::{DbPool, queries};
use tunebirch_store::media::ingest::watcher::FolderWatcher;

/// Refuses a new folder path that isn't a directory, or is already in the library or inside a
/// folder that is, and answers it canonicalized. A path *around* existing folders is accepted: the
/// first scan of it that completes absorbs them.
fn validate_folder_path(
    new_path: &Path,
    existing_folders: &[folder::Folder],
) -> Result<PathBuf, AppError> {
    if !new_path.exists() {
        return Err(AppError::validation_msg(format!(
            "Path does not exist: {}",
            new_path.display()
        )));
    }
    if !new_path.is_dir() {
        return Err(AppError::validation_msg(format!(
            "Path is not a directory: {}",
            new_path.display()
        )));
    }

    let canonical_new = tunebirch_core::utils::canonicalize_path(new_path)
        .map_err(|e| AppError::io(format!("Cannot resolve path {}", new_path.display()), e))?;

    for folder in existing_folders {
        let existing_path = Path::new(&folder.path);
        let Ok(canonical_existing) = tunebirch_core::utils::canonicalize_path(existing_path) else {
            continue;
        };

        if canonical_new == canonical_existing {
            return Err(AppError::validation_msg(format!(
                "This folder is already in your library: {}",
                folder.path
            )));
        }

        if canonical_new.starts_with(&canonical_existing) {
            return Err(AppError::validation_msg(format!(
                "This folder is already covered by: {}",
                folder.path
            )));
        }
    }

    Ok(canonical_new)
}

/// A folder inside another, which the outer one takes over once a scan of it completes.
pub(crate) struct NestedFolder {
    pub id: i64,
    pub path: PathBuf,
    /// A library folder, whose own scan reads its files. The folder an import filed loose tracks
    /// under is scanned by nothing, so the one around it reads that directory itself.
    pub is_enabled: bool,
}

/// The folders whose directory sits inside `outer`, compared canonically as validation compares,
/// so a row spelled through a symlink still counts and one whose directory has gone never does.
/// `outer` is canonical, as an added folder's row is stored.
pub(crate) fn folders_inside(outer: &Path, folders: &[folder::Folder]) -> Vec<NestedFolder> {
    folders
        .iter()
        .filter_map(|folder| {
            let path = tunebirch_core::utils::canonicalize_path(&folder.path).ok()?;
            (path != outer && path.starts_with(outer)).then_some(NestedFolder {
                id: folder.id,
                path,
                is_enabled: folder.is_enabled,
            })
        })
        .collect()
}

/// A folder just added to the library.
pub enum AddedFolder {
    New(folder::Folder),
    /// The directory a file opened from outside the library was filed under, with its tracks.
    TookOver(folder::Folder),
}

impl AddedFolder {
    pub fn id(&self) -> i64 {
        match self {
            Self::New(folder) | Self::TookOver(folder) => folder.id,
        }
    }

    /// What cancelling its first scan does: a new folder goes, while one taken over keeps the
    /// tracks it held before the add.
    pub fn on_stop(&self) -> scan::OnStop {
        match self {
            Self::New(_) => scan::OnStop::Withdraw,
            Self::TookOver(_) => scan::OnStop::Keep,
        }
    }
}

pub async fn add_folder(state: &AppState, path: String) -> Result<AddedFolder, AppError> {
    let added = insert_validated(&state.db, &path).await?;
    // The scan's own bump waits for its last commit, and the row belongs on screen now.
    state.library_changed.bump();
    retarget_watcher(state);
    Ok(added)
}

/// Deletes nothing, even around folders already in the library: they keep their tracks until its
/// first completed scan absorbs them, so cancelling that scan leaves them as they were. Only the
/// library's folders can refuse a path, an outside one at it being taken over.
async fn insert_validated(db: &DbPool, path: &str) -> Result<AddedFolder, AppError> {
    let folders = queries::folder::get_all_folders(db).await?;
    let (library, outside): (Vec<folder::Folder>, Vec<folder::Folder>) =
        folders.into_iter().partition(|f| f.is_enabled);
    let canonical = validate_folder_path(Path::new(path), &library)?;
    let canonical_str = canonical.to_string_lossy();
    if let Some(id) = folder_at(&canonical, &outside) {
        let folder = queries::folder::take_over_folder(db, id, &canonical_str).await?;
        return Ok(AddedFolder::TookOver(folder));
    }
    let folder = queries::folder::insert_folder(db, &canonical_str, true).await?;
    Ok(AddedFolder::New(folder))
}

/// The folder among `folders` whose directory is `canonical`, one stored in that spelling first.
fn folder_at(canonical: &Path, folders: &[folder::Folder]) -> Option<i64> {
    let same_spelling = folders.iter().find(|f| Path::new(&f.path) == canonical);
    let found = same_spelling.or_else(|| {
        folders.iter().find(|f| {
            tunebirch_core::utils::canonicalize_path(&f.path).is_ok_and(|path| path == canonical)
        })
    });
    found.map(|f| f.id)
}

pub async fn remove_folder(state: &AppState, id: i64) -> Result<(), AppError> {
    // Read ahead of the delete: the covers it releases are the ones named here and not after it.
    let referenced_before = queries::artwork::referenced_filenames(&state.db).await?;
    queries::folder::delete_folder(&state.db, id).await?;
    state.library_changed.bump();
    tasks::artwork_sweep::retire_released(
        &TaskSpawner::from_state(state),
        state,
        referenced_before,
    );
    retarget_watcher(state);
    Ok(())
}

/// The library's folders. A file opened from outside them is filed under a disabled folder, which
/// nothing scans or lists.
pub async fn get_folders(db: &DbPool) -> Result<Vec<folder::Folder>, AppError> {
    let mut folders = queries::folder::get_all_folders(db).await?;
    folders.retain(|f| f.is_enabled);
    Ok(folders)
}

/// The platform's own Music folder, when adding it wouldn't be refused, for the welcome card to
/// offer in one click.
pub async fn suggested_music_folder(db: &DbPool) -> Result<Option<PathBuf>, AppError> {
    let Some(music_dir) = dirs::audio_dir() else {
        return Ok(None);
    };
    let library = get_folders(db).await?;
    let addable = validate_folder_path(&music_dir, &library).is_ok();
    Ok(addable.then_some(music_dir))
}

pub async fn toggle_folder_watching(state: &AppState, enabled: bool) -> Result<(), AppError> {
    if enabled {
        start_watcher(state).await?;
        scan::reconcile_watched_folders(state);
    } else {
        with_watcher(state, FolderWatcher::stop).await?;
    }
    Ok(())
}

/// Starts the watcher over every enabled folder, replacing whatever it watched before.
pub(crate) async fn start_watcher(state: &AppState) -> Result<(), AppError> {
    let paths = watch_roots(&state.db).await?;
    with_watcher(state, move |watcher| watcher.start(&paths)).await?
}

/// Points a running watcher at the folder list as it now stands, so a folder added in Settings
/// is watched from now rather than from the next launch. A failure costs only that, so it is
/// logged rather than failing the add or remove it follows.
///
/// In the background, so neither a new scan's bar nor a cancelled import's "Stopping" waits for
/// it: on Windows a new root's watch opens every file under it for its ID, holding the lock the
/// next retarget needs. Untracked, as quit has nothing to wait for here.
fn retarget_watcher(state: &AppState) {
    let task_state = state.clone();
    state.runtime.spawn(async move {
        let retarget = async {
            let paths = watch_roots(&task_state.db).await?;
            with_watcher(&task_state, move |watcher| watcher.retarget(&paths)).await
        };
        if let Err(e) = retarget.await {
            log::warn!("Folder watcher didn't follow the folder list: {}", describe(&e));
        }
    });
}

/// The enabled folders, less any inside another. A folder awaiting absorption is already under its
/// parent's recursive watch, and unwatching it later would take the parent's watches with it.
async fn watch_roots(db: &DbPool) -> Result<Vec<PathBuf>, AppError> {
    let folders = queries::folder::get_all_folders(db).await?;
    let enabled: Vec<PathBuf> =
        folders.iter().filter(|f| f.is_enabled).map(|f| PathBuf::from(&f.path)).collect();
    let is_nested =
        |path: &PathBuf| enabled.iter().any(|other| other != path && path.starts_with(other));
    Ok(enabled.iter().filter(|path| !is_nested(path)).cloned().collect())
}

/// Runs `op` against the watcher on the blocking pool: registering a recursive watch walks the
/// whole tree under the lock.
async fn with_watcher<R: Send + 'static>(
    state: &AppState,
    op: impl FnOnce(&mut FolderWatcher) -> R + Send + 'static,
) -> Result<R, AppError> {
    let watcher = Arc::clone(&state.watcher);
    tokio::task::spawn_blocking(move || op(&mut watcher.lock()))
        .await
        .map_err(|e| AppError::watcher("Folder watcher task failed", e))
}

/// Persisted first, so a failed `start()` still leaves the user's intent on disk for
/// `tasks::resume_watching::run` to retry next launch.
pub async fn set_folder_watching_enabled(state: &AppState, enabled: bool) -> Result<(), AppError> {
    services::settings::mutate_settings(&state.paths, move |s| {
        s.library.folder_watching_enabled = enabled;
    })?;
    toggle_folder_watching(state, enabled).await
}

#[cfg(test)]
#[path = "tests/folders_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/folders_writer_tests.rs"]
mod writer_tests;
