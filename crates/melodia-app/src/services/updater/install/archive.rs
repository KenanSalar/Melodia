//! What a tarball install takes from its release archive once the signature has been checked: the
//! binary and the licence texts. The rest of the bundle is the first install's business, the
//! launcher and icon being refreshed from copies compiled into the binary.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read};
use std::mem::DropGuard;
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;

use melodia_core::error::{AppError, AppResult};

/// The binary's name in the bundle `build-tarball.sh` lays out.
const BINARY: &str = "Melodia";

/// The licence texts an archive carries, each under its path relative to the install folder.
pub(super) struct LicenceTexts(Vec<(PathBuf, Vec<u8>)>);

impl LicenceTexts {
    /// Writes each text under `install_dir`, where `install-linux.sh` put the first ones. Not
    /// atomic: a torn text breaks nothing, and the next update writes it again.
    pub(super) fn write_beside(self, install_dir: &Path) -> AppResult<()> {
        for (relative, text) in self.0 {
            let path = install_dir.join(relative);
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            std::fs::write(path, text)?;
        }
        Ok(())
    }
}

/// Writes the archive's binary to `binary_dest` and hands back its licence texts, unwritten.
pub(super) fn unpack(archive: &Path, binary_dest: &Path) -> AppResult<LicenceTexts> {
    let mut tarball = tar::Archive::new(GzDecoder::new(File::open(archive)?));
    let mut licences = Vec::new();
    let mut binary_found = false;
    for entry in tarball.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        match bundle_file(&entry.path()?) {
            Some(BundleFile::Binary) => {
                write_binary(&mut entry, binary_dest)?;
                binary_found = true;
            }
            Some(BundleFile::Licence(relative)) => {
                let mut text = Vec::new();
                entry.read_to_end(&mut text)?;
                licences.push((relative, text));
            }
            None => {}
        }
    }
    if !binary_found {
        return Err(AppError::updater_msg(format!(
            "the release archive carries no {BINARY} in its bundle folder"
        )));
    }
    Ok(LicenceTexts(licences))
}

/// An archive entry the install keeps.
enum BundleFile {
    Binary,
    Licence(PathBuf),
}

/// Matched below the bundle's top folder, whatever that folder is called.
fn bundle_file(path: &Path) -> Option<BundleFile> {
    let names: Vec<&OsStr> = path
        .components()
        .map(|component| match component {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect::<Option<_>>()?;
    match names.as_slice() {
        [_, name] if *name == BINARY => Some(BundleFile::Binary),
        [_, name] if *name == "LICENSE" => Some(BundleFile::Licence(PathBuf::from(name))),
        [_, folder, name] if *folder == "licenses" => {
            Some(BundleFile::Licence(Path::new(folder).join(name)))
        }
        _ => None,
    }
}

fn write_binary(entry: &mut impl Read, dest: &Path) -> AppResult<()> {
    let mut file = File::create(dest)?;
    let partial = DropGuard::new(dest, |dest: &Path| {
        let _ = std::fs::remove_file(dest);
    });
    io::copy(entry, &mut file)?;
    DropGuard::dismiss(partial);
    Ok(())
}
