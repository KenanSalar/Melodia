//! The final install step: an atomic in-place swap for a per-user install, or an elevated
//! package-manager or MSI install.
//!
//! A rename across filesystems fails with `EXDEV`, so the swap stages beside its target rather
//! than under `$TEMP` (`swap_tests::same_dir_swap_succeeds`).

use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

use tunebirch_core::error::{AppError, AppResult};

#[cfg(target_os = "linux")]
use tunebirch_platform::services::platform::install_kind::linux_pkg;
use tunebirch_platform::services::platform::install_kind::linux_pkg::LinuxPackageFormat;

use super::InstallOutcome;

/// Hands the staged package to dnf or apt under `pkexec`. Every failure keeps the staged file for
/// a retry without re-download, the verified bytes not being the problem;
/// [`super::staging::prune_stale_staging`] reaps it. No `.old` and no smoke test here, so a broken
/// upgrade surfaces at the next launch and recovers through the package manager's journal.
#[cfg(target_os = "linux")]
pub(super) fn install_via_package_manager(
    format: LinuxPackageFormat,
    staged: &Path,
) -> AppResult<InstallOutcome> {
    // The polkit policy registers this path, so the prompt names the app's update rather than a
    // command line. A development build has none and runs the package manager directly.
    const HELPER: &str = concat!("/usr/libexec/", tunebirch_core::brand_slug!(), "-update-helper");
    let use_helper = std::path::Path::new(HELPER).is_file();

    let program = linux_pkg::resolve_install_program(format).ok_or_else(|| {
        AppError::updater_msg(format!(
            "no supported package manager found for {format:?} install \
             (looked for dnf5/dnf for RPM, apt/apt-get for DEB on $PATH)"
        ))
    })?;

    let mut cmd = std::process::Command::new("pkexec");
    if use_helper {
        let format_arg = match format {
            LinuxPackageFormat::Rpm => "rpm",
            LinuxPackageFormat::Deb => "deb",
        };
        log::info!(
            "updater: elevating package install via pkexec {HELPER} {format_arg} {}",
            staged.display()
        );
        cmd.arg(HELPER).arg(format_arg).arg(staged);
    } else {
        log::info!(
            "updater: elevating package install via pkexec ({program} install -y {}); \
             {HELPER} not installed — falling back to direct invocation",
            staged.display()
        );
        // No `--`: dnf5 rejects one after `install`, and an absolute `staged` can't read as a flag.
        cmd.arg(program).arg("install").arg("-y").arg(staged);
    }

    let output = cmd.output();

    let output = match output {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(AppError::updater_msg(concat!(
                "polkit (pkexec) is not installed; install polkit or run `dnf update ",
                tunebirch_core::brand_slug!(),
                "` / `apt install ./",
                tunebirch_core::brand_slug!(),
                ".deb` manually",
            )));
        }
        Err(e) => return Err(AppError::updater("failed to spawn pkexec", e)),
    };

    if !output.status.success() {
        let outcome = pkexec_failure(
            &format!("{program} install"),
            output.status.code().unwrap_or(-1),
            &output.stderr,
        );
        log::info!(
            "updater: keeping verified staged file at {} for retry-without-redownload \
             (auto-reaped after 7d)",
            staged.display()
        );
        return outcome;
    }

    let _ = std::fs::remove_file(staged);
    Ok(InstallOutcome::Installed)
}

#[cfg(not(target_os = "linux"))]
pub(super) fn install_via_package_manager(
    _format: LinuxPackageFormat,
    _staged: &Path,
) -> AppResult<InstallOutcome> {
    // Unreachable: `resolve_install_method` picks `LinuxPackage` only on Linux.
    Err(AppError::updater_msg("package-manager install is only supported on Linux"))
}

/// The public property `wix/main.wxs` gates its post-install relaunch on, Restart Manager being
/// unable to reopen the app it closed.
#[cfg(target_os = "windows")]
const RELAUNCH_PROPERTY: &str = "TUNEBIRCH_RELAUNCH=1";

/// [`install_via_package_manager`]'s Windows twin, elevated by the per-machine MSI's UAC prompt.
///
/// **Normally this never returns**: Restart Manager closes the app partway through and the MSI
/// reopens the new build, so the child is deliberately not `kill_on_drop`.
///
/// `/qb!` has no cancel button, since cancelling mid-write with Restart Manager in play can leave
/// the install half-done. Every exit keeps the staged file and its verbose log for a retry; the
/// staging pruner reaps both.
#[cfg(target_os = "windows")]
pub(super) async fn install_via_msiexec(staged: &Path) -> AppResult<InstallOutcome> {
    let log = super::staging::with_suffix(staged, ".log");

    log::info!("updater: launching msiexec /i {} /qb! {RELAUNCH_PROPERTY}", staged.display());
    let mut child = tokio::process::Command::new("msiexec")
        .arg("/i")
        .arg(staged)
        .args(["/qb!", RELAUNCH_PROPERTY, "/l*v"])
        .arg(&log)
        .spawn()
        .map_err(|e| AppError::updater("failed to spawn msiexec (Windows Installer)", e))?;

    let _running = super::InstallerRunning::raise();
    let status = child.wait().await.map_err(|e| AppError::updater("waiting on msiexec", e))?;
    let outcome = status.code().and_then(|code| u32::try_from(code).ok()).and_then(msiexec_outcome);
    let Some(outcome) = outcome else {
        log::warn!("updater: msiexec exited with {status}; its log is {}", log.display());
        return Err(AppError::updater_msg(format!("Windows Installer exited with {status}")));
    };
    if outcome == InstallOutcome::Cancelled {
        log::info!("updater: msiexec cancelled; keeping {} for a retry", staged.display());
    } else if !status.success() {
        log::info!(
            "updater: msiexec exited with {status}, a success pending a Windows restart; its log \
             is {}",
            log.display()
        );
    }
    Ok(outcome)
}

