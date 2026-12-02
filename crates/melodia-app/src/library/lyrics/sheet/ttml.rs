//! Apple Music's TTML lyrics, pure and IO-free.
//!
//! Read as Apple writes it rather than as TTML defines it: every `begin` and `end` counts from the
//! track's start, not from its parent's, and a time takes Apple's spellings beside TTML's.
//! Whitespace folds by TTML's default rule, each run one space and each line trimmed, so a line
//! break between two words reads as their space; one between two syllables of a word splits it,
//! that being all the file says.

use std::mem;

use super::lrc::{digits, thousandths};
use melodia_core::entities::lyrics::{LyricLine, Lyrics, LyricsSource, WordStamp};
use roxmltree::{Document, Node, ParsingOptions};

/// Longest text read as TTML, refused before it is parsed: a document's whole tree is held while
/// it is read, and nothing else bounds the attributes in it.
const MAX_TTML_BYTES: usize = 512 * 1024;

/// Most nodes a document may hold. Markup packs nodes far denser than any lyrics file, so within
/// the byte cap it could still build a tree many times a sheet's.
const MAX_TTML_NODES: u32 = 32_768;

/// How far a line's elements may nest below its `p`, the walk inside a line being recursive.
const MAX_LINE_DEPTH: usize = 8;

/// `h:mm:ss`. A fourth field is TTML's frames, which need a frame rate Apple's files don't carry.
const MAX_CLOCK_FIELDS: usize = 3;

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

/// Whether `text` reads as a timed sheet, `false` for one that doesn't read.
pub(super) fn is_timed(text: &str) -> bool {
    read(text).is_ok_and(|lines| lines.iter().any(|line| line.at_ms.is_some()))
}

/// The text past a byte-order mark and the leading whitespace an XML declaration may not follow.
fn markup(text: &str) -> &str {
    text.trim_prefix('\u{feff}').trim_start_matches(is_xml_space)
}

fn read(text: &str) -> Result<Vec<LyricLine>, Error> {
    let text = markup(text);
    if text.len() > MAX_TTML_BYTES {
        return Err(Error::TooLong);
    }
    let options = ParsingOptions {
        // A DTD could declare entities to expand; refused, only XML's five and character
        // references remain.
        allow_dtd: false,
        nodes_limit: MAX_TTML_NODES,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(text, options).map_err(|e| match e {
        roxmltree::Error::NodesLimitReached => Error::TooLong,
        e => Error::Xml(e),
    })?;
    let root = document.root_element();
    if !root.has_tag_name((TTML, "tt")) {
        return Err(Error::NotTtml);
    }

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

fn time_attribute(node: Node, name: &str) -> Option<i64> {
    node.attribute(name).and_then(time_ms)
}

/// A time in milliseconds, or `None` for a spelling not read rather than a wrong time: a clock of
/// one to three fields (`15.7`, `0:15.716`, `1:02:03.456`) or a count with its metric (`15.7s`,
/// `450ms`, `1.5m`). Frames and ticks need rates Apple's files don't carry.
fn time_ms(value: &str) -> Option<i64> {
    let value = value.trim();
    match split_metric(value) {
        Some((count, metric_ms)) => offset_ms(count, metric_ms),
        None => clock_ms(value),
    }
}

/// An offset's count and its metric's length. `ms` is tried before `s`, whose strip leaves `450m`.
fn split_metric(value: &str) -> Option<(&str, i64)> {
    const METRICS: [(&str, i64); 4] = [("ms", 1), ("s", 1_000), ("m", 60_000), ("h", 3_600_000)];
    METRICS.iter().find_map(|&(metric, metric_ms)| Some((value.strip_suffix(metric)?, metric_ms)))
}

/// A count's fraction counts in its metric, so `1.5m` is 90 s.
fn offset_ms(count: &str, metric_ms: i64) -> Option<i64> {
    let (whole, fraction) = count.split_once('.').unwrap_or((count, ""));
    let part_ms = thousandths(fraction)?.checked_mul(metric_ms)? / 1_000;
    digits(whole)?.checked_mul(metric_ms)?.checked_add(part_ms)
}

fn clock_ms(value: &str) -> Option<i64> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    let mut fields = whole.split(':');
    let seconds = fields
        .by_ref()
        .take(MAX_CLOCK_FIELDS)
        .try_fold(0_i64, |sum, field| sum.checked_mul(60)?.checked_add(digits(field)?))?;
    if fields.next().is_some() {
        return None;
    }
    seconds.checked_mul(1_000)?.checked_add(thousandths(fraction)?)
}
