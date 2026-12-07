//! Apple Music's TTML lyrics, pure and IO-free.
//!
//! Read as Apple writes it rather than as TTML defines it: every `begin` and `end` counts from the
//! track's start, not from its parent's, and a time takes Apple's spellings beside TTML's.
//! Whitespace folds by TTML's default rule, each run one space and each line trimmed, so a line
//! break between two words reads as their space; one between two syllables of a word splits it,
//! that being all the file says.
//!
//! [`shifted`] rewrites each time in its own bytes and spelling, leaving the rest as written.

use std::fmt::Write as _;
use std::mem;
use std::ops::Range;

use super::lrc::{digits, fraction_width, on_track, thousandths};
use melodia_core::entities::lyrics::{
    DecimalMark, LyricLine, Lyrics, LyricsSource, Nudge, WordStamp, push_fraction,
};
use roxmltree::{Attribute, Document, Node, ParsingOptions};

/// Longest text read as TTML, refused before it is parsed: a document's whole tree is held while
/// it is read, and nothing else bounds the attributes in it.
const MAX_TTML_BYTES: usize = 512 * 1024;

/// Most nodes a document may hold. Markup packs nodes far denser than any lyrics file, so within
/// the byte cap it could still build a tree many times a sheet's.
const MAX_TTML_NODES: u32 = 32_768;

/// How far a line's elements may nest below its `p`, the walk inside a line being recursive.
const MAX_LINE_DEPTH: usize = 8;

/// A clock field's length in seconds by how many fields follow it, up to `h:mm:ss`. A fourth field
/// is TTML's frames, which need a frame rate Apple's files don't carry.
const CLOCK_UNITS: [u64; 3] = [1, 60, 3_600];

const TTML: &str = "http://www.w3.org/ns/ttml";
const TTML_METADATA: &str = "http://www.w3.org/ns/ttml#metadata";

