//! The LRC format, pure and IO-free, hand-rolled for `playlist_files::m3u`'s reason: the format is
//! small and settled.
//!
//! [`parse`] is total and tolerant: text with no stamp reads as plain lyrics. Enhanced LRC's word
//! stamps are read with their lines, and a line whose word times don't add up lights whole rather
//! than failing its sheet.
//!
//! [`shifted`] walks the parser's own stamp recognisers, so it moves exactly what [`parse`] reads
//! as a stamp and leaves every other byte as written.

use std::borrow::Cow;
use std::ops::Range;

use melodia_core::entities::lyrics::{
    DecimalMark, LyricLine, Lyrics, LyricsSource, Nudge, StampSpelling, WordStamp, gloss_caret,
    push_stamp, sheet_lines, split_gloss,
};

/// The identification tags the format defines, dropped as metadata. Matched only against a whole
/// bracketed line with a known key, so a plain sheet keeps its `[Chorus]` markers.
const ID_TAG_KEYS: [&str; 9] = ["al", "ar", "au", "by", "length", "offset", "re", "ti", "ve"];

/// Parses a sheet, or `None` where there is nothing to show; no input is an error. A sheet with
/// any timed line keeps **only** its timed lines, so downstream a sheet is timed or it isn't.
#[must_use]
pub(super) fn parse(text: &str, source: LyricsSource) -> Option<Lyrics> {
    let text = text.trim_prefix('\u{feff}');
    let offset = offset_ms(text);

    let mut timed: Vec<LyricLine> = Vec::new();
    let mut plain: Vec<LyricLine> = Vec::new();

    let mut repeat_budget = REPEAT_BUDGET;

    for line in sheet_lines(text) {
        let (stamps, rest) = split_stamps(line);
        let Some((&first, repeats)) = stamps.split_first() else {
            if !is_id_tag(line) {
                let (sung, gloss) = split_translation(line.trim_end());
                plain.push(LyricLine {
                    at_ms: None,
                    end_ms: None,
                    text: sung,
                    romanization: None,
                    translation: gloss,
                    words: Vec::new(),
                });
            }
            continue;
        };
        let written = Written::read(rest, &stamps);
        let copy_cost = written.footprint();
        for &at in repeats {
            let Some(left) = repeat_budget.checked_sub(copy_cost) else { break };
            repeat_budget = left;
            timed.push(written.clone().sung_at(at, offset));
        }
        timed.push(written.sung_at(first, offset));
    }

    if timed.is_empty() {
        return Lyrics::new(plain, source);
    }
    // Stable, so a line written twice against one stamp keeps the order its author chose.
    timed.sort_by_key(|line| line.at_ms);
    drop_overrunning_words(&mut timed);
    Lyrics::new(close_at_blanks(timed), source)
}

/// What the copies of repeated lines may add to one sheet: each copy holds the whole line, so a
/// crafted line otherwise costs its stamps times its length. Set far past a chorus sung through a
/// whole song; a line's stamps past it are dropped.
const REPEAT_BUDGET: usize = 4 * 1024 * 1024;

/// A stamped line as written, which each stamp it is sung under takes a copy of.
#[derive(Clone)]
struct Written {
    text: String,
    translation: Option<String>,
    pace: Option<Pace>,
}

impl Written {
    fn read(rest: &str, line_stamps: &[i64]) -> Self {
        let (spoken, stamps) = split_word_stamps(rest);
        let (text, translation) = split_translation(&spoken);
        let (words, end_ms) = place(stamps, text.len(), gloss_caret(&spoken));
        let pace = Pace::new(words, end_ms, line_stamps);
        Self { text, translation, pace }
    }

    /// The bytes one copy holds once it is a sheet's line.
    fn footprint(&self) -> usize {
        let words = self.pace.as_ref().map_or_default(|pace| pace.words.len());
        size_of::<LyricLine>()
            + self.text.len()
            + self.translation.as_ref().map_or_default(String::len)
            + words * size_of::<WordStamp>()
    }

    fn sung_at(self, at: i64, offset: i64) -> LyricLine {
        let (words, end_ms) = self.pace.map_or_default(|pace| pace.sung_at(at, offset));
        LyricLine {
            at_ms: Some(on_track(at, offset)),
            end_ms,
            text: self.text,
            romanization: None,
            translation: self.translation,
            words,
        }
    }
}

/// A line's word times as written, and the line stamp they were timed against: a copy under
/// another stamp moves them by its distance from that one, so a chorus lights on every repeat.
#[derive(Clone)]
struct Pace {
    anchor: i64,
    words: Vec<WordStamp>,
    end_ms: Option<i64>,
}

impl Pace {
    /// `None`, the line lit whole and its end dropped, where it has no word stamps, they run out of
    /// order, or no line stamp comes at or before the first to time them against.
    fn new(words: Vec<WordStamp>, end_ms: Option<i64>, line_stamps: &[i64]) -> Option<Self> {
        let first = words.first()?.at_ms;
        let anchor = line_stamps.iter().copied().filter(|&at| at <= first).max()?;
        let in_order = words.iter().map(|word| word.at_ms).chain(end_ms).is_sorted();
        in_order.then_some(Self { anchor, words, end_ms })
    }

