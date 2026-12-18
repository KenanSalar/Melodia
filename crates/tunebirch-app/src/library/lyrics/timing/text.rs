//! A row's text typed over. Each keystroke is one change, spliced into the sheet's own text so
//! that only what was typed moves and every stamp the change leaves alone keeps its word.

use std::ops::Range;

use super::Draft;
use super::sheet::{
    self, Layout, LineLayout, LineText, NodeChar, NodeText, Run, TextMap, escape_text,
};
use tunebirch_core::entities::lyrics::TRANSLATION_MARK;
use tunebirch_core::error::AppError;

impl Draft {
    /// Splices `typed` into the line at `row` as one change, `cursor` the byte the field's cursor
    /// sits at after it. Refused where the change would empty the line or a TTML word, give it a
    /// stamp or a translation, or reach past one text node of a TTML sheet.
    pub fn edit_text(&mut self, row: usize, typed: &str, cursor: usize) -> Result<(), AppError> {
        if let Some((text, layout)) = self.text_edited(row, typed, cursor)? {
            self.adopt(text, layout);
        }
        Ok(())
    }

    /// Splices `typed` over the word's own stretch of its line, as [`Self::edit_text`] splices the
    /// whole line, `cursor` the byte within the word. Refused where the line would gain or lose a
    /// word: the word's row would be gone from under the field typing in it.
    pub fn edit_word_text(
        &mut self,
        row: usize,
        word: usize,
        typed: &str,
        cursor: usize,
    ) -> Result<(), AppError> {
        let line = self.line(row)?;
        let (order, words) = (line.order, line.words.len());
        let stretch = self.word(row, word)?.shown.clone();
        let shown = &line.text.shown;
        let line_typed = [&shown[..stretch.start], typed, &shown[stretch.end..]].concat();
        let Some((text, layout)) = self.text_edited(row, &line_typed, stretch.start + cursor)?
        else {
            return Ok(());
        };
        let line = layout.lines.iter().find(|line| line.order == order);
        if line.is_none_or(|line| line.words.len() != words) {
            return Err(AppError::validation_msg(
                "Words are added or removed in their line's text",
            ));
        }
        self.adopt(text, layout);
        Ok(())
    }

    /// The text with `typed` spliced into the line at `row`, and the sheet read back from it,
    /// `None` where nothing changed.
    fn text_edited(
        &self,
        row: usize,
        typed: &str,
        cursor: usize,
    ) -> Result<Option<(String, Layout)>, AppError> {
        let line = self.line(row)?;
        let Some(edit) = TextEdit::between(&line.text.shown, typed, cursor) else {
            return Ok(None);
        };
        if typed.trim().is_empty() {
            return Err(AppError::validation_msg("A line can't be left empty"));
        }
        let is_lrc = matches!(line.text.map, TextMap::Runs(_));
        if is_lrc && edit.inserted.contains(TRANSLATION_MARK) {
            return Err(AppError::validation_msg("A translation mark can't be typed into a line"));
        }
        let splice = splice(&self.text, &line.text, &edit)?;
        let (order, word_times) = (line.order, line.word_times() - splice.dropped);

        let mut text = self.text.clone();
        text.replace_range(splice.range, &splice.with);
        let layout = sheet::layout(&text)?;
        let same_rows = layout.lines.len() == self.layout.lines.len();
        let line = layout.lines.iter().find(|line| line.order == order).filter(|_| same_rows);
        read_back(line, word_times, typed)?;
        Ok(Some((text, layout)))
    }
}

/// One change to a line's shown text: `removed` bytes at `at` replaced by `inserted`.
struct TextEdit<'a> {
    at: usize,
    removed: usize,
    inserted: &'a str,
}

impl<'a> TextEdit<'a> {
    /// The one change turning `old` into `new` that ends where `cursor` sits in `new`, so a letter
    /// typed beside its double lands on the side it was typed. `None` where nothing changed.
    fn between(old: &str, new: &'a str, cursor: usize) -> Option<Self> {
        if old == new {
            return None;
        }
        let cursor = new.floor_char_boundary(cursor.min(new.len()));
        let suffix = common_len(old.chars().rev(), new.chars().rev()).min(new.len() - cursor);
        let prefix =
            common_len(old.chars(), new.chars()).min(old.len() - suffix).min(new.len() - suffix);
        Some(Self {
            at: prefix,
            removed: old.len() - suffix - prefix,
            inserted: &new[prefix..new.len() - suffix],
        })
    }

    fn end(&self) -> usize {
        self.at + self.removed
    }
}

/// The bytes two character runs share from their start.
fn common_len(a: impl Iterator<Item = char>, b: impl Iterator<Item = char>) -> usize {
    a.zip(b).take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum()
}

/// An edit as the bytes of the whole text it replaces, and how many word stamps go with them.
struct Splice {
    range: Range<usize>,
    with: String,
    dropped: usize,
}

