//! Carries an install made before the rename across: its data folder and the names inside, its
//! socket, and its update cache. The one place that knows the old names; #116 deletes it.
//!
//! **Every step is safe to repeat**, so a move cut short by a crash or a refusal finishes on a
//! later boot. Until it commits, the session runs from the old folder.

mod commit;
mod inside;

use std::io;
use std::path::{Path, PathBuf};

use melodia_core::config::{DATA_DIR_ENV, Paths};
use melodia_core::error::{AppError, AppResult, describe};
use melodia_core::utils::exe::is_dev_build;
use melodia_core::utils::redact::redact_home;
use melodia_platform::services::platform::single_instance::{Claim, Instance};

/// The old app's folders, each beside ours under the same parent.
const OLD_NAME: &str = "Melodia";
const OLD_DEV_NAME: &str = "Melodia-dev";

const OLD_INSTANCE: Instance = Instance { slug: "melodia", respawn_env: "MELODIA_RESPAWN" };

/// Reported, never read: a root it named is the user's to carry across.
const OLD_DATA_DIR_ENV: &str = "MELODIA_DATA_DIR";

/// Where this session runs, and what the move did to get there.
pub struct Boot {
    pub paths: Paths,
    pub report: Report,
}

/// What the move did, held until the logger exists.
pub struct Report {
    outcome: Outcome,
    warnings: Vec<String>,
}

enum Outcome {
    /// No old folder: a fresh install, or one moved already.
    NothingToMove,
    /// [`DATA_DIR_ENV`] names the root, so nothing moves.
    Overridden,
    Moved {
        from: PathBuf,
        to: PathBuf,
    },
    /// The new folder already holds `collision`, so the old one stays as it is.
    Refused {
        from: PathBuf,
        collision: PathBuf,
    },
    /// A step failed before the commit, so this session runs from `from` and a later boot retries.
    Deferred {
        from: PathBuf,
        error: io::Error,
    },
}

/// Why a step stopped the move short.
enum Stop {
    /// Everything still opens under the names it holds, so the session runs from the old folder.
    Defer(io::Error),
    /// Putting back a half-done step failed, so no session may open either half. The next boot
    /// finishes the step.
    Halt(io::Error),
}

/// Moves the old folder into place, `None` where a running copy of the old app took the launch.
pub fn run(files: &[PathBuf]) -> AppResult<Option<Boot>> {
    let mut warnings = Vec::new();
    // The installed app's own cache, which a dev build leaves to it.
    if !is_dev_build() {
        sweep_old_update_cache();
    }
    if std::env::var_os(OLD_DATA_DIR_ENV).is_some_and(|root| !root.is_empty()) {
        warnings.push(format!("{OLD_DATA_DIR_ENV} is no longer read; {DATA_DIR_ENV} replaces it"));
    }

    if let Some(root) = Paths::data_root_override()? {
        return Ok(Some(boot(Paths::rooted_at(root), Outcome::Overridden, warnings)));
    }
    let new_root = Paths::data_root()?;
    let old_root = new_root.with_file_name(if is_dev_build() { OLD_DEV_NAME } else { OLD_NAME });
    if !std::fs::exists(&old_root)? {
        return Ok(Some(boot(Paths::rooted_at(new_root), Outcome::NothingToMove, warnings)));
    }

    // Held through the move, so a launch of the old app meanwhile forwards to this one rather than
    // opening the folder mid-move.
    let _old_name = match OLD_INSTANCE.claim(&old_root, files) {
        Claim::Secondary => return Ok(None),
        Claim::Primary(listener) => Some(listener),
        Claim::Unenforced(e) => {
            warnings.push(format!("old app's socket unclaimed: {}", describe(&e)));
            None
        }
    };
    let (paths, outcome) = move_folder(old_root, new_root, &mut warnings)?;
    Ok(Some(boot(paths, outcome, warnings)))
}

fn boot(paths: Paths, outcome: Outcome, warnings: Vec<String>) -> Boot {
    Boot { paths, report: Report { outcome, warnings } }
}

