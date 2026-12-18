//! The sequencing promise this module exists to keep: verification completes before anything
//! renames onto the live binary, and a failure takes both staged files with it.
//!
//! Only the refusing path is driven, and it is the one worth driving. A passing verify needs a
//! signature from the release key, which is the seam `github_tests.rs` argues against adding —
//! and the failure is where the promise actually has teeth, since a success leaves nothing to
//! clean up and nothing to protect.

use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;

use tempfile::tempdir;
use tunebirch_testkit::http::{TestResponse, TestServer};

use super::staging::{
    InstallMethod, resolve_install_method, sidecar_meta_path, staged_archive_path,
};
use super::{download_and_install_to, old_path};
use crate::services::updater::FailureKind;
use crate::services::updater::manifest::PlatformAsset;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ARTIFACT: &[u8] = b"NEW BINARY BYTES";
const LIVE: &[u8] = b"v0.2.0 LIVE BINARY";

/// Well-formed minisign output over other bytes entirely, so verification reaches the signature
/// check and fails there rather than earlier on a parse.
const WRONG_SIGNATURE: &str = include_str!("fixtures/test-data.minisig");

/// Every artifact this suite serves is refused, so the install never runs and the target is only
/// ever read. That is the assertion, not an accident of the fixture.
#[tokio::test]
async fn a_signature_that_does_not_verify_leaves_the_live_binary_untouched() -> TestResult {
    assert_eq!(
        resolve_install_method(),
        InstallMethod::Tarball,
        "test setup: a cargo-built binary is owned by no package, so the tarball is the path here"
    );

    let server = TestServer::start(|_| TestResponse::ok(ARTIFACT))?;
    let dir = tempdir()?;
    let target = dir.path().join("Tunebirch");
    std::fs::write(&target, LIVE)?;

    let asset = PlatformAsset {
        url: format!("{}/tunebirch-0.3.0-x86_64-linux.tar.gz", server.base_url()),
        signature: WRONG_SIGNATURE.to_owned(),
        size: ARTIFACT.len() as u64,
    };

    let outcome =
        download_and_install_to(&reqwest::Client::new(), &asset, "0.3.0", target.clone(), |_| {})
            .await;

    let Err(failure) = outcome else {
        return Err(format!("expected a signature refusal, got {outcome:?}").into());
    };
    assert_eq!(failure.kind, FailureKind::Signature, "{failure:?}");
    let msg = tunebirch_core::error::describe(&failure);
    assert!(msg.contains("signature verification failed"), "{msg}");

    assert_eq!(std::fs::read(&target)?, LIVE, "the live binary must not have been replaced");
    assert!(!old_path(&target).exists(), "and no rollback snapshot should exist to replace it");

    let staged = staged_archive_path(&target);
    assert!(!staged.exists(), "the unverified bytes must be removed");
    assert!(
        !sidecar_meta_path(&staged).exists(),
        "and the sidecar with them, or the next attempt resumes against a fingerprint that \
         vouches for bytes nothing verified"
    );

    assert!(!server.requests().is_empty(), "test setup: the artifact must have been fetched");
    Ok(())
}

/// The download aborts before the verify, so the target is untouched for a second reason. Worth
/// its own case because the cleanup here is the download's, not the install's, and the two have
/// gone out of step before.
#[tokio::test]
async fn an_oversized_response_never_reaches_the_install() -> TestResult {
    let server = TestServer::start(|_| TestResponse::ok(vec![b'x'; 8192]))?;
    let dir = tempdir()?;
    let target = dir.path().join("Tunebirch");
    std::fs::write(&target, LIVE)?;

    let asset = PlatformAsset {
        url: format!("{}/tunebirch-0.3.0-x86_64-linux.tar.gz", server.base_url()),
        signature: WRONG_SIGNATURE.to_owned(),
        size: ARTIFACT.len() as u64,
    };

    let outcome =
        download_and_install_to(&reqwest::Client::new(), &asset, "0.3.0", target.clone(), |_| {})
            .await;

    assert!(outcome.is_err(), "8192 bytes against a declared 16 must abort");
    assert_eq!(std::fs::read(&target)?, LIVE);
    assert!(!staged_archive_path(&target).exists());
    Ok(())
}

/// The refusal has to come before the download: once anything is staged there, another user can
/// rewrite it.
#[tokio::test]
async fn a_target_in_a_shared_sticky_folder_is_refused_before_anything_is_fetched() -> TestResult {
    let server = TestServer::start(|_| TestResponse::ok(ARTIFACT))?;
    let dir = tempdir()?;
    std::fs::set_permissions(dir.path(), Permissions::from_mode(0o1777))?;
    let target = dir.path().join("Tunebirch");
    std::fs::write(&target, LIVE)?;

    let asset = PlatformAsset {
        url: format!("{}/tunebirch-0.3.0-x86_64-linux.tar.gz", server.base_url()),
        signature: WRONG_SIGNATURE.to_owned(),
        size: ARTIFACT.len() as u64,
    };

    let outcome =
        download_and_install_to(&reqwest::Client::new(), &asset, "0.3.0", target.clone(), |_| {})
            .await;

    let Err(failure) = outcome else {
        return Err(format!("expected the folder refusal, got {outcome:?}").into());
    };
    assert!(
        matches!(failure.error, tunebirch_core::error::AppError::Updater { .. }),
        "{failure:?}"
    );
    let fetched: Vec<String> = server.requests().into_iter().map(|request| request.path).collect();
    assert_eq!(fetched, [] as [String; 0], "nothing may be downloaded into a shared folder");
    Ok(())
}
