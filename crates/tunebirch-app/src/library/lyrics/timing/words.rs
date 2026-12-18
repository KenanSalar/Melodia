//! A draft's words, each moved alone: held between the words either side within its part, and its
//! line's start, or stamped where the song is.

use super::sheet::WordLayout;
use super::{Bounds, Draft, no_time_yet, settable, step_ms};
use tunebirch_core::entities::lyrics::NudgeStep;
use tunebirch_core::error::AppError;

/// One word of a line as the editor lists it.
pub struct DraftWord<'a> {
    /// As the line's copy sings it, `None` for a word with no time yet.
    pub at_ms: Option<i64>,
    /// Empty for a stamp with no word after it, which ends its line.
    pub text: &'a str,
    /// Zero for the sung words, then one per TTML background part.
    pub part: usize,
    pub settable: bool,
}

impl Draft {
    /// The words of the line at `row` in the order they are written, none for a line not timed
    /// word by word.
    pub fn words(&self, row: usize) -> impl ExactSizeIterator<Item = DraftWord<'_>> {
        let (shown, words) = self
            .layout
            .lines
            .get(row)
            .map_or(("", &[][..]), |line| (&*line.text.shown, &line.words));
        words.iter().map(|word| DraftWord {
            at_ms: word.at_ms,
            text: &shown[word.shown.clone()],
            part: word.part,
            settable: settable(&word.time),
        })
    }

    /// Moves a word one [`super::STEP_MS`] earlier or later, as [`Self::set_word_time`] moves it.
    pub fn step_word(&mut self, row: usize, word: usize, step: NudgeStep) -> Result<(), AppError> {
        let at_ms = self.word(row, word)?.at_ms.ok_or_else(no_time_yet)?;
        self.set_word_time(row, word, at_ms + step_ms(step))
    }

    /// Moves a word to `at_ms`, held between the words either side and after its line's start. A
    /// word with no stamp takes one.
    pub fn set_word_time(&mut self, row: usize, word: usize, at_ms: i64) -> Result<(), AppError> {
        let current = self.word(row, word)?.at_ms;
        let at_ms = self.word_bounds(row, word)?.hold(at_ms, current);
        self.move_word(row, word, at_ms)
    }

    /// Moves a word to `at_ms` past the words either side, which may still be timed out of place,
    /// as a line is stamped. Only its line's start holds it, a word before it lighting the line
    /// whole, unless the word moves its line with it.
    pub fn stamp_word(&mut self, row: usize, word: usize, at_ms: i64) -> Result<(), AppError> {
        let line_start = self.line(row)?.at_ms.unwrap_or(0);
        let at_ms = if self.word(row, word)?.moves_line { at_ms } else { at_ms.max(line_start) };
        self.move_word(row, word, at_ms)
    }

    fn move_word(&mut self, row: usize, word: usize, at_ms: i64) -> Result<(), AppError> {
        // A repeated line's copy sings the words written once for every copy, shifted.
        let shift = self.line(row)?.word_shift_ms;
        let written = at_ms.saturating_add(self.layout.offset_ms).saturating_sub(shift);
        let text = self.retimed(&self.word(row, word)?.time, written)?;
        self.replace(text)
    }

    fn word_bounds(&self, row: usize, word: usize) -> Result<Bounds, AppError> {
        let line = self.line(row)?;
        let this = self.word(row, word)?;
        let in_part = |other: &&WordLayout| other.part == this.part;
        let before = line.words[..word].iter().rev().filter(in_part).find_map(|other| other.at_ms);
        let after = line.words[word + 1..].iter().filter(in_part).find_map(|other| other.at_ms);
        let line_bounds = if this.moves_line {
            self.line_bounds(row)?
        } else {
            Bounds { floor: line.at_ms, ceiling: None }
        };
        Ok(Bounds {
            floor: before.or(line_bounds.floor),
            ceiling: earliest(after.or(line.words_until_ms), line_bounds.ceiling),
        })
    }

    pub(super) fn word(&self, row: usize, word: usize) -> Result<&WordLayout, AppError> {
        let words = &self.line(row)?.words;
        words.get(word).ok_or_else(|| AppError::validation_msg("No such word"))
    }
}

fn earliest(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
#[path = "tests/words_tests.rs"]
mod tests;
