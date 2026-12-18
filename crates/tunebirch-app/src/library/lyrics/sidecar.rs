//! The lyrics file beside the audio file, a `.lrc` or a `.ttml`.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::sheet;
use tunebirch_core::entities::lyrics::{Lyrics, LyricsSource};
use tunebirch_core::error::describe;

/// The `.lrc` first, so it shows over a `.ttml` timed alike.
const EXTENSIONS: [&str; 2] = ["lrc", "ttml"];

/// Reads [`sheet::best`]'s pick of the sidecars that read, or `None` where none draws anything.
pub(super) fn read(path: &Path) -> Option<Lyrics> {
    let sidecars = read_sidecars(path);
    best(&sidecars).and_then(|entry| entry.sheet)
}

/// [`read`]'s sidecar as its author wrote it.
pub(super) fn read_text(path: &Path) -> Option<Sidecar> {
    let sidecars = read_sidecars(path);
    let (text, file) = best(&sidecars).and_then(sheet::Entry::text_if_drawn)?;
    Some(Sidecar { file: file.to_path_buf(), text })
}

/// A sidecar's text, kept with its file, which a parse that fails names and a save rewrites.
pub(super) struct Sidecar {
    pub(super) file: PathBuf,
    pub(super) text: String,
}

fn best(sidecars: &[Sidecar]) -> Option<sheet::Entry<'_, &Path>> {
    sheet::best(sidecars.iter().map(|sidecar| sheet::Entry {
        text: &sidecar.text,
        sheet: sheet::parse_file(&sidecar.text, LyricsSource::Sidecar, &sidecar.file),
        origin: sidecar.file.as_path(),
    }))
}

fn read_sidecars(path: &Path) -> Vec<Sidecar> {
    EXTENSIONS.into_iter().filter_map(|extension| first_sidecar(path, extension)).collect()
}

/// The first of one format's sidecars with anything in it. **Blank counts as absent**, so an
/// empty first candidate doesn't hide a second one with the words.
fn first_sidecar(path: &Path, extension: &str) -> Option<Sidecar> {
    for candidate in candidates(path, extension) {
        match std::fs::read_to_string(&candidate) {
            Ok(text) if !text.trim().is_empty() => return Some(Sidecar { file: candidate, text }),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            // An old codepage's `.lrc` or a locked `.ttml` shouldn't hide what else there is.
            Err(e) => log::warn!("lyrics: {} didn't read: {}", candidate.display(), describe(&e)),
        }
    }
    None
}

/// Both names a sidecar of one format goes by, `song.lrc` then `song.mp3.lrc`.
///
/// Spelled rather than searched: matching a `.LRC` on a case-sensitive filesystem would list the
/// folder on every track change, for a spelling almost nothing writes.
fn candidates(path: &Path, extension: &str) -> impl Iterator<Item = PathBuf> {
    let appended = path.file_name().map(|name| {
        let mut name = name.to_os_string();
        name.push(".");
        name.push(extension);
        path.with_file_name(name)
    });
    std::iter::once(path.with_extension(extension)).chain(appended)
}

#[cfg(test)]
#[path = "tests/sidecar_tests.rs"]
mod tests;
