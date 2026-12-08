//! A text node's stretch of a TTML line read back character by character, so an edit typed into
//! the line as the reader folds it lands on the bytes it was read from.

use std::borrow::Cow;
use std::ops::Range;

use super::Fold;

#[derive(Clone)]
pub(in crate::library::lyrics) struct NodeText {
    /// Its stretch of the line's shown text, a space carried in from before it included.
    pub(in crate::library::lyrics) shown: Range<usize>,
    /// The node's bytes: in the markup as read, in the whole text once laid out.
    pub(in crate::library::lyrics) source: Range<usize>,
    /// The whitespace rule's state as the node was reached, which its characters are replayed
    /// under.
    pub(super) fold: Fold,
}

pub(in crate::library::lyrics) struct NodeChar {
    pub(in crate::library::lyrics) shown: Range<usize>,
    /// `None` for a space carried in from whitespace before the node, which isn't its to edit.
    pub(in crate::library::lyrics) source: Option<Range<usize>>,
}

impl NodeText {
    /// The node's characters, read from `text`, the whole sheet. `None` where they don't read back
    /// to the node's stretch of `shown`: roxmltree joins text and CDATA into one node but keeps
    /// only the first part's range.
    pub(in crate::library::lyrics) fn chars(
        &self,
        text: &str,
        shown: &str,
    ) -> Option<Vec<NodeChar>> {
        let raw = text.get(self.source.clone())?;
        let mut fold = self.fold;
        let mut carried = fold.space_due;
        // The node's own whitespace waiting to be written as a space.
        let mut run: Option<Range<usize>> = None;
        let mut written = String::with_capacity(self.shown.len());
        let mut chars = Vec::with_capacity(self.shown.len());
        for (c, bytes) in decoded(raw)? {
            let bytes = self.source.start + bytes.start..self.source.start + bytes.end;
            let Some(spaced) = fold.write(c) else {
                if !carried {
                    run = Some(run.map_or(bytes.clone(), |run| run.start..bytes.end));
                }
                continue;
            };
            if spaced {
                let at = self.shown.start + written.len();
                chars.push(NodeChar { shown: at..at + 1, source: run.take() });
                written.push(' ');
            }
            run = None;
            carried = false;
            let at = self.shown.start + written.len();
            chars.push(NodeChar { shown: at..at + c.len_utf8(), source: Some(bytes) });
            written.push(c);
        }
        (shown.get(self.shown.clone())? == written).then_some(chars)
    }
}

/// `text` as a text node writes it: the characters markup would take, as references.
pub(in crate::library::lyrics) fn escape_text(text: &str) -> Cow<'_, str> {
    if !text.contains(['&', '<', '>']) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + "&amp;".len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

/// `raw`'s characters as XML reads them, each with the bytes it is written in: a reference
/// decoded, a line break normalised. `None` at markup, which no text node's own bytes hold.
fn decoded(raw: &str) -> Option<Vec<(char, Range<usize>)>> {
    let mut out = Vec::with_capacity(raw.len());
    let mut at = 0;
    while let Some(c) = raw[at..].chars().next() {
        let (c, len) = match c {
            '&' => {
                let len = raw[at..].find(';')? + 1;
                (reference(&raw[at + 1..at + len - 1])?, len)
            }
            '\r' => ('\n', if raw[at + 1..].starts_with('\n') { 2 } else { 1 }),
            '<' => return None,
            c => (c, c.len_utf8()),
        };
        out.push((c, at..at + len));
        at += len;
    }
    Some(out)
}

/// The character `&name;` stands for: XML's five, or a character reference.
fn reference(name: &str) -> Option<char> {
    match name {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "amp" => Some('&'),
        "apos" => Some('\''),
        "quot" => Some('"'),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}