/// What msiexec's exit code came to, `None` being a failure. Both reboot codes are success: a file
/// in use is moved aside and the new one put in its place, so restarting the app runs the new
/// build. Only a file locked against that move waits for the Windows restart.
#[cfg(target_os = "windows")]
fn msiexec_outcome(code: u32) -> Option<InstallOutcome> {
    use windows_sys::Win32::Foundation::{
        ERROR_INSTALL_USEREXIT, ERROR_SUCCESS, ERROR_SUCCESS_REBOOT_INITIATED,
        ERROR_SUCCESS_REBOOT_REQUIRED,
    };

    match code {
        ERROR_SUCCESS | ERROR_SUCCESS_REBOOT_REQUIRED | ERROR_SUCCESS_REBOOT_INITIATED => {
            Some(InstallOutcome::Installed)
        }
        ERROR_INSTALL_USEREXIT => Some(InstallOutcome::Cancelled),
        _ => None,
    }
}

#[cfg(not(target_os = "windows"))]
pub(super) fn install_via_msiexec(_staged: &Path) -> std::future::Ready<AppResult<InstallOutcome>> {
    // Unreachable: `resolve_install_method` picks `WindowsMsi` only on Windows.
    std::future::ready(Err(AppError::updater_msg("msiexec install is only supported on Windows")))
}

/// Gives `staged` the live binary's permissions, flushed with its bytes: a download is created
/// without the execute bit, so the smoke test couldn't spawn what the swap puts in place.
pub(super) fn inherit_target_mode(target: &Path, staged: &Path) -> AppResult<()> {
    let permissions = std::fs::metadata(target)?.permissions();
    let file = std::fs::File::open(staged)?;
    file.set_permissions(permissions)?;
    file.sync_all()?;
    Ok(())
}

/// Swaps the verified `staged` file in over the live binary at `target`, renaming over the running
/// file, whose open fd stays valid.
#[cfg(target_os = "linux")]
pub(super) fn swap_in_place(target: &Path, staged: &Path) -> AppResult<()> {
    // Two renames, so a `.old` survives for `verify_swapped_binary`'s rollback.
    let old = old_path(target);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(target, &old)?;

    // Put `.old` back so the path isn't left empty, reporting the original error either way.
    if let Err(e) = std::fs::rename(staged, target) {
        if let Err(restore_err) = std::fs::rename(&old, target) {
            log::warn!(
                "updater: linux swap rollback failed after staged→target rename failed: \
                 {} (original error: {}); user may need to manually rename \
                 {} → {}",
                tunebirch_core::error::describe(&restore_err),
                tunebirch_core::error::describe(&e),
                old.display(),
                target.display()
            );
        }
        tunebirch_core::utils::atomic_file::sync_parent(target);
        return Err(AppError::from(e));
    }
    // `staged` sits beside `target`, so one flush covers both renames.
    tunebirch_core::utils::atomic_file::sync_parent(target);

    // `.old` stays for the smoke test's rollback; the new binary's first boot reaps it.
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub(super) fn swap_in_place(_target: &Path, _staged: &Path) -> AppResult<()> {
    // Unreachable: every key off Linux is an MSI's, and an unpackaged host stops at
    // `NoAssetForTarget`.
    Err(AppError::updater_msg("an in-place swap is only supported on Linux"))
}

/// pkexec's exit when the user dismissed the authentication dialog, per pkexec(1). Only an agent
/// that reports the dismissal produces it: GNOME Shell's does, while Plasma's completes the request
/// unauthenticated, which pkexec reports as [`PKEXEC_REFUSED`].
#[cfg(target_os = "linux")]
const PKEXEC_DISMISSED: i32 = 126;

/// pkexec's catch-all for every other refusal: not authorized, a failed or cancelled prompt, no
/// agent, a D-Bus error. It doesn't say which, so stderr goes through verbatim.
#[cfg(target_os = "linux")]
const PKEXEC_REFUSED: i32 = 127;

/// What a non-zero exit from `pkexec <command>` came to. Any code but pkexec's own two is
/// `command`'s, and one of `command`'s landing on those two can't be told apart from them.
#[cfg(target_os = "linux")]
fn pkexec_failure(command: &str, code: i32, stderr: &[u8]) -> AppResult<InstallOutcome> {
    if code == PKEXEC_DISMISSED {
        log::info!("updater: {command} cancelled at the polkit prompt");
        return Ok(InstallOutcome::Cancelled);
    }
    let stderr = String::from_utf8_lossy(stderr);
    let reason = match code {
        PKEXEC_REFUSED => format!(
            "authorization was refused (the prompt was cancelled or failed, or no polkit agent \
             is running): {}",
            stderr.trim()
        ),
        other => format!("{command} exited {other}: {}", stderr.trim()),
    };
    Err(AppError::updater_msg(format!("update install requires admin privileges and {reason}")))
}

/// `<target>.old`, the rollback copy the swap keeps. `pub(crate)` so the startup reaper
/// (`updater::install_target_old`) derives the same name.
#[cfg(target_os = "linux")]
pub(crate) fn old_path(target: &Path) -> PathBuf {
    super::staging::with_suffix(target, ".old")
}

#[cfg(all(test, target_os = "linux"))]
#[path = "../tests/swap_tests.rs"]
mod tests;
