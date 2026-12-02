//! Lyrics text to a sheet, whichever format it holds. Every parse in `library::lyrics` comes
//! through here, so no caller asks which format it was handed; whether the sheet came back timed
//! is [`Lyrics::is_synced`]'s question.

mod lrc;
mod ttml;

use std::fmt;
use std::path::Path;

use melodia_core::entities::lyrics::{Lyrics, LyricsSource, Timing};
use melodia_core::error::describe;

/// Parses a sheet, or `None` where there is nothing to show; no input is an error. A TTML that
/// doesn't read shows nothing rather than its markup, so another source can answer, and is logged.
#[must_use]
pub(super) fn parse(text: &str, source: LyricsSource) -> Option<Lyrics> {
    parse_named(text, source, &format_args!("{source:?} TTML"))
}

/// [`parse`] for text read from `file`, which the log line names.
#[must_use]
pub(super) fn parse_file(text: &str, source: LyricsSource, file: &Path) -> Option<Lyrics> {
    parse_named(text, source, &file.display())
}

fn parse_named(text: &str, source: LyricsSource, name: &dyn fmt::Display) -> Option<Lyrics> {
    if !ttml::is_ttml(text) {
        return lrc::parse(text, source);
    }
    ttml::parse(text, source).unwrap_or_else(|e| {
        log::warn!("lyrics: {name} didn't read: {}", describe(&e));
        None
    })
}

/// Whether `text` parses to a sheet the panel follows.
#[must_use]
pub(super) fn is_timed(text: &str, source: LyricsSource) -> bool {
    parse(text, source).is_some_and(|sheet| sheet.is_synced())
}

pub(super) struct Entry<'a> {
    pub(super) text: &'a str,
    pub(super) sheet: Option<Lyrics>,
}

impl Entry<'_> {
    /// The text as written, only where a sheet parsed from it: Save to tag writes what a text read
    /// answers, so text the panel draws nothing from would be saved in place of lyrics it draws.
    #[must_use]
    pub(super) fn text_if_drawn(self) -> Option<String> {
        self.sheet.is_some().then(|| self.text.to_owned())
    }
}

/// Which of several texts for one track shows: word times over line times over plain text, the
/// first on a tie, and a text nothing parses from last.
#[must_use]
pub(super) fn best<'a>(entries: impl IntoIterator<Item = Entry<'a>>) -> Option<Entry<'a>> {
    let mut chosen: Option<(Option<Timing>, Entry<'a>)> = None;
    for entry in entries {
        let timing = entry.sheet.as_ref().map(Lyrics::timing);
        if timing == Some(Timing::Words) {
            return Some(entry);
        }
        if chosen.as_ref().is_none_or(|(kept, _)| timing > *kept) {
            chosen = Some((timing, entry));
        }
    }
    chosen.map(|(_, entry)| entry)
}

#[cfg(test)]
#[path = "tests/mod_tests.rs"]
mod tests;