fn splice(text: &str, line: &LineText, edit: &TextEdit) -> Result<Splice, AppError> {
    match &line.map {
        TextMap::Runs(runs) => Ok(across_runs(runs, &line.shown, edit)),
        TextMap::Nodes(nodes) => NodeLine { text, shown: &line.shown, nodes }.splice(edit),
    }
}

/// LRC: text typed at a stamp goes in front of it, so it has no time and lights with the word
/// before. A stamp the change starts at stays where something is left for it to time, so a word
/// respelled keeps its time; one inside the change goes with it; one at its end stays.
fn across_runs(runs: &[Run], shown: &str, edit: &TextEdit) -> Splice {
    let (from, to) = (edit.at, edit.end());
    // Each stamp sits where the run after it starts.
    let stamps = || runs[1..].iter().map(|run| run.shown_at);
    let inside = stamps().filter(|&at| from < at && at < to).count();
    let at_start = stamps().filter(|&at| at == from).count();
    let timed_after = stamps().find(|&at| at >= to).unwrap_or(shown.len());
    let keeps_start = !edit.inserted.trim().is_empty() || !shown[to..timed_after].trim().is_empty();

    let (start, dropped) = if edit.removed == 0 {
        (in_front(runs, from), 0)
    } else if keeps_start {
        (past(runs, from), inside)
    } else {
        (in_front(runs, from), inside + at_start)
    };
    let end = if edit.removed == 0 { start } else { in_front(runs, to) };
    Splice { range: start..end, with: edit.inserted.to_owned(), dropped }
}

/// Where shown byte `at` is written, in front of any stamp there.
fn in_front(runs: &[Run], at: usize) -> usize {
    let index = runs.partition_point(|run| run.shown_at + run.source.len() < at);
    let run = &runs[index.min(runs.len() - 1)];
    run.source.start + (at - run.shown_at)
}

/// Where shown byte `at` is written, past any stamp there.
fn past(runs: &[Run], at: usize) -> usize {
    let run = &runs[runs.partition_point(|run| run.shown_at <= at).saturating_sub(1)];
    run.source.start + (at - run.shown_at)
}

struct NodeLine<'a> {
    text: &'a str,
    shown: &'a str,
    nodes: &'a [NodeText],
}

impl NodeLine<'_> {
    /// The change written into the one text node it falls in, what was typed escaped. Text typed
    /// at a node's edge joins the node before it.
    fn splice(&self, edit: &TextEdit) -> Result<Splice, AppError> {
        let range = if edit.removed == 0 {
            self.insertion(edit.at).map(|at| at..at)
        } else {
            self.removal(edit.at..edit.end())
        };
        let range = range.ok_or_else(|| {
            AppError::validation_msg("A TTML sheet's text is changed one word at a time")
        })?;
        Ok(Splice { range, with: escape_text(edit.inserted).into_owned(), dropped: 0 })
    }

    /// Where text typed at shown byte `at` is written: past the character before it, else ahead
    /// of the one after, whichever a node wrote.
    fn insertion(&self, at: usize) -> Option<usize> {
        let chars: Vec<NodeChar> =
            self.nodes.iter().filter_map(|node| self.chars(node)).flatten().collect();
        let source_of = |c: &NodeChar| c.source.clone();
        let before = chars.iter().find(|c| c.shown.end == at).and_then(source_of);
        let after = || chars.iter().find(|c| c.shown.start == at).and_then(source_of);
        before.map(|source| source.end).or_else(|| after().map(|source| source.start))
    }

    /// The bytes the shown range was read from, where one node wrote all of it.
    fn removal(&self, shown: Range<usize>) -> Option<Range<usize>> {
        let node = self
            .nodes
            .iter()
            .find(|node| node.shown.start <= shown.start && shown.end <= node.shown.end)?;
        let chars = self.chars(node)?;
        let removed =
            chars.iter().filter(|c| shown.start <= c.shown.start && c.shown.end <= shown.end);
        let sources: Vec<Range<usize>> =
            removed.map(|c| c.source.clone()).collect::<Option<_>>()?;
        Some(sources.first()?.start..sources.last()?.end)
    }

    fn chars(&self, node: &NodeText) -> Option<Vec<NodeChar>> {
        node.chars(self.text, self.shown)
    }
}

/// Refuses an edit the sheet read back doesn't bear out: its line gone with a row gained or lost,
/// a word time typed in or emptied away, or text that reads back other than typed, whitespace the
/// format folds aside.
fn read_back(line: Option<&LineLayout>, word_times: usize, typed: &str) -> Result<(), AppError> {
    let Some(line) = line.filter(|line| line.word_times() <= word_times) else {
        return Err(AppError::validation_msg("Times are set with the time controls, not typed"));
    };
    if !line.text.shown.split_whitespace().eq(typed.split_whitespace()) {
        return Err(AppError::validation_msg("That can't be written into the sheet as typed"));
    }
    // Past the text check: an LRC translation mark coming to part the line cuts stamps off too.
    if line.word_times() < word_times {
        return Err(AppError::validation_msg("A word can't be emptied, only respelled"));
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests/text_tests.rs"]
mod tests;
