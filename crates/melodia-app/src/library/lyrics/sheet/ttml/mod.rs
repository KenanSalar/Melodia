//! Apple Music's TTML lyrics, pure and IO-free.
//!
//! Read as Apple writes it rather than as TTML defines it: every `begin` and `end` counts from the
//! track's start, not from its parent's, and a time takes Apple's spellings beside TTML's.
//! Whitespace folds by TTML's default rule, each run one space and each line trimmed, so a line
//! break between two words reads as their space; one between two syllables of a word splits it,
//! that being all the file says.

mod layout;
mod rewrite;
mod text;
mod time;

use std::mem;
use std::ops::Range;

use melodia_core::entities::lyrics::{LyricLine, Lyrics, LyricsSource, WordStamp};
use roxmltree::{Document, Node, NodeId, ParsingOptions};
use time::read_time;

pub(super) use layout::layout;
pub(super) use rewrite::{retimed, shifted};
pub(in crate::library::lyrics) use text::{NodeChar, NodeText, escape_text};

/// Longest text read as TTML, refused before it is parsed: a document's whole tree is held while
/// it is read, and nothing else bounds the attributes in it.
const MAX_TTML_BYTES: usize = 512 * 1024;

/// Most nodes a document may hold. Markup packs nodes far denser than any lyrics file, so within
/// the byte cap it could still build a tree many times a sheet's.
const MAX_TTML_NODES: u32 = 32_768;

/// How far a line's elements may nest below its `p`, the walk inside a line being recursive.
const MAX_LINE_DEPTH: usize = 8;

const TTML: &str = "http://www.w3.org/ns/ttml";
const TTML_METADATA: &str = "http://www.w3.org/ns/ttml#metadata";

/// Why a text that opens as TTML yields no sheet, or no copy with its times moved.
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
    let mut lines = Vec::new();
    for p in paragraphs(root) {
        lines.extend(read_line(p)?);
    }
    Ok(if says_untimed(root) { plain(lines) } else { settle(lines) })
}

fn paragraphs<'a, 'input>(root: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    let bodies = root.children().filter(|node| node.has_tag_name((TTML, "body")));
    bodies.flat_map(|body| body.descendants()).filter(|node| node.has_tag_name((TTML, "p")))
}

/// Apple's `itunes:timing="None"`, which the file says whatever times its lines carry. Matched by
/// local name, Apple binding that prefix to more than one namespace.
fn says_untimed(root: Node) -> bool {
    root.attribute("timing").is_some_and(|timing| timing.eq_ignore_ascii_case("none"))
}

/// One `p` as a line, `None` where it holds no text.
fn read_line(p: Node) -> Result<Option<LyricLine>, Error> {
    let sung = fold_line(p)?;
    if sung.text.is_empty() {
        return Ok(None);
    }

    let at_ms = line_start(p, &sung);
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

/// A `p`'s text and words as the line reads them, its background parts after the rest.
fn fold_line(p: Node) -> Result<Folded, Error> {
    let mut sung = Folded::default();
    walk(p, 0, &mut sung)?;
    Ok(sung.with_background())
}

/// Where a line starts: its `p`'s `begin`, or its first word's where it states none.
fn line_start(p: Node, sung: &Folded) -> Option<i64> {
    time_attribute(p, "begin").or_else(|| sung.words.first().map(|word| word.at_ms))
}

/// Reads `parent`'s children into `out`, `depth` elements below the line's `p`.
fn walk(parent: Node, depth: usize, out: &mut Folded) -> Result<(), Error> {
    if depth > MAX_LINE_DEPTH {
        return Err(Error::TooDeep);
    }
    for node in parent.children() {
        if node.is_text() {
            out.push_node(node);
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
    out.begin_word(at_ms, span.id());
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
    fold: Fold,
    /// A word's `begin` and its span, waiting for its first character.
    begin_due: Option<(i64, NodeId)>,
    /// Where each written word's span and text are, for the timing editor.
    spans: Vec<SpanWord>,
    /// Where each text node's stretch of `text` was read from, for the timing editor.
    nodes: Vec<NodeText>,
}

struct SpanWord {
    span: NodeId,
    shown: Range<usize>,
    /// Zero for the sung words, then the background part it was read in.
    part: usize,
}

impl Folded {
    fn push_node(&mut self, node: Node) {
        let shown_at = self.text.len();
        let fold = self.fold;
        self.push_text(node.text().unwrap_or_default());
        self.nodes.push(NodeText { shown: shown_at..self.text.len(), source: node.range(), fold });
    }

    fn push_text(&mut self, text: &str) {
        for c in text.chars() {
            let Some(spaced) = self.fold.write(c) else { continue };
            if spaced {
                self.text.push(' ');
            }
            if let Some((at_ms, span)) = self.begin_due.take() {
                let start = self.text.len();
                self.words.push(WordStamp { start, at_ms });
                self.spans.push(SpanWord { span, shown: start..start, part: 0 });
            }
            self.text.push(c);
        }
    }

    fn push_space(&mut self) {
        self.fold.space_due = true;
    }

    fn begin_word(&mut self, at_ms: i64, span: NodeId) {
        self.begin_due = Some((at_ms, span));
    }

    /// A word that wrote no character sets no stamp and no end.
    fn end_word(&mut self, end_ms: Option<i64>) {
        let written = self.begin_due.take().is_none();
        if written {
            self.end_ms = self.end_ms.max(end_ms);
            if let Some(word) = self.spans.last_mut() {
                word.shown.end = self.text.len();
            }
        }
    }

    /// The text with each background part after it. The panel lights a row as one cut through
    /// its text, so a part sung under the line can light no sooner than the line's last word.
    fn with_background(mut self) -> Self {
        for (index, part) in mem::take(&mut self.background).into_iter().enumerate() {
            self.append(part.with_background(), index + 1);
        }
        self
    }

    /// Adds a part in parentheses unless it is already wrapped in them, each stamp raised to the
    /// one before it, and an added `(` lighting with the part's first word. Its words count as
    /// background part `number`.
    fn append(&mut self, part: Folded, number: usize) {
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
        let moved = |shown: Range<usize>| shown.start + offset..shown.end + offset;
        let spans = part.spans.into_iter();
        self.spans.extend(spans.map(|word| SpanWord {
            shown: moved(word.shown),
            part: number,
            ..word
        }));
        let nodes = part.nodes.into_iter();
        self.nodes.extend(nodes.map(|node| NodeText { shown: moved(node.shown), ..node }));

        self.text.push_str(&part.text);
        if !wrapped {
            self.text.push(')');
        }
        self.end_ms = self.end_ms.max(part.end_ms);
    }
}

/// TTML's default whitespace rule as a line is read: each run one space, written only once a
/// character follows, and none before the line's first.
#[derive(Clone, Copy, Default)]
struct Fold {
    space_due: bool,
    started: bool,
}

impl Fold {
    /// Takes `c`: `None` where it folds away, else whether a space is written ahead of it.
    fn write(&mut self, c: char) -> Option<bool> {
        if is_xml_space(c) {
            self.space_due = true;
            return None;
        }
        let spaced = mem::take(&mut self.space_due) && self.started;
        self.started = true;
        Some(spaced)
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
    node.attribute(name).and_then(read_time).map(|time| time.at_ms)
}

#[cfg(test)]
#[path = "tests/ttml_tests.rs"]
mod tests;
