//! A sheet as the timing editor lists it: each line the panel would draw, the time it shows, its
//! words, and where each of those times and the line's text are written. Read off the text rather
//! than the parsed sheet, which lights whole exactly the lines whose words need fixing.

use std::iter;
use std::ops::Range;

use super::ttml::NodeText;
use tunebirch_core::entities::lyrics::StampSpelling;

pub(in crate::library::lyrics) struct Layout {
    /// As the panel draws them: timed lines by time, ties in the order they were written, and each
    /// untimed line after the line written above it.
    pub(in crate::library::lyrics) lines: Vec<LineLayout>,
    /// LRC's `[offset:]`: a stamp is written that far ahead of the time the panel shows. Zero in
    /// TTML.
    pub(in crate::library::lyrics) offset_ms: i64,
}

pub(in crate::library::lyrics) struct LineLayout {
    /// Where the panel shows the line, `None` for one with no time yet.
    pub(in crate::library::lyrics) at_ms: Option<i64>,
    /// The line's place in the order the sheet was written, which settles a tie in time.
    pub(in crate::library::lyrics) order: usize,
    pub(in crate::library::lyrics) text: LineText,
    pub(in crate::library::lyrics) time: Retiming,
    /// In the order they are written, empty on a line not timed word by word.
    pub(in crate::library::lyrics) words: Vec<WordLayout>,
    /// How much later this copy sings its words than they are written: a repeated LRC line's copy
    /// other than the one they are timed from.
    pub(in crate::library::lyrics) word_shift_ms: i64,
    /// Where a word past it would light the line whole: LRC's next later stamp. `None` in TTML,
    /// whose lines may overlap.
    pub(in crate::library::lyrics) words_until_ms: Option<i64>,
}

impl LineLayout {
    pub(super) fn new(at_ms: Option<i64>, text: LineText, time: Retiming) -> Self {
        Self {
            at_ms,
            order: 0,
            text,
            time,
            words: Vec::new(),
            word_shift_ms: 0,
            words_until_ms: None,
        }
    }

    /// How many word times the line's text holds: LRC's word stamps, or TTML's timed words. A text
    /// edit may drop an LRC stamp along with its word, and is refused for any other change to them.
    pub(in crate::library::lyrics) fn word_times(&self) -> usize {
        match &self.text.map {
            TextMap::Runs(runs) => runs.len().saturating_sub(1),
            TextMap::Nodes(_) => self.words.len(),
        }
    }
}

pub(in crate::library::lyrics) struct WordLayout {
    /// As this copy sings it, `None` for a word with no time yet.
    pub(in crate::library::lyrics) at_ms: Option<i64>,
    /// Its stretch of the line's [`LineText::shown`], empty for an LRC stamp with no word after it,
    /// which ends its line.
    pub(in crate::library::lyrics) shown: Range<usize>,
    /// Zero for the sung words, then one per TTML background part. A word is held between its
    /// neighbours within its part only.
    pub(in crate::library::lyrics) part: usize,
    /// The line's first word written at the line's own time, which moves the line's time with it:
    /// moved alone, it would stop at the line's start.
    pub(in crate::library::lyrics) moves_line: bool,
    pub(in crate::library::lyrics) time: Retiming,
}

/// How a line's or a word's time is written.
pub(in crate::library::lyrics) enum Retiming {
    /// At `own`, with `carried` moving by as much: for an LRC line the word and end stamps timed
    /// from this copy, for a TTML line every time inside its `p`, for a TTML word its `end`.
    Written { own: Site, carried: Vec<Site> },
    /// An LRC line or word with no stamp, which takes `stamp` at byte `at`.
    Insertable { at: usize, stamp: NewStamp },
    /// Written where it can't be rewritten in place, or a TTML line or word with no time.
    Fixed,
}

/// A stamp the editor writes in, spelled as the sheet spells its own.
#[derive(Clone, Copy)]
pub(in crate::library::lyrics) struct NewStamp {
    pub(in crate::library::lyrics) spelling: StampSpelling,
    pub(in crate::library::lyrics) kind: StampKind,
}

#[derive(Clone, Copy)]
pub(in crate::library::lyrics) enum StampKind {
    /// `[mm:ss.xx]`, opening a line.
    Line,
    /// `<mm:ss.xx>`, before a word.
    Word,
}

impl StampKind {
    pub(super) fn brackets(self) -> (char, char) {
        match self {
            Self::Line => ('[', ']'),
            Self::Word => ('<', '>'),
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::library::lyrics) struct Site {
    /// The byte the time's spelling starts at in the whole text, which is how a walk names it.
    pub(in crate::library::lyrics) at: usize,
    /// As written, before any `[offset:]`.
    pub(in crate::library::lyrics) written_ms: i64,
}

/// A line's text as the editor's field shows it, and where each stretch of it is written.
#[derive(Clone)]
pub(in crate::library::lyrics) struct LineText {
    pub(in crate::library::lyrics) shown: String,
    pub(in crate::library::lyrics) map: TextMap,
}

#[derive(Clone)]
pub(in crate::library::lyrics) enum TextMap {
    /// LRC: the line as written between its word stamps, each shown byte the byte written. One
    /// stamp parts each run from the next.
    Runs(Vec<Run>),
    /// TTML: each text node's stretch, folded and decoded. What the reader adds round a background
    /// part is in none.
    Nodes(Vec<NodeText>),
}

#[derive(Clone)]
pub(in crate::library::lyrics) struct Run {
    pub(in crate::library::lyrics) shown_at: usize,
    pub(in crate::library::lyrics) source: Range<usize>,
}

/// A line in the order the sheet writes it. `source` is the text line or `p` it was read from, so
/// the copies of a repeated line share one.
pub(super) struct Written {
    pub(super) source: usize,
    pub(super) line: LineLayout,
}

/// [`Layout::lines`]' order, from the order the lines are written in, each line's
/// [`LineLayout::order`] set here. An untimed line follows the first copy of the timed line written
/// above it, and comes first where none is.
pub(super) fn drawn_order(written: Vec<Written>) -> Vec<LineLayout> {
    let mut leading = Vec::new();
    let mut timed: Vec<(LineLayout, Vec<LineLayout>)> = Vec::new();
    // The source of the latest timed line, and where its first copy sits in `timed`.
    let mut anchor: Option<(usize, usize)> = None;

    for (order, Written { source, mut line }) in written.into_iter().enumerate() {
        line.order = order;
        if line.at_ms.is_none() {
            match anchor {
                Some((_, index)) => timed[index].1.push(line),
                None => leading.push(line),
            }
            continue;
        }
        if anchor.is_none_or(|(anchored, _)| anchored != source) {
            anchor = Some((source, timed.len()));
        }
        timed.push((line, Vec::new()));
    }

    timed.sort_by_key(|(line, _)| (line.at_ms, line.order));
    let after_leading = timed.into_iter().flat_map(|(line, after)| iter::once(line).chain(after));
    leading.into_iter().chain(after_leading).collect()
}
