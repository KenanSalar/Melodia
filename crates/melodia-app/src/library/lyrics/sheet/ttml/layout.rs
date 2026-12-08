//! A TTML sheet as the timing editor lists it: each `p` the reader draws, moved as a whole, and
//! each word span in it, moved alone.

use roxmltree::{Document, Node};

use super::super::layout::{
    Layout, LineLayout, LineText, Retiming, Site, TextMap, WordLayout, Written, drawn_order,
};
use super::rewrite::{is_time, site_at, written_at};
use super::text::NodeText;
use super::time::read_time;
use super::{
    Error, Folded, fold_line, line_start, markup, open, paragraphs, says_untimed, time_attribute,
};

pub(in super::super) fn layout(text: &str) -> Result<Layout, Error> {
    let markup = markup(text);
    let place = Place { markup, lead: text.len() - markup.len() };
    let document = open(markup)?;
    let root = document.root_element();
    let untimed = says_untimed(root);

    let mut written = Vec::new();
    for (source, p) in paragraphs(root).enumerate() {
        let sung = fold_line(p)?;
        if sung.text.is_empty() {
            continue;
        }
        let at_ms = line_start(p, &sung).filter(|_| !untimed);
        let time = at_ms.map_or(Retiming::Fixed, |at_ms| place.line_time(p, at_ms));
        let words = if untimed { Vec::new() } else { place.words(&document, &sung, &time) };
        let text = place.text(sung);
        let mut line = LineLayout::new(at_ms, text, time);
        line.words = words;
        written.push(Written { source, line });
    }
    Ok(Layout { lines: drawn_order(written), offset_ms: 0 })
}

/// Where the markup sits in the whole text, which names every byte the editor rewrites.
struct Place<'a> {
    markup: &'a str,
    lead: usize,
}

impl Place<'_> {
    /// Every time inside `p`, the line's own being the one the reader starts it at: the `p`'s
    /// `begin`, or the first word's where it has none. Fixed where any of them can't be rewritten
    /// in place, so a move never leaves part of a line behind.
    fn line_time(&self, p: Node, at_ms: i64) -> Retiming {
        let begins_itself = time_attribute(p, "begin").is_some();
        let mut own = None;
        let mut carried = Vec::new();
        for node in p.descendants() {
            for attribute in node.attributes().filter(is_time) {
                let Some(time) = read_time(attribute.value()) else {
                    continue;
                };
                if written_at(self.markup, attribute).is_err() {
                    return Retiming::Fixed;
                }
                let site = Site { at: site_at(self.lead, &attribute), written_ms: time.at_ms };
                let starts_line = attribute.name() == "begin"
                    && time.at_ms == at_ms
                    && (node == p || !begins_itself);
                if starts_line && own.is_none() {
                    own = Some(site);
                } else {
                    carried.push(site);
                }
            }
        }
        own.map_or(Retiming::Fixed, |own| Retiming::Written { own, carried })
    }

    /// Each word span the reader stamped, at its `begin` with its `end` carried.
    fn words(&self, document: &Document, sung: &Folded, line: &Retiming) -> Vec<WordLayout> {
        let mut words: Vec<WordLayout> = sung
            .spans
            .iter()
            .filter_map(|word| {
                let span = document.get_node(word.span)?;
                let begin = self.time(span, "begin")?;
                let time = match (begin, self.time(span, "end")) {
                    (TimeSite::Movable(own), None) => {
                        Retiming::Written { own, carried: Vec::new() }
                    }
                    (TimeSite::Movable(own), Some(TimeSite::Movable(end))) => {
                        Retiming::Written { own, carried: vec![end] }
                    }
                    _ => Retiming::Fixed,
                };
                Some(WordLayout {
                    at_ms: Some(begin.written_ms()),
                    text: sung.text[word.shown.clone()].to_owned(),
                    part: word.part,
                    moves_line: false,
                    time,
                })
            })
            .collect();
        if let Retiming::Written { own: line_own, .. } = line {
            couple_first(&mut words, *line_own);
        }
        words
    }

    fn time(&self, node: Node, name: &str) -> Option<TimeSite> {
        let attribute = node.attributes().filter(is_time).find(|found| found.name() == name)?;
        let time = read_time(attribute.value())?;
        if written_at(self.markup, attribute).is_err() {
            return Some(TimeSite::Stuck(time.at_ms));
        }
        Some(TimeSite::Movable(Site { at: site_at(self.lead, &attribute), written_ms: time.at_ms }))
    }

    /// The line's folded text, each node's bytes moved from the markup onto the whole text.
    fn text(&self, sung: Folded) -> LineText {
        let lead = self.lead;
        let nodes = sung.nodes.into_iter().map(|node| NodeText {
            source: node.source.start + lead..node.source.end + lead,
            ..node
        });
        LineText { shown: sung.text, map: TextMap::Nodes(nodes.collect()) }
    }
}

#[derive(Clone, Copy)]
enum TimeSite {
    Movable(Site),
    /// Read, but not written as it reads, so it can't be rewritten where it is.
    Stuck(i64),
}

impl TimeSite {
    fn written_ms(self) -> i64 {
        match self {
            Self::Movable(site) => site.written_ms,
            Self::Stuck(written_ms) => written_ms,
        }
    }
}

/// Moves the line's start with its first sung word where the two are written at one time: the
/// word moved alone would otherwise stop at the line's start. Where the `p` has no `begin` of its
/// own, the word's is the line's already.
fn couple_first(words: &mut [WordLayout], line_own: Site) {
    let Some(first) = words.first_mut().filter(|word| word.part == 0) else { return };
    let Retiming::Written { own, carried } = &mut first.time else { return };
    if own.written_ms != line_own.written_ms {
        return;
    }
    if own.at != line_own.at {
        carried.push(line_own);
    }
    first.moves_line = true;
}
