//! Where a download is staged, and the sidecar that fingerprints a partial one so a `Range:`
//! resume can't glue two releases' bytes together.
//!
//! A swap stages beside its target, keeping the final rename on one filesystem, and a tarball's
//! archive waits there too. The package methods stage in the user cache dir under the asset's own
//! name, which dnf, apt and msiexec dispatch on.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use tunebirch_core::error::{AppError, AppResult};
use tunebirch_platform::services::platform::install_kind::install_target;
use tunebirch_platform::services::platform::install_kind::linux_pkg::LinuxPackageFormat;
use tunebirch_platform::services::platform::install_kind::target::current_target_key;

/// How this install is updated, deciding both where the artifact lands and how it goes in, so an
/// `.rpm` can't be staged by one and swapped in raw by the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallMethod {
    /// A rename over the live binary, keeping a `.old` for rollback.
    AtomicSwap,
    /// The binary unpacked from the signed archive, then swapped in as [`Self::AtomicSwap`] is.
    Tarball,
    /// Elevated `dnf install` / `apt install` of a local package.
    LinuxPackage(LinuxPackageFormat),
    /// `msiexec /i` of the per-machine MSI, which replaces and reopens the running app itself.
    WindowsMsi,
}

impl InstallMethod {
    pub(super) fn stages_beside_target(self) -> bool {
        match self {
            Self::AtomicSwap | Self::Tarball => true,
            Self::LinuxPackage(_) | Self::WindowsMsi => false,
        }
    }
}

pub(crate) fn resolve_install_method() -> InstallMethod {
    install_method_for_key(current_target_key())
}

/// Split from the host lookup so every key named here is reachable from a test: a typo in one
/// falls through to `AtomicSwap` and renames a package or an archive over the live binary.
pub(crate) fn install_method_for_key(key: Option<&str>) -> InstallMethod {
    match key {
        Some("linux-x86_64-rpm" | "linux-aarch64-rpm") => {
            InstallMethod::LinuxPackage(LinuxPackageFormat::Rpm)
        }
        Some("linux-x86_64-deb" | "linux-aarch64-deb") => {
            InstallMethod::LinuxPackage(LinuxPackageFormat::Deb)
        }
        Some("windows-x86_64-msi" | "windows-aarch64-msi") => InstallMethod::WindowsMsi,
        Some("linux-x86_64-tarball" | "linux-aarch64-tarball") => InstallMethod::Tarball,
        // AppImage; an unknown platform stopped earlier, at `NoAssetForTarget`.
        _ => InstallMethod::AtomicSwap,
    }
}

/// The cache-dir path for an `.rpm` or `.deb`, under the asset's own name where the URL has one.
pub(super) fn staged_package_path(
    asset_url: &str,
    format: LinuxPackageFormat,
) -> AppResult<PathBuf> {
    let dir = staging_dir()?;
    let fallback = match format {
        LinuxPackageFormat::Rpm => concat!(tunebirch_core::brand_slug!(), "-update.rpm"),
        LinuxPackageFormat::Deb => concat!(tunebirch_core::brand_slug!(), "-update.deb"),
    };
    let suffix = match format {
        LinuxPackageFormat::Rpm => ".rpm",
        LinuxPackageFormat::Deb => ".deb",
    };
    let name = asset_basename(asset_url)
        .filter(|n| n.ends_with(suffix))
        .unwrap_or_else(|| fallback.to_string());
    Ok(dir.join(name))
}

/// [`staged_package_path`]'s Windows twin. msiexec dispatches on the extension,
/// so a file renamed to `.new` fails with error 1620, "invalid package".
pub(crate) fn staged_msi_path(asset_url: &str) -> AppResult<PathBuf> {
    Ok(staging_dir()?.join(msi_file_name(asset_url)))
}

/// Split from the cache-dir lookup, which a Windows test can't point away from the user's own.
fn msi_file_name(asset_url: &str) -> String {
    asset_basename(asset_url)
        .filter(|n| {
            // Windows filesystems are case-insensitive, so an `.MSI` counts.
            std::path::Path::new(n).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("msi"))
        })
        .unwrap_or_else(|| concat!(tunebirch_core::brand_slug!(), "-update.msi").to_string())
}

/// Reaps the cache dir and the names staged beside the binary at each install attempt and once at
/// boot, so the bytes a failed or cancelled install kept for a retry go once `STAGING_TTL` has
/// passed. Silent: the only observable effect is disk space.
pub async fn prune_stale_staging() {
    let _ = tokio::task::spawn_blocking(|| {
        let Some(cutoff) = std::time::SystemTime::now().checked_sub(STAGING_TTL) else {
            return;
        };
        if let Some(dir) = staging_root() {
            prune_dir(&dir, cutoff);
        }
        if resolve_install_method().stages_beside_target()
            && let Ok(target) = install_target()
        {
            prune_beside(&target, cutoff);
        }
    })
    .await;
}

/// How long a kept artifact waits for a retry: about the week a prompt might sit dismissed.
const STAGING_TTL: std::time::Duration = std::time::Duration::from_hours(7 * 24);

/// Split from the cache-dir lookup so a test can drive the cutoff from both sides.
fn prune_dir(dir: &Path, cutoff: std::time::SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        prune_file(&entry.path(), cutoff);
    }
}

/// By name rather than a walk: the binary's folder holds files that aren't the updater's.
fn prune_beside(target: &Path, cutoff: std::time::SystemTime) {
    for staged in [staged_path(target), staged_archive_path(target)] {
        prune_file(&sidecar_meta_path(&staged), cutoff);
        prune_file(&staged, cutoff);
    }
}

