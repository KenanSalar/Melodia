use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone)]
pub struct Paths {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub settings_path: PathBuf,
    /// The equalizer's curve and every device's headphone correction, apart from the switches
    /// `settings.json` keeps.
    pub eq_path: PathBuf,
    pub view_state_path: PathBuf,
    pub queue_path: PathBuf,
    pub search_history_path: PathBuf,
    pub scrobble_credentials_path: PathBuf,
    pub scrobble_queue_path: PathBuf,
    /// `AutoEq`'s list as last fetched, read only while the headphone picker is open.
    pub autoeq_list_path: PathBuf,
    /// The list's `ETag` and when it was last checked.
    pub autoeq_list_meta_path: PathBuf,
    pub artwork_dir: PathBuf,
    pub artists_dir: PathBuf,
    /// Apart from [`Self::artwork_dir`], whose contents a re-scan rebuilds: a logo came off a
    /// third-party host and can't be.
    pub radio_logos_dir: PathBuf,
    /// Fetched sheets and no-answer markers. A directory rather than a table, so the filesystem is
    /// the whole index and the sweep needs no reference set.
    pub lyrics_dir: PathBuf,
    /// Its own directory, so the retention sweep runs away from the live database's sidecars.
    pub backups_dir: PathBuf,
    /// Logs and crash reports together, so "Open log folder" shows a reporter everything; each
    /// sweep is gated on its own naming scheme.
    pub logs_dir: PathBuf,
}

const DATA_DIR_NAME: &str = crate::brand::NAME;

/// A dev build's own root: a migration is irreversible, so a branch-local one would leave the
/// installed app unable to open its database.
const DEV_DATA_DIR_NAME: &str = concat!(crate::brand_name!(), "-dev");

/// Overrides the choice. Made absolute and component-collected because `single_instance` hashes
/// the root as spelled, and two spellings of one directory are two writers on one database; `..`
/// and symlinks survive, `canonicalize` not being worth the disk touch.
pub const DATA_DIR_ENV: &str = "TUNEBIRCH_DATA_DIR";

impl Paths {
    /// The root the app owns: [`DATA_DIR_ENV`]'s when set, else the build's own under the user's
    /// data directory. Nothing is created, so a caller can still move a folder into place first.
    pub fn data_root() -> AppResult<PathBuf> {
        Self::data_root_for(crate::utils::exe::is_dev_build())
    }

    /// The root [`DATA_DIR_ENV`] names, if it names one.
    pub fn data_root_override() -> AppResult<Option<PathBuf>> {
        std::env::var_os(DATA_DIR_ENV)
            .filter(|root| !root.is_empty())
            .map(|root| -> AppResult<PathBuf> {
                Ok(std::path::absolute(root)?.components().collect())
            })
            .transpose()
    }

    /// The half a test drives, [`is_dev_build`](crate::utils::exe::is_dev_build) being pinned to
    /// `true` in a test binary. The environment read stays inside, so a test still proves
    /// [`DATA_DIR_ENV`] is the variable consulted.
    fn data_root_for(is_dev: bool) -> AppResult<PathBuf> {
        if let Some(root) = Self::data_root_override()? {
            return Ok(root);
        }
        let name = if is_dev { DEV_DATA_DIR_NAME } else { DATA_DIR_NAME };
        Ok(dirs::data_dir()
            .ok_or_else(|| AppError::settings_msg("could not resolve user data directory"))?
            .join(name))
    }

    /// Touches no disk, so a test can root the tree in a `TempDir` rather than steer
    /// `XDG_DATA_HOME`, a process-global mutation.
    #[must_use]
    pub fn rooted_at(data_dir: PathBuf) -> Self {
        Self {
            db_path: data_dir.join(concat!(crate::brand_slug!(), ".db")),
            settings_path: data_dir.join("settings.json"),
            eq_path: data_dir.join("eq.json"),
            view_state_path: data_dir.join("views.json"),
            queue_path: data_dir.join("queue.json"),
            search_history_path: data_dir.join("search_history.json"),
            scrobble_credentials_path: data_dir.join("scrobble_credentials.json"),
            scrobble_queue_path: data_dir.join("scrobble_queue.json"),
            autoeq_list_path: data_dir.join("autoeq_list.md"),
            autoeq_list_meta_path: data_dir.join("autoeq_list.json"),
            artwork_dir: data_dir.join("artwork"),
            artists_dir: data_dir.join("artists"),
            radio_logos_dir: data_dir.join("radio-logos"),
            lyrics_dir: data_dir.join("lyrics"),
            backups_dir: data_dir.join("backups"),
            logs_dir: data_dir.join("logs"),
            data_dir,
        }
    }

    /// Creates the data directory and every subdirectory under it.
    pub fn create_dirs(&self) -> AppResult<()> {
        for dir in [
            &self.data_dir,
            &self.artwork_dir,
            &self.artists_dir,
            &self.radio_logos_dir,
            &self.lyrics_dir,
            &self.backups_dir,
            &self.logs_dir,
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// The file an artwork column's value names, in native separators: Windows' media flyout loads
    /// its cover through an API that refuses a `/`. An absolute value comes back as it is.
    #[must_use]
    pub fn artwork_file(&self, stored: impl AsRef<Path>) -> PathBuf {
        self.data_dir.join(stored).components().collect()
    }
}

/// What an artwork column stores for `file`, a file in one of the stores: the store's folder and
/// the file's name, `/`-joined on every platform, so the row outlives a move of the data root.
/// [`Paths::rooted_at`] keeps every store directly under the root, which is what lets
/// [`Paths::artwork_file`] join it back.
#[must_use]
pub fn stored_artwork_path(file: &Path) -> String {
    match (file.parent().and_then(Path::file_name), file.file_name()) {
        (Some(store), Some(name)) => {
            format!("{}/{}", store.to_string_lossy(), name.to_string_lossy())
        }
        _ => file.to_string_lossy().into_owned(),
    }
}

#[cfg(test)]
#[path = "tests/config_tests.rs"]
mod tests;
