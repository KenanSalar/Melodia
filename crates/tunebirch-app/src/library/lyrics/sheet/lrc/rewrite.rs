//! Rewriting a sheet's stamps in place. The walker runs the parser's own recognisers, so it moves
//! exactly what [`super::parse`] reads as a stamp and leaves every other byte as written.

use super::super::layout::NewStamp;
use super::super::times::{fraction_width, on_track};
use super::offset_ms;
use super::stamps::{Found, LeadingStamps, WordStamps};
use tunebirch_core::entities::lyrics::{Nudge, StampSpelling, push_stamp};

/// One stamp the parser reads, as [`retimed`] asks about it: `at` is the byte its inside starts at
/// in the whole text, which is how the timing editor names it.
pub(in super::super) struct StampSite {
    pub(in super::super) at: usize,
    at_ms: i64,
}

/// `text` with every stamp [`super::parse`] reads moved by `nudge` to where the panel showed it.
/// Two can't land there: a stamp a negative `[offset:]` would need below zero, held at zero, and a
/// word in a repeated line's later copy, timed from a first stamp moved up to a positive offset.
pub(in super::super) fn shifted(text: &str, nudge: Nudge) -> String {
    let by = i64::from(nudge.millis());
    let offset = offset_ms(text.trim_prefix('\u{feff}'));
    // A stamp inside a positive `[offset:]` reads as the start, so it moves from there.
    retimed(text, |site| Some(on_track(site.at_ms.max(offset), by).unsigned_abs()))
}

/// `text` with each stamp `retime` answers for written at that time. A stamp keeps its spelling,
/// gaining fraction digits only where its new time needs them.
pub(in super::super) fn retimed(
    text: &str,
    mut retime: impl FnMut(&StampSite) -> Option<u64>,
) -> String {
    let body = text.trim_prefix('\u{feff}');
    let mut line_start = text.len() - body.len();
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..line_start]);
    // Each line with its own break, so a `\r\n`, `\n` or lone `\r` is copied as it came.
    for line in body.split_inclusive(['\n', '\r']) {
        retime_line(&mut out, line, line_start, &mut retime);
        line_start += line.len();
    }
    out
}

fn retime_line(
    out: &mut String,
    line: &str,
    line_start: usize,
    retime: &mut impl FnMut(&StampSite) -> Option<u64>,
) {
    let mut copied = 0;
    for Found { inside, stamp } in line_stamps(line) {
        let site = StampSite { at: line_start + inside.start, at_ms: stamp.at_ms };
        let Some(at) = retime(&site) else {
            continue;
        };
        out.push_str(&line[copied..inside.start]);
        push_stamp(out, at, fitted(stamp.spelling, at));
        copied = inside.end;
    }
    out.push_str(&line[copied..]);
}

/// `text` with a stamp for `ms` written in at byte `at`: the start of a line with none, or of a
/// word.
pub(in super::super) fn stamped(text: &str, at: usize, ms: u64, stamp: NewStamp) -> String {
    let (open, close) = stamp.kind.brackets();
    let mut out = String::with_capacity(text.len() + "[00:00.00]".len());
    out.push_str(&text[..at]);
    out.push(open);
    push_stamp(&mut out, ms, fitted(stamp.spelling, ms));
    out.push(close);
    out.push_str(&text[at..]);
    out
}

/// A line's stamps as the parser reads them: its word stamps count only behind a line stamp, a
/// line opening with none being text, a `<…>` in it included.
fn line_stamps(line: &str) -> Vec<Found> {
    let mut leading = LeadingStamps::new(line);
    let mut stamps: Vec<Found> = leading.by_ref().collect();
    if !stamps.is_empty() {
        stamps.extend(WordStamps::new(line, leading.rest_at));
    }
    stamps
}

/// `spelling`, its fraction widened where `ms` needs digits it doesn't have.
fn fitted(spelling: StampSpelling, ms: u64) -> StampSpelling {
    StampSpelling {
        fraction_digits: fraction_width(spelling.fraction_digits, ms % 1000),
        ..spelling
    }
}
