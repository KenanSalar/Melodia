//! A `.desktop` file in the user's autostart folder, which the session starts at login unless a
//! disable mark inside it says otherwise.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use tunebirch_core::error::{AppError, AppResult};
use tunebirch_core::utils::atomic_file;
use tunebirch_core::utils::exe::is_dev_build;

use crate::services::platform::desktop_entry;

pub(super) const SUPPORTED: bool = true;

/// `uninstall-linux.sh` spells it again.
const FILE_NAME: &str = concat!(tunebirch_core::brand_app_id!(), ".desktop");
const DEV_FILE_NAME: &str = concat!(tunebirch_core::brand_app_id!(), ".Devel.desktop");

pub(super) fn is_enabled() -> AppResult<bool> {
    let path = entry_path()?;
    match std::fs::read_to_string(&path) {
        Ok(entry) => Ok(!is_disabled(&entry)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(AppError::io(format!("read {}", path.display()), e)),
    }
}

/// The whole entry is written, which drops a disable mark along with the rest.
pub(super) fn enable(exe: &Path) -> AppResult<()> {
    rewrite(exe)
}

pub(super) fn rewrite(exe: &Path) -> AppResult<()> {
    let entry = desktop_entry::for_login(exe);
    atomic_file::write_if_changed(&entry_path()?, entry.as_bytes())?;
    Ok(())
}

pub(super) fn disable() -> AppResult<()> {
    let path = entry_path()?;
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            Err(AppError::io(format!("remove {}", path.display()), e))
        }
        _ => Ok(()),
    }
}

fn entry_path() -> AppResult<PathBuf> {
    let config = dirs::config_dir().ok_or_else(|| {
        AppError::io_other("could not resolve $XDG_CONFIG_HOME for the login entry")
    })?;
    let name = if is_dev_build() { DEV_FILE_NAME } else { FILE_NAME };
    Ok(config.join("autostart").join(name))
}

/// `Hidden=true` is the autostart spec's off and `X-GNOME-Autostart-enabled=false` GNOME's, each
/// read in `[Desktop Entry]` alone, as the session reads them.
fn is_disabled(entry: &str) -> bool {
    let mut in_main_group = false;
    for line in entry.lines().map(str::trim) {
        if line.starts_with('[') {
            in_main_group = line == "[Desktop Entry]";
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let mark = matches!(
            (key.trim(), value.trim()),
            ("Hidden", "true") | ("X-GNOME-Autostart-enabled", "false")
        );
        if in_main_group && mark {
            return true;
        }
    }
    false
}