/// Why a text that opens as TTML yields no sheet.
#[derive(Debug, thiserror::Error)]
pub(super) enum Error {
    #[error("not XML")]
    Xml(#[source] roxmltree::Error),

    #[error("XML whose root isn't TTML's <tt>")]
    NotTtml,

    #[error("too long to read as lyrics")]
    TooLong,

    #[error("a line nested too deep to read as lyrics")]
    TooDeep,

    #[error("a time not written as it reads, which can't be moved where it is written")]
    TimeNotInPlace,
}

/// Whether `text` is TTML rather than LRC, by how it opens. Text that opens so and then doesn't
/// read is a TTML that didn't read, never LRC.
pub(super) fn is_ttml(text: &str) -> bool {
    let markup = markup(text);
    markup.starts_with("<?xml") || markup.starts_with("<tt")
}

/// Parses a sheet, `Ok(None)` for a document with nothing to show.
pub(super) fn parse(text: &str, source: LyricsSource) -> Result<Option<Lyrics>, Error> {
    Ok(Lyrics::new(read(text)?, source))
}

/// The text past a byte-order mark and the leading whitespace an XML declaration may not follow.
fn markup(text: &str) -> &str {
    text.trim_prefix('\u{feff}').trim_start_matches(is_xml_space)
}

/// The document `markup` holds, under the caps every read of a sheet keeps to.
fn open(markup: &str) -> Result<Document<'_>, Error> {
    if markup.len() > MAX_TTML_BYTES {
        return Err(Error::TooLong);
    }
    let options = ParsingOptions {
        // A DTD could declare entities to expand; refused, only XML's five and character
        // references remain.
        allow_dtd: false,
        nodes_limit: MAX_TTML_NODES,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(markup, options).map_err(|e| match e {
        roxmltree::Error::NodesLimitReached => Error::TooLong,
        e => Error::Xml(e),
    })?;
    if !document.root_element().has_tag_name((TTML, "tt")) {
        return Err(Error::NotTtml);
    }
    Ok(document)
}

fn read(text: &str) -> Result<Vec<LyricLine>, Error> {
    let document = open(markup(text))?;
    let root = document.root_element();
    let bodies = root.children().filter(|node| node.has_tag_name((TTML, "body")));
    let paragraphs =
        bodies.flat_map(|body| body.descendants()).filter(|node| node.has_tag_name((TTML, "p")));
    let mut lines = Vec::new();
    for p in paragraphs {
        lines.extend(read_line(p)?);
    }
    Ok(if says_untimed(root) { plain(lines) } else { settle(lines) })
}

/// Apple's `itunes:timing="None"`, which the file says whatever times its lines carry. Matched by
/// local name, Apple binding that prefix to more than one namespace.
fn says_untimed(root: Node) -> bool {
    root.attribute("timing").is_some_and(|timing| timing.eq_ignore_ascii_case("none"))
}

/// One `p` as a line, `None` where it holds no text.
fn read_line(p: Node) -> Result<Option<LyricLine>, Error> {
    let mut sung = Folded::default();
    walk(p, 0, &mut sung)?;
    let sung = sung.with_background();
    if sung.text.is_empty() {
        return Ok(None);
    }

    let at_ms = time_attribute(p, "begin").or_else(|| sung.words.first().map(|word| word.at_ms));
    let words = if words_fit(&sung.words, at_ms) { sung.words } else { Vec::new() };
    let end_ms =
        time_attribute(p, "end").or(sung.end_ms).filter(|&end| ends_after(end, at_ms, &words));
    Ok(Some(LyricLine {
        at_ms,
        end_ms,
        text: sung.text,
        romanization: None,
        translation: None,
        words,
    }))
}

/// Reads `parent`'s children into `out`, `depth` elements below the line's `p`.
fn walk(parent: Node, depth: usize, out: &mut Folded) -> Result<(), Error> {
    if depth > MAX_LINE_DEPTH {
        return Err(Error::TooDeep);
    }
    for node in parent.children() {
        if node.is_text() {
            out.push_text(node.text().unwrap_or_default());
            continue;
        }
        if node.has_tag_name((TTML, "br")) {
            out.push_space();
            continue;
        }
        if !node.has_tag_name((TTML, "span")) || is_gloss(node) {
            continue;
        }
        if is_background(node) {
            let mut part = Folded::default();
            read_span(node, depth + 1, &mut part)?;
            out.background.push(part);
        } else {
            read_span(node, depth + 1, out)?;
        }
    }
    Ok(())
}

/// A `span` read into `out`, as one word where [`word_begin`] says so, a background one included.
fn read_span(span: Node, depth: usize, out: &mut Folded) -> Result<(), Error> {
    let Some(at_ms) = word_begin(span) else {
        return walk(span, depth, out);
    };
    out.begin_word(at_ms);
    walk(span, depth, out)?;
    out.end_word(time_attribute(span, "end"));
    Ok(())
}

/// A line's text as the whitespace rule leaves it, each timed word stamped at the byte its first
/// character lands on.
#[derive(Default)]
struct Folded {
    text: String,
    words: Vec<WordStamp>,
    /// The latest `end` a written word gave, the line's end where its `p` states none.
    end_ms: Option<i64>,
    /// Background vocals, held apart to follow the text.
    background: Vec<Folded>,
    /// Whitespace met since the last character, written as one space once text follows.
    space_due: bool,
    /// A word's `begin`, waiting for its first character.
    begin_due: Option<i64>,
}

impl Folded {
    fn push_text(&mut self, text: &str) {
        for c in text.chars() {
            if is_xml_space(c) {
                self.space_due = true;
                continue;
            }
            if mem::take(&mut self.space_due) && !self.text.is_empty() {
                self.text.push(' ');
            }
            if let Some(at_ms) = self.begin_due.take() {
                self.words.push(WordStamp { start: self.text.len(), at_ms });
            }
            self.text.push(c);
        }
    }

    fn push_space(&mut self) {
        self.space_due = true;
    }

    fn begin_word(&mut self, at_ms: i64) {
        self.begin_due = Some(at_ms);
    }

    /// A word that wrote no character sets no stamp and no end.
    fn end_word(&mut self, end_ms: Option<i64>) {
        let written = self.begin_due.take().is_none();
        if written {
            self.end_ms = self.end_ms.max(end_ms);
        }
    }

    /// The text with each background part after it. The panel lights a row as one cut through
    /// its text, so a part sung under the line can light no sooner than the line's last word.
    fn with_background(mut self) -> Self {
        for part in mem::take(&mut self.background) {
            self.append(part.with_background());
        }
        self
    }

