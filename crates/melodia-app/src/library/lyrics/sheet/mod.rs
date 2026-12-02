//! Lyrics text to a sheet, whichever format it holds. Every parse in `library::lyrics` comes
//! through here, so no caller asks which format it was handed; whether the sheet came back timed
//! is [`Lyrics::is_synced`]'s question.

mod lrc;
mod ttml;

use melodia_core::entities::lyrics::{Lyrics, LyricsSource, Timing};
use melodia_core::error::describe;

/// Parses a sheet, or `None` where there is nothing to show; no input is an error. A TTML that
/// doesn't read shows nothing rather than its markup, so another source can answer, and is logged.
#[must_use]
pub(super) fn parse(text: &str, source: LyricsSource) -> Option<Lyrics> {
    if !ttml::is_ttml(text) {
        return lrc::parse(text, source);
    }
    ttml::parse(text, source).unwrap_or_else(|e| {
        log::warn!("lyrics: {source:?} TTML didn't read: {}", describe(&e));
        None
    })
}

/// Whether `text` carries timings. Logs nothing: a TTML that doesn't read is logged by the parse
/// that would show it.
#[must_use]
pub(super) fn is_timed(text: &str) -> bool {
    if ttml::is_ttml(text) {
        return ttml::is_timed(text);
    }
    lrc::is_timed(text)
}

pub(super) struct Entry<'a> {
    pub(super) text: &'a str,
    pub(super) sheet: Option<Lyrics>,
}

/// Which of several texts for one track shows: word times over line times over plain text, the
/// first on a tie, and a text nothing parses from last.
#[must_use]
pub(super) fn best(entries: &[String], source: LyricsSource) -> Option<Entry<'_>> {
    let mut chosen: Option<(Option<Timing>, Entry<'_>)> = None;
    for text in entries {
        let sheet = parse(text, source);
        let timing = sheet.as_ref().map(Lyrics::timing);
        let entry = Entry { text, sheet };
        if timing == Some(Timing::Words) {
            return Some(entry);
        }
        if chosen.as_ref().is_none_or(|(kept, _)| timing > *kept) {
            chosen = Some((timing, entry));
        }
    }
    chosen.map(|(_, entry)| entry)
}