fn prune_file(path: &Path, cutoff: std::time::SystemTime) {
    // A folder or a link under a staged name is nobody's staged artifact.
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.is_file()
        && meta.modified().is_ok_and(|modified| modified < cutoff)
    {
        let _ = std::fs::remove_file(path);
    }
}

/// The URL's last path segment, query and fragment dropped.
fn asset_basename(url: &str) -> Option<String> {
    let no_fragment = url.split_once('#').map_or(url, |(head, _)| head);
    let no_query = no_fragment.split_once('?').map_or(no_fragment, |(head, _)| head);
    let last = no_query.rsplit('/').next()?;
    if last.is_empty() {
        return None;
    }
    Some(last.to_string())
}

/// `<target>.new`, appended so an `.AppImage` keeps its extension.
pub(crate) fn staged_path(target: &Path) -> PathBuf {
    with_suffix(target, ".new")
}

/// `<target>.new.tar.gz`, the archive a tarball install's [`staged_path`] is unpacked from.
pub(crate) fn staged_archive_path(target: &Path) -> PathBuf {
    with_suffix(target, ".new.tar.gz")
}

/// `path` with `suffix` appended to its file name, never replacing an extension.
pub(super) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.file_name().map_or_default(std::ffi::OsStr::to_os_string);
    name.push(suffix);
    path.with_file_name(name)
}

/// Refuses a `target` whose folder is sticky and writable by others, as `/tmp` is: another user
/// can plant the names staged beside it there and rewrite a planted file after its signature
/// check. Without the sticky bit they could replace the binary itself, so refusing guards nothing.
#[cfg(target_os = "linux")]
pub(super) fn refuse_shared_sticky_folder(target: &Path) -> AppResult<()> {
    use std::os::unix::fs::PermissionsExt;

    const STICKY: u32 = 0o1000;
    const WRITABLE_BY_GROUP_OR_OTHERS: u32 = 0o022;

    let folder =
        target.parent().ok_or_else(|| AppError::updater_msg("the install target has no folder"))?;
    let mode = std::fs::metadata(folder)?.permissions().mode();
    if mode & STICKY != 0 && mode & WRITABLE_BY_GROUP_OR_OTHERS != 0 {
        return Err(AppError::updater_msg(format!(
            "{} is in a folder other users can write to, where they could plant the files an \
             update stages; move it to one only you can write to",
            target.display()
        )));
    }
    Ok(())
}

fn staging_root() -> Option<PathBuf> {
    dirs::cache_dir().map(|cache| cache.join(tunebirch_core::brand::NAME).join("update-staging"))
}

fn staging_dir() -> AppResult<PathBuf> {
    let dir = staging_root().ok_or_else(|| {
        AppError::updater_msg("could not resolve user cache dir for update staging")
    })?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// The sidecar beside a staged file, checked before any resume.
///
/// [`StagedMeta::matches`] compares the first three: `version` catches a re-cut release, `size` a
/// re-cut at the same version, `asset_url` a flipped target key. `etag` is not part of the
/// fingerprint but is replayed as `If-Range`, so a resource that changed between attempts comes
/// back whole rather than appended. It is a strong tag or `None`, and correctness doesn't rest on
/// it: the size bound and the signature check catch a bad concatenation regardless.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StagedMeta {
    pub(crate) version: String,
    pub(crate) size: u64,
    pub(crate) asset_url: String,
    #[serde(default)]
    pub(crate) etag: Option<String>,
}

impl StagedMeta {
    pub(crate) fn matches(&self, version: &str, size: u64, asset_url: &str) -> bool {
        self.version == version && self.size == size && self.asset_url == asset_url
    }
}

/// `<staged>.meta.json`, appended so the staged name keeps its own suffix.
pub(crate) fn sidecar_meta_path(staged: &Path) -> PathBuf {
    with_suffix(staged, ".meta.json")
}

/// The sidecar, or `None`, which costs the staged bytes too: unfingerprinted, they can't resume.
pub(crate) fn read_staged_meta(path: &Path) -> Option<StagedMeta> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(crate) fn write_staged_meta(path: &Path, meta: &StagedMeta) -> AppResult<()> {
    let bytes = serde_json::to_vec(meta)
        .map_err(|e| AppError::updater("failed to serialise staging sidecar", e))?;
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Drops both files when `dest` holds bytes their sidecar can't vouch for, so `plan_resume`
/// answers `Fresh`. Hands back a sidecar that survives, for its `ETag`.
pub(crate) fn discard_staging_if_sidecar_mismatches(
    dest: &Path,
    expected_version: &str,
    expected_size: u64,
    expected_url: &str,
) -> Option<StagedMeta> {
    let sidecar = sidecar_meta_path(dest);
    let existing_size = std::fs::metadata(dest).map_or(0, |m| m.len());
    if existing_size == 0 {
        // No bytes, so a sidecar left here would only mislead.
        let _ = std::fs::remove_file(&sidecar);
        return None;
    }
    let meta = read_staged_meta(&sidecar);
    let valid =
        meta.as_ref().is_some_and(|m| m.matches(expected_version, expected_size, expected_url));
    if valid {
        return meta;
    }
    log::info!(
        "updater: discarding staged file at {} — sidecar missing or fingerprint mismatch \
         (a different release was being resumed)",
        dest.display()
    );
    let _ = std::fs::remove_file(dest);
    let _ = std::fs::remove_file(&sidecar);
    None
}

#[cfg(test)]
#[path = "../tests/staging_tests.rs"]
mod tests;
