//! Carries an install made before the rename across: its data folder and the names inside, its
//! socket, and its update cache. The one place that knows the old names; #116 deletes it.
//!
//! **Every step is safe to repeat**, so a move cut short by a crash or a refusal finishes on a
//! later boot. Until it commits, the session runs from the old folder while that folder is whole.

mod commit;
mod inside;

use std::io;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use tunebirch_core::config::{DATA_DIR_ENV, Paths};
use tunebirch_core::error::{AppError, AppResult, describe};
use tunebirch_core::utils::exe::is_dev_build;
use tunebirch_core::utils::redact::redact_home;
use tunebirch_platform::services::platform::launch::Launch;
use tunebirch_platform::services::platform::single_instance::{self, Claim, Instance, Listener};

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
    /// Everything still opens under the names it holds, so a session may run from the old folder.
    Defer(io::Error),
    /// Putting back a half-done step failed, so no session may open either half. The next boot
    /// finishes the step.
    Halt(io::Error),
}

/// Moves the old folder into place, `None` where a running copy has it.
pub fn run(launch: &Launch) -> AppResult<Option<Boot>> {
    let mut warnings = Vec::new();
    if std::env::var_os(OLD_DATA_DIR_ENV).is_some_and(|root| !root.is_empty()) {
        warnings.push(format!("{OLD_DATA_DIR_ENV} is no longer read; {DATA_DIR_ENV} replaces it"));
    }
    let Some((paths, outcome)) = place(launch, &mut warnings)? else {
        return Ok(None);
    };
    // The installed app's own cache, which a dev build leaves to it. Past the claims, so a launch
    // the old app took leaves its cache alone.
    if !is_dev_build() {
        sweep_old_update_cache();
    }
    Ok(Some(Boot { paths, report: Report { outcome, warnings } }))
}

/// Where this session runs, `None` where a running copy has the old folder.
fn place(launch: &Launch, warnings: &mut Vec<String>) -> AppResult<Option<(Paths, Outcome)>> {
    if let Some(root) = Paths::data_root_override()? {
        return Ok(Some((Paths::rooted_at(root), Outcome::Overridden)));
    }
    let new_root = Paths::data_root()?;
    let old_root = new_root.with_file_name(if is_dev_build() { OLD_DEV_NAME } else { OLD_NAME });
    if !std::fs::exists(&old_root)? {
        // The boot that moved the folder may have stopped short of the link.
        #[cfg(target_os = "linux")]
        repoint_command(&old_root, &new_root, warnings);
        return Ok(Some((Paths::rooted_at(new_root), Outcome::NothingToMove)));
    }

    // Both held through the move. A session deferred onto the old folder holds ours there, so a
    // launch goes to it and a respawn waits for it to quit; the old app's keeps a launch of that
    // app from opening the folder mid-move.
    let ours = single_instance::claim(&old_root, launch);
    let ControlFlow::Continue(_ours) = hold(ours, "this app's", warnings) else {
        return Ok(None);
    };
    let old_app = OLD_INSTANCE.claim(&old_root, launch);
    let ControlFlow::Continue(_old_app) = hold(old_app, "the old app's", warnings) else {
        return Ok(None);
    };
    move_folder(old_root, new_root, warnings).map(Some)
}

/// Whether the move may go past `claim`, with the listener to hold meanwhile where it bound one.
/// A copy holding the name without taking the launch still has the folder open, perhaps as an
/// older version than this one's migrations, so this launch leaves the folder to it.
fn hold(
    claim: Claim,
    whose: &str,
    warnings: &mut Vec<String>,
) -> ControlFlow<(), Option<Listener>> {
    match claim {
        Claim::Secondary | Claim::Held(_) => ControlFlow::Break(()),
        Claim::Primary(listener) => ControlFlow::Continue(Some(listener)),
        Claim::Unenforced(e) => {
            warnings.push(format!("{whose} socket on the old folder unclaimed: {}", describe(&e)));
            ControlFlow::Continue(None)
        }
    }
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
        Err(error) => return deferred(old, &new, error),
    }
    let committed = inside::rename_all(&old, &new, warnings)
        .and_then(|()| commit::commit(&old, &new, warnings));
    match committed {
        Ok(()) => {}
        Err(Stop::Defer(error)) => return deferred(old, &new, error),
        Err(Stop::Halt(error)) => return Err(halted(error)),
    }
    #[cfg(target_os = "linux")]
    repoint_command(&old, &new, warnings);
    Ok((Paths::rooted_at(new.clone()), Outcome::Moved { from: old, to: new }))
}

/// This session's paths in the old folder, at whichever name its database holds now. Where a merge
/// cut short has left part of the library in `new`, the boot stops and the next one finishes it.
fn deferred(old: PathBuf, new: &Path, error: io::Error) -> AppResult<(Paths, Outcome)> {
    if commit::merge_begun(new) {
        return Err(halted(error));
    }
    let paths = Paths::rooted_at(old.clone());
    let old_database = inside::old_database(&old);
    let paths = if !paths.db_path.exists() && old_database.exists() {
        Paths { db_path: old_database, ..paths }
    } else {
        paths
    };
    Ok((paths, Outcome::Deferred { from: old, error }))
}

fn halted(error: io::Error) -> AppError {
    AppError::io("could not finish moving the old data folder", error)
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
    let repointed = std::os::unix::fs::symlink(new.join(tunebirch_core::brand::NAME), &staged)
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