    fn sung_at(mut self, at: i64, offset: i64) -> (Vec<WordStamp>, Option<i64>) {
        let shift = at - self.anchor;
        for word in &mut self.words {
            word.at_ms = on_track(word.at_ms.saturating_add(shift), offset);
        }
        (self.words, self.end_ms.map(|end| on_track(end.saturating_add(shift), offset)))
    }
}

/// A stamp moved by an `[offset:]`, or a nudge of the same sign, held at the track's start.
pub(super) fn on_track(stamp: i64, offset: i64) -> i64 {
    stamp.saturating_sub(offset).max(0)
}

/// Lights whole any line whose words or end run past the sheet's next later stamp, a blank one
/// included. Ahead of [`close_at_blanks`], so an `end_ms` here is the line's own end stamp.
fn drop_overrunning_words(lines: &mut [LyricLine]) {
    let mut next_later = None;
    let mut run_at = None;
    for line in lines.iter_mut().rev() {
        if line.at_ms != run_at {
            next_later = run_at;
            run_at = line.at_ms;
        }
        let sung_until = line.end_ms.or(line.words.last().map(|word| word.at_ms));
        if let (Some(until), Some(bound)) = (sung_until, next_later)
            && until > bound
        {
            line.words = Vec::new();
            line.end_ms = None;
        }
    }
}

/// Turns each blank stamp, the format's "stop showing the last line", into the end of the line
/// above it rather than an empty row the panel centres on through the solo, unless an end stamp
/// already ended it. The first blank of a run wins, and one before any words is dropped.
fn close_at_blanks(lines: Vec<LyricLine>) -> Vec<LyricLine> {
    let mut sung: Vec<LyricLine> = Vec::with_capacity(lines.len());
    for line in lines {
        if !line.text.trim().is_empty() {
            sung.push(line);
            continue;
        }
        if let Some(previous) = sung.last_mut()
            && previous.end_ms.is_none()
        {
            previous.end_ms = line.at_ms;
        }
    }
    sung
}

fn split_translation(line: &str) -> (String, Option<String>) {
    let (sung, gloss) = split_gloss(line);
    (sung.to_owned(), gloss.map(str::to_owned))
}

/// The `[offset:±ms]` tag, or zero. A positive offset lights every line sooner, so it comes off the
/// stamps rather than onto them.
fn offset_ms(text: &str) -> i64 {
    sheet_lines(text)
        .filter_map(bracketed)
        .filter_map(|inner| inner.split_once(':'))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case("offset"))
        .and_then(|(_, value)| value.trim().parse().ok())
        .unwrap_or(0)
}

/// The inside of a line that is nothing but one bracketed tag.
fn bracketed(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.strip_suffix(']')
}

fn is_id_tag(line: &str) -> bool {
    let Some(inner) = bracketed(line) else {
        return false;
    };
    let Some((key, _)) = inner.split_once(':') else {
        return false;
    };
    ID_TAG_KEYS.iter().any(|known| known.eq_ignore_ascii_case(key.trim()))
}

/// Peels the leading `[mm:ss.xx]` stamps off a line, returning them and whatever follows. Several
/// is how the format spells a repeated chorus.
fn split_stamps(line: &str) -> (Vec<i64>, &str) {
    let mut leading = LeadingStamps::new(line);
    let stamps = leading.by_ref().map(|found| found.stamp.at_ms).collect();
    (stamps, &line[leading.rest_at..])
}

/// A stamp read from a line: where its inside sits, brackets excluded, and what it says.
struct Found {
    inside: Range<usize>,
    stamp: Stamp,
}

struct Stamp {
    at_ms: i64,
    spelling: StampSpelling,
}

/// The `[mm:ss.xx]` stamps a line opens with; once spent, `rest_at` is where its text starts.
struct LeadingStamps<'a> {
    line: &'a str,
    rest_at: usize,
}