    /// Adds a part in parentheses unless it is already wrapped in them, each stamp raised to the
    /// one before it, and an added `(` lighting with the part's first word.
    fn append(&mut self, part: Folded) {
        if part.text.is_empty() {
            return;
        }
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        let wrapped = part.text.starts_with('(') && part.text.ends_with(')');
        let opening = self.text.len();
        if !wrapped {
            self.text.push('(');
        }
        let offset = self.text.len();

        let mut floor = self.words.last().map(|word| word.at_ms);
        for word in part.words {
            let start = if word.start == 0 { opening } else { offset + word.start };
            let at_ms = floor.map_or(word.at_ms, |floor| word.at_ms.max(floor));
            self.words.push(WordStamp { start, at_ms });
            floor = Some(at_ms);
        }

        self.text.push_str(&part.text);
        if !wrapped {
            self.text.push(')');
        }
        self.end_ms = self.end_ms.max(part.end_ms);
    }
}

/// Whether a line's word times can light it: in order, equal ones included, and none before its
/// start. Not held to the next line's start as LRC's are: two singers' lines may overlap, and the
/// panel stops lighting a row once the next one starts.
fn words_fit(words: &[WordStamp], at_ms: Option<i64>) -> bool {
    let Some(start) = at_ms else {
        return words.is_empty();
    };
    words.first().is_none_or(|first| first.at_ms >= start)
        && words.is_sorted_by_key(|word| word.at_ms)
}

/// An end before the line's start or its last word is no end: the panel would draw the break
/// while words are still to light.
fn ends_after(end_ms: i64, at_ms: Option<i64>, words: &[WordStamp]) -> bool {
    let last_sung = words.last().map(|word| word.at_ms).or(at_ms);
    last_sung.is_some_and(|last| end_ms >= last)
}

/// Keeps only a sheet's timed lines where it has any, in time order, as [`LyricLine`] promises.
fn settle(mut lines: Vec<LyricLine>) -> Vec<LyricLine> {
    if lines.iter().any(|line| line.at_ms.is_some()) {
        lines.retain(|line| line.at_ms.is_some());
        // Stable, so lines starting together keep the file's order.
        lines.sort_by_key(|line| line.at_ms);
    }
    lines
}

fn plain(mut lines: Vec<LyricLine>) -> Vec<LyricLine> {
    for line in &mut lines {
        line.at_ms = None;
        line.end_ms = None;
        line.words = Vec::new();
    }
    lines
}

/// A timed span with no timed span inside is one word, whatever its text; one holding timed spans
/// gives way to them.
fn word_begin(span: Node) -> Option<i64> {
    let at_ms = time_attribute(span, "begin")?;
    let holds_words = span
        .descendants()
        .skip(1)
        .any(|node| node.has_tag_name((TTML, "span")) && time_attribute(node, "begin").is_some());
    (!holds_words).then_some(at_ms)
}

/// An inline translation or romanization some tools write beside the words, not sung.
fn is_gloss(span: Node) -> bool {
    role(span).is_some_and(|role| role.starts_with("x-translation") || role.starts_with("x-roman"))
}

fn is_background(span: Node) -> bool {
    role(span) == Some("x-bg")
}

fn role<'a>(span: Node<'a, '_>) -> Option<&'a str> {
    span.attribute((TTML_METADATA, "role"))
}

/// XML's four whitespace characters, the ones TTML folds; a full-width space is text.
fn is_xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// `text` with every `begin` and `end` in it moved by `nudge`, held at the track's start. A
/// `div`'s and the head's count from the track's start as a line's do, so all of them move; a
/// `dur` is a length and stays, and a time in frames or ticks has no rate to move by.
pub(super) fn shifted(text: &str, nudge: Nudge) -> Result<String, Error> {
    let markup = markup(text);
    let document = open(markup)?;
    let by = i64::from(nudge.millis());

    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..text.len() - markup.len()]);
    let mut copied = 0;
    let times = document.descendants().flat_map(|node| node.attributes()).filter(is_time);
    for attribute in times {
        let Some(time) = read_time(attribute.value()) else {
            continue;
        };
        let written = written_at(markup, attribute)?;
        out.push_str(markup.get(copied..written.start).ok_or(Error::TimeNotInPlace)?);
        push_time(&mut out, on_track(time.at_ms, by).unsigned_abs(), time.spelling);
        copied = written.end;
    }
    out.push_str(&markup[copied..]);
    Ok(out)
}

/// `begin` or `end` in no namespace, as [`time_attribute`] finds them.
fn is_time(attribute: &Attribute) -> bool {
    attribute.namespace().is_none() && matches!(attribute.name(), "begin" | "end")
}

/// Where `attribute`'s value is written in `markup`, its outer whitespace left out. Refused unless
/// those bytes are the value: an entity spells a time in other bytes, and roxmltree misplaces a
/// value behind a name or spacing past its length limits.
fn written_at(markup: &str, attribute: Attribute) -> Result<Range<usize>, Error> {
    let range = attribute.range_value();
    let raw = markup.get(range.clone()).ok_or(Error::TimeNotInPlace)?;
    let value = raw.trim();
    if value != attribute.value().trim() {
        return Err(Error::TimeNotInPlace);
    }
    let start = range.start + (raw.len() - raw.trim_start().len());
    Ok(start..start + value.len())
}

fn time_attribute(node: Node, name: &str) -> Option<i64> {
    node.attribute(name).and_then(read_time).map(|time| time.at_ms)
}

struct Time {
    at_ms: i64,
    spelling: TimeSpelling,
}

/// How a time is written, so a rewrite keeps the spelling it found.
#[derive(Clone, Copy)]
struct TimeSpelling {
    form: TimeForm,
    /// The leading field's zero-padded width.
    lead_digits: usize,
    fraction_digits: usize,
}

