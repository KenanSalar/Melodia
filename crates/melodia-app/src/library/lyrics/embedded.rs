//! The file's own lyrics tag, which can hold several entries, a `USLT` per language or a second
//! `LYRICS`: one choice, [`sheet::best`], picks which shows, so the panel and the tag editor agree.

use std::path::Path;

use super::sheet;
use crate::library::tags;
use melodia_core::entities::lyrics::{Lyrics, LyricsSource};
use melodia_core::error::AppError;

/// Reads the lyrics tag and parses its best entry, the tag declaring no format.
pub(super) fn read(path: &Path) -> Result<Option<Lyrics>, AppError> {
    let entries = tags::read_lyrics(path)?;
    Ok(best(&entries).and_then(|entry| entry.sheet))
}

/// [`read`]'s entry as the tag held it.
pub(super) fn read_text(path: &Path) -> Result<Option<String>, AppError> {
    let entries = tags::read_lyrics(path)?;
    let shown = best(&entries).filter(|entry| entry.sheet.is_some());
    Ok(shown.map(|entry| entry.text.to_owned()))
}

/// Which of a lyrics tag's entries shows, as the tag held it.
#[must_use]
pub fn best_tag_entry(entries: &[String]) -> Option<&str> {
    best(entries).map(|entry| entry.text)
}

fn best(entries: &[String]) -> Option<sheet::Entry<'_>> {
    sheet::best(
        entries
            .iter()
            .map(|text| sheet::Entry { text, sheet: sheet::parse(text, LyricsSource::Tag) }),
    )
}

#[cfg(test)]
#[path = "tests/embedded_tests.rs"]
mod tests;
