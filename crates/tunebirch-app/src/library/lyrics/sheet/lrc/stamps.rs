//! Finding a line's stamps and reading them, shared by the parser and the rewrite so a rewrite
//! moves exactly what a read takes for a stamp.

use std::ops::Range;

use super::super::times::{digits, thousandths};
use tunebirch_core::entities::lyrics::{DecimalMark, StampSpelling};

/// Peels the leading `[mm:ss.xx]` stamps off a line, returning them and whatever follows. Several
/// is how the format spells a repeated chorus.
pub(super) fn split_stamps(line: &str) -> (Vec<i64>, &str) {
    let mut leading = LeadingStamps::new(line);
    let stamps = leading.by_ref().map(|found| found.stamp.at_ms).collect();
    (stamps, &line[leading.rest_at..])
}

/// A stamp read from a line: where its inside sits, brackets excluded, and what it says.
pub(super) struct Found {
    pub(super) inside: Range<usize>,
    pub(super) stamp: Stamp,
}

pub(super) struct Stamp {
    pub(super) at_ms: i64,
    pub(super) spelling: StampSpelling,
}

/// The `[mm:ss.xx]` stamps a line opens with; once spent, `rest_at` is where its text starts.
pub(super) struct LeadingStamps<'a> {
    line: &'a str,
    pub(super) rest_at: usize,
}

impl<'a> LeadingStamps<'a> {
    pub(super) fn new(line: &'a str) -> Self {
        Self { line, rest_at: line.len() - line.trim_start().len() }
    }
}

impl Iterator for LeadingStamps<'_> {
    type Item = Found;

    fn next(&mut self) -> Option<Found> {
        let body = self.line[self.rest_at..].strip_prefix('[')?;
        let (inside, tail) = body.split_once(']')?;
        let stamp = read_stamp(inside)?;
        let start = self.rest_at + 1;
        self.rest_at = self.line.len() - tail.trim_start().len();
        Some(Found { inside: start..start + inside.len(), stamp })
    }
}

/// The enhanced-LRC `<mm:ss.xx>` stamps in `text` past byte `from`. A `<` that opens no stamp is
/// passed over, so `<3` stays text.
pub(super) struct WordStamps<'a> {
    text: &'a str,
    from: usize,
}

impl<'a> WordStamps<'a> {
    pub(super) fn new(text: &'a str, from: usize) -> Self {
        Self { text, from }
    }
}

impl Iterator for WordStamps<'_> {
    type Item = Found;

    fn next(&mut self) -> Option<Found> {
        loop {
            let start = self.from + self.text[self.from..].find('<')? + 1;
            let end = start + self.text[start..].find('>')?;
            self.from = start;
            if let Some(stamp) = read_stamp(&self.text[start..end]) {
                self.from = end + 1;
                return Some(Found { inside: start..end, stamp });
            }
        }
    }
}

/// `mm:ss`, with a fraction after `.` or `,` read to the millisecond. `None` for anything else,
/// which is what keeps an identification tag from reading as a stamp.
fn read_stamp(inside: &str) -> Option<Stamp> {
    let (minutes, rest) = inside.split_once(':')?;
    let (seconds, fraction) = rest.split_once(['.', ',']).unwrap_or((rest, ""));
    let decimal_mark = if rest[seconds.len()..].starts_with(',') {
        DecimalMark::Comma
    } else {
        DecimalMark::Point
    };
    let whole_seconds = digits(minutes)?.checked_mul(60)?.checked_add(digits(seconds)?)?;
    let at_ms = whole_seconds.checked_mul(1000)?.checked_add(thousandths(fraction)?)?;
    let spelling = StampSpelling {
        minute_digits: minutes.trim().len(),
        decimal_mark,
        fraction_digits: fraction.trim().len(),
    };
    Some(Stamp { at_ms, spelling })
}
