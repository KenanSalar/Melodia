//! The lyrics file beside the audio file, a `.lrc` or a `.ttml`.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use super::sheet;
use melodia_core::entities::lyrics::{Lyrics, LyricsSource};
use melodia_core::error::{AppError, describe};

/// Read before [`TTML`], so a `.lrc` shows over a `.ttml` timed alike.
const LRC: &str = "lrc";
const TTML: &str = "ttml";

/// Reads [`sheet::best`]'s pick of the sidecars, or `None` where none has anything to draw.
/// Anything else that goes wrong is reported, a `.lrc` that isn't UTF-8 included.
pub(super) fn read(path: &Path) -> Result<Option<Lyrics>, AppError> {
    let written = read_written(path)?;
    Ok(sheet::best(&written, LyricsSource::Sidecar).and_then(|entry| entry.sheet))
}

/// [`read`]'s sidecar as its author wrote it.
pub(super) fn read_text(path: &Path) -> Result<Option<String>, AppError> {
    let written = read_written(path)?;
    let shown = sheet::best(&written, LyricsSource::Sidecar).filter(|entry| entry.sheet.is_some());
    Ok(shown.map(|entry| entry.text.to_owned()))
}

fn read_written(path: &Path) -> Result<Vec<String>, AppError> {
    let lrc = first_written(path, LRC)?;
    let ttml = match first_written(path, TTML) {
        // XML may be UTF-16, and a `.ttml` that won't read shouldn't hide a `.lrc` that does.
        Err(e) if e.kind() == ErrorKind::InvalidData => {
            log::warn!("lyrics: Sidecar TTML didn't read: {}", describe(&e));
            None
        }
        read => read?,
    };
    Ok(lrc.into_iter().chain(ttml).collect())
}

/// The first of one format's sidecars with anything in it. **Blank counts as absent**, so an
/// empty first candidate doesn't hide a second one with the words.
fn first_written(path: &Path, extension: &str) -> io::Result<Option<String>> {
    for candidate in candidates(path, extension) {
        match std::fs::read_to_string(&candidate) {
            Ok(text) if !text.trim().is_empty() => return Ok(Some(text)),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(None)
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
