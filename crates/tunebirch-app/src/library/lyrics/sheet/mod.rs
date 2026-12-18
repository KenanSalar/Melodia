//! Lyrics text to a sheet, whichever format it holds. Every parse in `library::lyrics` comes
//! through here, so no caller asks which format it was handed; whether the sheet came back timed
//! is [`Lyrics::is_synced`]'s question.

mod layout;
mod lrc;
mod times;
mod ttml;

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use tunebirch_core::entities::lyrics::{Lyrics, LyricsSource, Nudge, Timing};
use tunebirch_core::error::{AppError, describe};

pub(super) use layout::{
    Layout, LineLayout, LineText, NewStamp, Retiming, Run, TextMap, WordLayout,
};
pub(super) use ttml::{NodeChar, NodeText, escape_text};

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

/// `text` with its times moved by `nudge`, refused where a TTML time can't be moved in place.
pub(super) fn shifted(text: &str, nudge: Nudge) -> Result<String, AppError> {
    if !ttml::is_ttml(text) {
        return Ok(lrc::shifted(text, nudge));
    }
    ttml::shifted(text, nudge).map_err(unmoved)
}

/// `text` with the time written at each of `moves`' bytes, a [`layout::Site::at`], rewritten to
/// its value.
pub(super) fn retimed(text: &str, moves: &BTreeMap<usize, u64>) -> Result<String, AppError> {
    if !ttml::is_ttml(text) {
        return Ok(lrc::retimed(text, |site| moves.get(&site.at).copied()));
    }
    ttml::retimed(text, |site| moves.get(&site.at).copied()).map_err(unmoved)
}

fn unmoved(e: ttml::Error) -> AppError {
    AppError::io("The sheet's times couldn't be moved", e)
}

/// `text` with a stamp written in where a [`Retiming::Insertable`] line or word takes one.
pub(super) fn stamped(text: &str, at: usize, ms: u64, stamp: NewStamp) -> String {
    lrc::stamped(text, at, ms, stamp)
}

pub(super) fn layout(text: &str) -> Result<Layout, AppError> {
    if !ttml::is_ttml(text) {
        return Ok(lrc::layout(text));
    }
    ttml::layout(text).map_err(|e| AppError::io("The sheet couldn't be read", e))
}

/// One of a track's texts. `origin` says where it was read, for a source with more than one place.
pub(super) struct Entry<'a, Origin = ()> {
    pub(super) text: &'a str,
    pub(super) sheet: Option<Lyrics>,
    pub(super) origin: Origin,
}

impl<Origin> Entry<'_, Origin> {
    /// The text as written and its origin, only where a sheet parsed from it: Save to file writes
    /// what a text read answers, so one the panel draws nothing from would replace lyrics it draws.
    #[must_use]
    pub(super) fn text_if_drawn(self) -> Option<(String, Origin)> {
        self.sheet.is_some().then(|| (self.text.to_owned(), self.origin))
    }
}

/// Which of several texts for one track shows: word times over line times over plain text, the
/// first on a tie, and a text nothing parses from last.
#[must_use]
pub(super) fn best<'a, Origin>(
    entries: impl IntoIterator<Item = Entry<'a, Origin>>,
) -> Option<Entry<'a, Origin>> {
    let mut chosen: Option<(Option<Timing>, Entry<'a, Origin>)> = None;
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
