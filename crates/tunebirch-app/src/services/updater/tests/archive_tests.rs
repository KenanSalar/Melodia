use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::GzEncoder;
use tar::EntryType;
use tempfile::tempdir;
use tunebirch_core::error::AppError;

use super::{LicenceTexts, unpack};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const BINARY: &[u8] = b"\x7fELF the new build";
const LICENSE: &[u8] = b"the project's own licence";
const GPL: &[u8] = b"GPL-3.0 text";
const MPL: &[u8] = b"MPL-2.0 text";

/// `(path, type, contents)`, as `tar` records each entry.
type Entry<'a> = (&'a str, EntryType, &'a [u8]);

/// The bundle `build-tarball.sh` tars, with the folder entries `tar -c` writes.
const RELEASE_BUNDLE: &[Entry<'static>] = &[
    ("tunebirch/", EntryType::Directory, b""),
    ("tunebirch/Tunebirch", EntryType::Regular, BINARY),
    ("tunebirch/LICENSE", EntryType::Regular, LICENSE),
    ("tunebirch/licenses/", EntryType::Directory, b""),
    ("tunebirch/licenses/GPL-3.0.txt", EntryType::Regular, GPL),
    ("tunebirch/licenses/MPL-2.0.txt", EntryType::Regular, MPL),
    ("tunebirch/tunebirch.svg", EntryType::Regular, b"<svg/>"),
    ("tunebirch/install-linux.sh", EntryType::Regular, b"#!/bin/sh"),
    ("tunebirch/uninstall-linux.sh", EntryType::Regular, b"#!/bin/sh"),
];

fn tar_of(entries: &[Entry<'_>]) -> io::Result<Vec<u8>> {
    let mut builder = tar::Builder::new(Vec::new());
    for &(path, entry_type, contents) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(entry_type);
        header.set_size(contents.len() as u64);
        builder.append_data(&mut header, path, contents)?;
    }
    builder.into_inner()
}

fn gzip_to(path: &Path, tar: &[u8]) -> io::Result<()> {
    let mut encoder = GzEncoder::new(File::create(path)?, Compression::default());
    encoder.write_all(tar)?;
    encoder.finish()?;
    Ok(())
}

fn archive_of(dir: &Path, entries: &[Entry<'_>]) -> io::Result<PathBuf> {
    let archive = dir.join("Tunebirch.new.tar.gz");
    gzip_to(&archive, &tar_of(entries)?)?;
    Ok(archive)
}

#[test]
fn an_update_takes_the_binary_from_the_bundle() -> TestResult {
    let dir = tempdir()?;
    let archive = archive_of(dir.path(), RELEASE_BUNDLE)?;
    let binary = dir.path().join("Tunebirch.new");

    unpack(&archive, &binary)?;

    assert_eq!(std::fs::read(&binary)?, BINARY);
    Ok(())
}

#[test]
fn an_update_takes_exactly_the_bundles_licence_texts() -> TestResult {
    let dir = tempdir()?;
    let archive = archive_of(dir.path(), RELEASE_BUNDLE)?;

    let LicenceTexts(mut texts) = unpack(&archive, &dir.path().join("Tunebirch.new"))?;

    texts.sort();
    let licenses = Path::new("licenses");
    assert_eq!(
        texts,
        [
            (PathBuf::from("LICENSE"), LICENSE.to_vec()),
            (licenses.join("GPL-3.0.txt"), GPL.to_vec()),
            (licenses.join("MPL-2.0.txt"), MPL.to_vec()),
        ]
    );
    Ok(())
}

/// Each row is an entry under the binary's name that isn't the regular file one folder down where
/// the bundle puts it.
#[test]
fn an_archive_without_a_binary_where_the_bundle_puts_it_is_refused() -> TestResult {
    let misplaced: [Entry<'_>; 4] = [
        ("Tunebirch", EntryType::Regular, BINARY),
        ("tunebirch/bin/Tunebirch", EntryType::Regular, BINARY),
        ("tunebirch/Tunebirch", EntryType::Directory, b""),
        ("tunebirch/Tunebirch", EntryType::Symlink, b""),
    ];
    for entry in misplaced {
        let dir = tempdir()?;
        let archive = archive_of(dir.path(), &[entry])?;

        let outcome = unpack(&archive, &dir.path().join("Tunebirch.new"));

        let (path, entry_type, _) = entry;
        assert!(
            matches!(outcome, Err(AppError::Updater { .. })),
            "{path} as {entry_type:?} was taken for the binary"
        );
    }
    Ok(())
}

/// The cut lands after the binary is written, so only the cleanup keeps a `.new` from waiting
/// beside the live binary until the expiry reaps it.
#[test]
fn a_failed_unpack_leaves_no_binary_behind() -> TestResult {
    let dir = tempdir()?;
    let long_licence = [b'L'; 4096];
    let mut tar = tar_of(&[
        ("tunebirch/Tunebirch", EntryType::Regular, BINARY),
        ("tunebirch/LICENSE", EntryType::Regular, &long_licence),
    ])?;
    // The licence is most of the archive, so half way is inside it.
    tar.truncate(tar.len() / 2);
    let archive = dir.path().join("Tunebirch.new.tar.gz");
    gzip_to(&archive, &tar)?;
    let binary = dir.path().join("Tunebirch.new");

    let outcome = unpack(&archive, &binary);

    let Err(AppError::Io(_)) = outcome else {
        return Err("test setup: the truncated archive must fail the unpack".into());
    };
    assert!(!binary.exists(), "the half-finished unpack's binary must be removed");
    Ok(())
}

#[test]
fn the_licence_texts_land_under_the_install_folder() -> TestResult {
    let install = tempdir()?;
    std::fs::write(install.path().join("LICENSE"), b"an older release's text")?;
    let licenses = Path::new("licenses");
    let texts = LicenceTexts(vec![
        (PathBuf::from("LICENSE"), LICENSE.to_vec()),
        (licenses.join("GPL-3.0.txt"), GPL.to_vec()),
    ]);

    texts.write_beside(install.path())?;

    assert_eq!(std::fs::read(install.path().join("LICENSE"))?, LICENSE);
    assert_eq!(std::fs::read(install.path().join(licenses).join("GPL-3.0.txt"))?, GPL);
    Ok(())
}