impl TimeSpelling {
    fn new(form: TimeForm, lead: &str, fraction: &str) -> Self {
        let lead = lead.trim();
        // Only a leading zero shows padding, so `10.5` moved earlier reads `9.5`.
        let lead_digits = if lead.starts_with('0') { lead.len() } else { 1 };
        Self { form, lead_digits, fraction_digits: fraction.trim().len() }
    }
}

#[derive(Clone, Copy)]
enum TimeForm {
    /// A clock, by its leading field's length in seconds.
    Clock {
        lead_unit: u64,
    },
    Offset(Metric),
}

/// An offset's unit, by the suffix naming it.
#[derive(Clone, Copy)]
struct Metric {
    suffix: &'static str,
    ms: u32,
}

impl Metric {
    /// `self` where its count holds `ms` exactly, else seconds: a count reads to the thousandth of
    /// its metric, so one in minutes moves in 60 ms steps.
    fn holding(self, ms: u64) -> Self {
        let unit = u64::from(self.ms);
        let held = (ms % unit * 1_000).is_multiple_of(unit);
        if held { self } else { SECONDS }
    }
}

const SECONDS: Metric = Metric { suffix: "s", ms: 1_000 };

/// `ms` is tried before `s`, whose strip leaves `450m`.
const METRICS: [Metric; 4] = [
    Metric { suffix: "ms", ms: 1 },
    SECONDS,
    Metric { suffix: "m", ms: 60_000 },
    Metric { suffix: "h", ms: 3_600_000 },
];

/// A time, or `None` for a spelling not read rather than a wrong time: a clock of one to three
/// fields (`15.7`, `0:15.716`, `1:02:03.456`) or a count with its metric (`15.7s`, `450ms`,
/// `1.5m`). Frames and ticks need rates Apple's files don't carry.
fn read_time(value: &str) -> Option<Time> {
    let value = value.trim();
    match split_metric(value) {
        Some((count, metric)) => read_offset(count, metric),
        None => read_clock(value),
    }
}

fn split_metric(value: &str) -> Option<(&str, Metric)> {
    METRICS.iter().find_map(|&metric| Some((value.strip_suffix(metric.suffix)?, metric)))
}

/// A count's fraction counts in its metric, so `1.5m` is 90 s.
fn read_offset(count: &str, metric: Metric) -> Option<Time> {
    let (whole, fraction) = count.split_once('.').unwrap_or((count, ""));
    let metric_ms = i64::from(metric.ms);
    let part_ms = thousandths(fraction)?.checked_mul(metric_ms)? / 1_000;
    let at_ms = digits(whole)?.checked_mul(metric_ms)?.checked_add(part_ms)?;
    Some(Time { at_ms, spelling: TimeSpelling::new(TimeForm::Offset(metric), whole, fraction) })
}

fn read_clock(value: &str) -> Option<Time> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    let &lead_unit = CLOCK_UNITS.get(whole.matches(':').count())?;
    let seconds = whole
        .split(':')
        .try_fold(0_i64, |sum, field| sum.checked_mul(60)?.checked_add(digits(field)?))?;
    let at_ms = seconds.checked_mul(1_000)?.checked_add(thousandths(fraction)?)?;
    let lead = whole.split_once(':').map_or(whole, |(lead, _)| lead);
    Some(Time { at_ms, spelling: TimeSpelling::new(TimeForm::Clock { lead_unit }, lead, fraction) })
}

/// Writes `ms` in `spelling`, the leading field taking whatever the others can't hold.
fn push_time(out: &mut String, ms: u64, spelling: TimeSpelling) {
    let lead_digits = spelling.lead_digits;
    // Writing into a String cannot fail.
    match spelling.form {
        TimeForm::Clock { lead_unit } => {
            let seconds = ms / 1_000;
            let _ = write!(out, "{:0lead_digits$}", seconds / lead_unit);
            let mut unit = lead_unit;
            while unit > 1 {
                unit /= 60;
                let _ = write!(out, ":{:02}", seconds / unit % 60);
            }
            push_fitted_fraction(out, ms % 1_000, spelling.fraction_digits);
        }
        TimeForm::Offset(metric) => {
            let metric = metric.holding(ms);
            let unit = u64::from(metric.ms);
            let _ = write!(out, "{:0lead_digits$}", ms / unit);
            push_fitted_fraction(out, ms % unit * 1_000 / unit, spelling.fraction_digits);
            out.push_str(metric.suffix);
        }
    }
}

/// A fraction `written` places wide, widened where it can't hold `part` thousandths.
fn push_fitted_fraction(out: &mut String, part: u64, written: usize) {
    push_fraction(out, part, DecimalMark::Point, fraction_width(written, part));
}

#[cfg(test)]
#[path = "tests/ttml_tests.rs"]
mod tests;
