//! Lyrics text to a sheet, whichever format it holds. Every parse in this module comes through
//! here, from a sidecar, a lyrics tag, the store or the directory, so no caller asks which format
//! it was handed; whether the sheet came back timed is [`Lyrics::is_synced`]'s question.

use super::lrc;
use melodia_core::entities::lyrics::{Lyrics, LyricsSource, Timing};

/// Parses a sheet, or `None` where there is nothing to show; no input is an error.
#[must_use]
pub(super) fn parse(text: &str, source: LyricsSource) -> Option<Lyrics> {
    lrc::parse(text, source)
}

/// Whether `text` carries timings, short of building its sheet.
#[must_use]
pub(super) fn is_timed(text: &str) -> bool {
    lrc::is_timed(text)
}

pub(super) struct Entry<'a> {
    pub(super) text: &'a str,
    pub(super) sheet: Option<Lyrics>,
}

/// Which of several texts for one track shows: word times over line times over plain text, the
/// first on a tie, and a text nothing parses from last.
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