fn move_folder(
    old: PathBuf,
    new: PathBuf,
    warnings: &mut Vec<String>,
) -> AppResult<(Paths, Outcome)> {
    match commit::first_collision(&old, &new) {
        Ok(Some(collision)) => {
            return Ok((Paths::rooted_at(new), Outcome::Refused { from: old, collision }));
        }
        Ok(None) => {}
        Err(error) => return Ok(deferred(old, error)),
    }
    let committed = inside::rename_all(&old, &new, warnings)
        .and_then(|()| commit::commit(&old, &new, warnings));
    match committed {
        Ok(()) => {}
        Err(Stop::Defer(error)) => return Ok(deferred(old, error)),
        Err(Stop::Halt(error)) => {
            return Err(AppError::io("could not finish moving the old data folder", error));
        }
    }
    #[cfg(target_os = "linux")]
    repoint_command(&old, &new, warnings);
    Ok((Paths::rooted_at(new.clone()), Outcome::Moved { from: old, to: new }))
}

/// This session's paths in the old folder, at whichever name its database holds now.
fn deferred(old: PathBuf, error: io::Error) -> (Paths, Outcome) {
    let paths = Paths::rooted_at(old.clone());
    let old_database = inside::old_database(&old);
    let paths = if !paths.db_path.exists() && old_database.exists() {
        Paths { db_path: old_database, ..paths }
    } else {
        paths
    };
    (paths, Outcome::Deferred { from: old, error })
}

/// The old app's update cache, best effort on every boot rather than once: an in-app MSI upgrade
/// starts this build while msiexec is still writing its log there.
fn sweep_old_update_cache() {
    let Some(old_cache) = dirs::cache_dir().map(|cache| cache.join(OLD_NAME)) else {
        return;
    };
    let _ = std::fs::remove_dir_all(old_cache.join("update-staging"));
    // Only once nothing else is left in it.
    let _ = std::fs::remove_dir(old_cache);
}

/// The command a tarball install linked into the old folder, pointed at the binary in the new one.
#[cfg(target_os = "linux")]
fn repoint_command(old: &Path, new: &Path, warnings: &mut Vec<String>) {
    let Some(link) = dirs::home_dir().map(|home| home.join(".local/bin").join(OLD_INSTANCE.slug))
    else {
        return;
    };
    let Ok(target) = std::fs::read_link(&link) else {
        return;
    };
    if target != old.join(inside::OLD_BINARY) {
        return;
    }
    let staged = link.with_file_name(format!(".{}.repoint", OLD_INSTANCE.slug));
    let repointed = std::os::unix::fs::symlink(new.join(melodia_core::brand::NAME), &staged)
        .and_then(|()| std::fs::rename(&staged, &link));
    if let Err(e) = repointed {
        let _ = std::fs::remove_file(&staged);
        warnings.push(format!("could not repoint {}: {}", link.display(), describe(&e)));
    }
}

/// Renames `from` unless an earlier run already did. Never over an existing `to`, which Unix's
/// `rename` would replace without a word.
fn rename_if_present(from: &Path, to: &Path) -> io::Result<bool> {
    if !std::fs::exists(from)? {
        return Ok(false);
    }
    if std::fs::exists(to)? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} is already there", to.display()),
        ));
    }
    std::fs::rename(from, to)?;
    Ok(true)
}

impl Report {
    pub fn log(&self) {
        let shown = |path: &Path| redact_home(&path.to_string_lossy()).into_owned();
        match &self.outcome {
            Outcome::NothingToMove | Outcome::Overridden => {}
            Outcome::Moved { from, to } => {
                log::info!("legacy_move: moved {} to {}", shown(from), shown(to));
            }
            Outcome::Refused { from, collision } => log::warn!(
                "legacy_move: left {} where it is, {} being there already",
                shown(from),
                shown(collision)
            ),
            Outcome::Deferred { from, error } => log::warn!(
                "legacy_move: running from {} until a later boot can move it: {}",
                shown(from),
                describe(error)
            ),
        }
        for warning in &self.warnings {
            log::warn!("legacy_move: {}", redact_home(warning));
        }
    }
}
