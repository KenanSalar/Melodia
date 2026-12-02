//! The lyrics file beside the audio file, a `.lrc` or a `.ttml`.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::sheet;
use melodia_core::entities::lyrics::{Lyrics, LyricsSource};
use melodia_core::error::describe;

const LRC: &str = "lrc";
const TTML: &str = "ttml";

/// Reads [`sheet::best`]'s pick of the sidecars that read, or `None` where none draws anything.
pub(super) fn read(path: &Path) -> Option<Lyrics> {
    let written = read_written(path);
    best(&written).and_then(|entry| entry.sheet)
}

/// [`read`]'s sidecar as its author wrote it.
pub(super) fn read_text(path: &Path) -> Option<String> {
    let written = read_written(path);
    let shown = best(&written).filter(|entry| entry.sheet.is_some());
    shown.map(|entry| entry.text.to_owned())
}

/// A sidecar's text, kept with its file so a parse that fails can name it.
struct Written {
    file: PathBuf,
    text: String,
}

fn best(written: &[Written]) -> Option<sheet::Entry<'_>> {
    sheet::best(written.iter().map(|sidecar| sheet::Entry {
        text: &sidecar.text,
        sheet: sheet::parse_file(&sidecar.text, LyricsSource::Sidecar, &sidecar.file),
    }))
}

/// The `.lrc` first, so it shows over a `.ttml` timed alike.
fn read_written(path: &Path) -> Vec<Written> {
    [LRC, TTML].into_iter().filter_map(|extension| first_written(path, extension)).collect()
}

/// The first of one format's sidecars with anything in it. **Blank counts as absent**, so an
/// empty first candidate doesn't hide a second one with the words.
fn first_written(path: &Path, extension: &str) -> Option<Written> {
    for candidate in candidates(path, extension) {
        match std::fs::read_to_string(&candidate) {
            Ok(text) if !text.trim().is_empty() => return Some(Written { file: candidate, text }),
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
