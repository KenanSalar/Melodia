//! The draft's lines, each expanded one with its words under it, as the editor's one list, and a
//! time as the editor writes and reads it.

use slint::SharedString;

use tunebirch_app::library::lyrics::timing::{Draft, DraftRow, DraftWord};
use tunebirch_core::entities::lyrics::NudgeStep;
use tunebirch_core::error::AppError;
use tunebirch_ui::TimingRow;

/// What a listed row is: a line by its row in the draft, or one of that line's words.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Listed {
    Line(usize),
    Word(usize, usize),
}

impl Listed {
    /// The draft row of the line it is, or is a word of.
    pub(super) fn row(self) -> usize {
        match self {
            Self::Line(row) | Self::Word(row, _) => row,
        }
    }

    pub(super) fn at_ms(self, draft: &Draft) -> Option<i64> {
        match self {
            Self::Line(row) => draft.rows().nth(row)?.at_ms,
            Self::Word(row, word) => draft.words(row).nth(word)?.at_ms,
        }
    }

    pub(super) fn text(self, draft: &Draft) -> Option<&str> {
        match self {
            Self::Line(row) => Some(draft.rows().nth(row)?.text),
            Self::Word(row, word) => Some(draft.words(row).nth(word)?.text),
        }
    }

    pub(super) fn step(self, draft: &mut Draft, step: NudgeStep) -> Result<(), AppError> {
        match self {
            Self::Line(row) => draft.step(row, step),
            Self::Word(row, word) => draft.step_word(row, word, step),
        }
    }

    pub(super) fn set_time(self, draft: &mut Draft, at_ms: i64) -> Result<(), AppError> {
        match self {
            Self::Line(row) => draft.set_time(row, at_ms),
            Self::Word(row, word) => draft.set_word_time(row, word, at_ms),
        }
    }

    pub(super) fn edit_text(
        self,
        draft: &mut Draft,
        typed: &str,
        cursor: usize,
    ) -> Result<(), AppError> {
        match self {
            Self::Line(row) => draft.edit_text(row, typed, cursor),
            Self::Word(row, word) => draft.edit_word_text(row, word, typed, cursor),
        }
    }
}

/// The draft's lines, each expanded one followed by its words, as entries and model rows.
pub(super) fn listing(
    draft: &Draft,
    expanded: impl Fn(usize) -> bool,
) -> (Vec<Listed>, Vec<TimingRow>) {
    let mut listed = Vec::with_capacity(draft.rows().len());
    let mut rows = Vec::with_capacity(draft.rows().len());
    for (row, line) in draft.rows().enumerate() {
        let words = draft.words(row);
        let has_words = words.len() > 0;
        let open = has_words && expanded(row);
        listed.push(Listed::Line(row));
        rows.push(line_row(line, has_words, open));
        if open {
            for (word, data) in words.enumerate() {
                listed.push(Listed::Word(row, word));
                rows.push(word_row(data));
            }
        }
    }
    (listed, rows)
}

fn line_row(
    DraftRow { at_ms, text, settable }: DraftRow<'_>,
    expandable: bool,
    expanded: bool,
) -> TimingRow {
    TimingRow {
        time: at_ms.map_or_default(spelled),
        text: text.into(),
        settable,
        depth: 0,
        expandable,
        expanded,
    }
}

fn word_row(DraftWord { at_ms, text, part, settable }: DraftWord<'_>) -> TimingRow {
    TimingRow {
        time: at_ms.map_or_default(spelled),
        text: text.into(),
        settable,
        depth: if part == 0 { 1 } else { 2 },
        expandable: false,
        expanded: false,
    }
}

/// `m:ss.cc`, or to the millisecond where a time holds one, so a time typed back as shown lands
/// where it was.
fn spelled(at_ms: i64) -> SharedString {
    let at_ms = at_ms.max(0);
    let (minutes, within) = (at_ms / 60_000, at_ms % 60_000);
    let (seconds, millis) = (within / 1000, within % 1000);
    let spelled = if millis % 10 == 0 {
        format!("{minutes}:{seconds:02}.{:02}", millis / 10)
    } else {
        format!("{minutes}:{seconds:02}.{millis:03}")
    };
    spelled.into()
}

/// A typed time: `m:ss` or bare seconds, either with a fraction after `.` or `,`. `None` for
/// anything else, seconds of 60 or more after a minute included.
pub(super) fn parsed(text: &str) -> Option<i64> {
    const MS_PER_MINUTE: i64 = 60_000;

    let text = text.trim();
    let (minutes, seconds) = match text.split_once(':') {
        Some((minutes, seconds)) => (digits(minutes)?, seconds),
        None => (0, text),
    };
    let (whole, fraction) = seconds.split_once(['.', ',']).unwrap_or((seconds, ""));
    let whole = digits(whole)?;
    if text.contains(':') && whole >= 60 {
        return None;
    }
    minutes
        .checked_mul(MS_PER_MINUTE)?
        .checked_add(whole.checked_mul(1000)?)?
        .checked_add(thousandths(fraction)?)
}

fn digits(field: &str) -> Option<i64> {
    if field.is_empty() || !field.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    field.parse().ok()
}

/// A fraction in thousandths, past the third digit dropped: the stamp holds no finer.
fn thousandths(fraction: &str) -> Option<i64> {
    if !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let padded = format!("{fraction:0<3}");
    padded.get(..3)?.parse().ok()
}

#[cfg(test)]
#[path = "tests/rows_tests.rs"]
mod tests;
