//! A TTML sheet as the timing editor lists it: each `p` the reader draws, moved as a whole.

use roxmltree::Node;

use super::super::layout::{Layout, LineLayout, LineTime, Site, Written, drawn_order};
use super::rewrite::{is_time, site_at, written_at};
use super::time::read_time;
use super::{Error, markup, open, paragraphs, read_line, says_untimed, time_attribute};

pub(in super::super) fn layout(text: &str) -> Result<Layout, Error> {
    let markup = markup(text);
    let lead = text.len() - markup.len();
    let document = open(markup)?;
    let root = document.root_element();
    let untimed = says_untimed(root);

    let mut written = Vec::new();
    for (source, p) in paragraphs(root).enumerate() {
        let Some(line) = read_line(p)? else {
            continue;
        };
        let at_ms = line.at_ms.filter(|_| !untimed);
        let time = at_ms.map_or(LineTime::Fixed, |at_ms| line_time(p, markup, lead, at_ms));
        let order = written.len();
        written.push(Written { source, line: LineLayout { at_ms, order, text: line.text, time } });
    }
    Ok(Layout { lines: drawn_order(written), offset_ms: 0 })
}

/// Every time inside `p`, the line's own being the one the reader starts it at: the `p`'s `begin`,
/// or the first word's where it has none. Fixed where any of them can't be rewritten in place, so
/// a move never leaves part of a line behind.
fn line_time(p: Node, markup: &str, lead: usize, at_ms: i64) -> LineTime {
    let begins_itself = time_attribute(p, "begin").is_some();
    let mut own = None;
    let mut carried = Vec::new();
    for node in p.descendants() {
        for attribute in node.attributes().filter(is_time) {
            let Some(time) = read_time(attribute.value()) else {
                continue;
            };
            if written_at(markup, attribute).is_err() {
                return LineTime::Fixed;
            }
            let site = Site { at: site_at(lead, &attribute), written_ms: time.at_ms };
            let starts_line =
                attribute.name() == "begin" && time.at_ms == at_ms && (node == p || !begins_itself);
            if starts_line && own.is_none() {
                own = Some(site);
            } else {
                carried.push(site);
            }
        }
    }
    own.map_or(LineTime::Fixed, |own| LineTime::Written { own, carried })
}