impl<'a> LeadingStamps<'a> {
    fn new(line: &'a str) -> Self {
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
struct WordStamps<'a> {
    text: &'a str,
    from: usize,
}

impl<'a> WordStamps<'a> {
    fn new(text: &'a str, from: usize) -> Self {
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

/// `mm:ss`, `mm:ss.xx` or `mm:ss.xxx`, taking `,` as a decimal point too. `None` for anything else,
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

/// A field that is nothing but ASCII digits, refusing the sign `i64::from_str` would take.
pub(super) fn digits(field: &str) -> Option<i64> {
    let field = field.trim();
    if field.is_empty() || !field.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    field.parse().ok()
}

/// The fractional field in thousandths of its unit, so `.5`, `.50` and `.500` agree.
pub(super) fn thousandths(fraction: &str) -> Option<i64> {
    const FIRST_PLACE: i64 = 100;

    let mut total = 0;
    let mut place = FIRST_PLACE;
    for byte in fraction.trim().bytes() {
        if !byte.is_ascii_digit() {
            return None;
        }
        // Past the third place `place` is zero, so a fourth digit is dropped rather than refused.
        total += i64::from(byte - b'0') * place;
        place /= 10;
    }
    Some(total)
}

/// Takes the enhanced-LRC word stamps (`<mm:ss.xx>`) out of a line, each kept with the byte its
/// word starts at in the trimmed text left. A seam keeps one of its own whitespace characters, a
/// full-width space included, and none where it had none, so a syllable stamp joins its word.
fn split_word_stamps(line: &str) -> (Cow<'_, str>, Vec<WordStamp>) {
    let line = line.trim();
    if !line.contains('<') {
        return (Cow::Borrowed(line), Vec::new());
    }
    let mut out = String::with_capacity(line.len());
    let mut stamps = Vec::new();
    let mut copied = 0;
    for Found { inside, stamp } in WordStamps::new(line, 0) {
        // `inside` leaves out the brackets, a byte each.
        out.push_str(&line[copied..inside.start - 1]);
        let after = &line[inside.end + 1..];
        let before = out.chars().next_back().filter(|c| c.is_whitespace());
        let seam = before.or_else(|| after.chars().next().filter(|c| c.is_whitespace()));
        out.truncate(out.trim_end().len());
        copied = line.len() - after.trim_start().len();
        if let Some(seam) = seam
            && !out.is_empty()
        {
            out.push(seam);
        }
        stamps.push(WordStamp { start: out.len(), at_ms: stamp.at_ms });
    }
    out.push_str(&line[copied..]);
    out.truncate(out.trim_end().len());
    (Cow::Owned(out), stamps)
}

/// Splits a line's word stamps between its words and its end: the last stamp with no word after
/// it ends the line, and one past the gloss's `caret` is dropped, the gloss lighting whole.
fn place(
    mut stamps: Vec<WordStamp>,
    sung_len: usize,
    caret: Option<usize>,
) -> (Vec<WordStamp>, Option<i64>) {
    // `split_word_stamps` hands the starts in order, which both searches need.
    let sung_half = stamps.partition_point(|stamp| caret.is_none_or(|caret| stamp.start <= caret));
    let words = stamps.partition_point(|stamp| stamp.start < sung_len);
    let end_ms = stamps[words..sung_half].last().map(|stamp| stamp.at_ms);
    stamps.truncate(words);
    (stamps, end_ms)
}

/// `text` with every stamp [`parse`] reads moved by `nudge` to where the panel showed it. Two
/// can't land there: a stamp a negative `[offset:]` would need below zero, held at zero, and a
/// word in a repeated line's later copy, timed from a first stamp moved up to a positive offset.
/// A stamp keeps its spelling, gaining fraction digits only where its new time needs them.
pub(super) fn shifted(text: &str, nudge: Nudge) -> String {
    let body = text.trim_prefix('\u{feff}');
    let by = i64::from(nudge.millis());
    let offset = offset_ms(body);
    // A stamp inside a positive `[offset:]` reads as the start, so it moves from there.
    let moved = |at_ms: i64| on_track(at_ms.max(offset), by).unsigned_abs();

    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..text.len() - body.len()]);
    // Each line with its own break, so a `\r\n`, `\n` or lone `\r` is copied as it came.
    for line in body.split_inclusive(['\n', '\r']) {
        shift_line(&mut out, line, moved);
    }
    out
}

fn shift_line(out: &mut String, line: &str, moved: impl Fn(i64) -> u64) {
    let mut leading = LeadingStamps::new(line);
    let mut stamps: Vec<Found> = leading.by_ref().collect();
    // A line opening with no stamp is text to the parser, a `<…>` in it included.
    if !stamps.is_empty() {
        stamps.extend(WordStamps::new(line, leading.rest_at));
    }
    let mut copied = 0;
    for Found { inside, stamp } in stamps {
        out.push_str(&line[copied..inside.start]);
        let at = moved(stamp.at_ms);
        push_stamp(out, at, fitted(stamp.spelling, at));
        copied = inside.end;
    }
    out.push_str(&line[copied..]);
}

/// `spelling`, its fraction widened where `ms` needs digits it doesn't have.
fn fitted(spelling: StampSpelling, ms: u64) -> StampSpelling {
    StampSpelling {
        fraction_digits: fraction_width(spelling.fraction_digits, ms % 1000),
        ..spelling
    }
}

/// A widened fraction's least width, LRC's usual, even where one digit would do; TTML shares it.
const HUNDREDTHS: usize = 2;

/// A fraction `written` places wide, widened where it can't hold `thousandths` of its unit.
pub(super) fn fraction_width(written: usize, thousandths: u64) -> usize {
    let needed = match thousandths {
        0 => 0,
        part if part % 100 == 0 => 1,
        part if part % 10 == 0 => 2,
        _ => 3,
    };
    if needed <= written { written } else { needed.max(HUNDREDTHS) }
}

#[cfg(test)]
#[path = "tests/lrc_tests.rs"]
mod tests;
