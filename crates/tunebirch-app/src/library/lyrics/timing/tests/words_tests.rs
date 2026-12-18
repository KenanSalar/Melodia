//! A word's time moved alone. Each expected sheet is the input with only the word's own stamps
//! respelled, the line's too where the word moves it.

use super::*;
use crate::library::lyrics::timing::tests::helpers::{document, draft, saved};

/// Three timed words, the last bounded by the next line at 5 s.
const THREE_WORDS: &str = "[00:01.00]<00:01.00>a <00:01.50>b <00:02.00>c\n[00:05.00]d";

/// A first word written before the line's only word stamp, so it has none.
const OH_YEAH: &str = "[00:01.00]Oh <00:01.50>yeah\n[00:05.00]x";

const CHORUS: &str = "[00:10.00][00:30.00]<00:10.00>la <00:10.50>la";

fn stepped(text: &str, row: usize, word: usize) -> Result<String, AppError> {
    let mut draft = draft(text)?;
    draft.step_word(row, word, NudgeStep::Later)?;
    Ok(saved(&draft))
}

fn typed(text: &str, row: usize, word: usize, at_ms: i64) -> Result<String, AppError> {
    let mut draft = draft(text)?;
    draft.set_word_time(row, word, at_ms)?;
    Ok(saved(&draft))
}

fn stamped(text: &str, row: usize, word: usize, at_ms: i64) -> Result<String, AppError> {
    let mut draft = draft(text)?;
    draft.stamp_word(row, word, at_ms)?;
    Ok(saved(&draft))
}

#[test]
fn a_word_steps_alone_between_its_neighbours() -> Result<(), AppError> {
    assert_eq!(
        stepped(THREE_WORDS, 0, 1)?,
        "[00:01.00]<00:01.00>a <00:01.55>b <00:02.00>c\n[00:05.00]d"
    );
    Ok(())
}

#[test]
fn a_word_is_held_at_the_next_word() -> Result<(), AppError> {
    let after = |b: &str| format!("[00:01.00]<00:01.00>a <{b}>b <00:02.00>c\n[00:05.00]d");

    assert_eq!(typed(THREE_WORDS, 0, 1, 1_999)?, after("00:01.999"), "short of it");
    assert_eq!(typed(THREE_WORDS, 0, 1, 2_000)?, after("00:02.00"), "on it");
    assert_eq!(typed(THREE_WORDS, 0, 1, 2_001)?, after("00:02.00"), "past it");
    Ok(())
}

#[test]
fn a_word_is_held_at_its_line_s_start() -> Result<(), AppError> {
    let after = |yeah: &str| format!("[00:01.00]Oh <{yeah}>yeah\n[00:05.00]x");

    assert_eq!(typed(OH_YEAH, 0, 1, 999)?, after("00:01.00"), "short of it");
    assert_eq!(typed(OH_YEAH, 0, 1, 1_000)?, after("00:01.00"), "on it");
    assert_eq!(typed(OH_YEAH, 0, 1, 1_001)?, after("00:01.001"), "past it");
    Ok(())
}

/// Moved alone, the word would stop at the line's start.
#[test]
fn a_line_s_first_word_written_at_its_time_moves_the_line_with_it() -> Result<(), AppError> {
    assert_eq!(
        stepped("[00:01.00]<00:01.00>a <00:01.50>b\n[00:05.00]c", 0, 0)?,
        "[00:01.05]<00:01.05>a <00:01.50>b\n[00:05.00]c"
    );
    Ok(())
}

/// Past the next stamp the parser lights the line whole, a blank one ending it included.
#[test]
fn a_last_word_is_held_at_the_sheet_s_next_stamp_a_blank_end_line_included() -> Result<(), AppError>
{
    assert_eq!(
        typed("[00:01.00]<00:01.00>a <00:01.50>b\n[00:02.00]\n[00:05.00]c", 0, 1, 4_000)?,
        "[00:01.00]<00:01.00>a <00:02.00>b\n[00:02.00]\n[00:05.00]c"
    );
    Ok(())
}

#[test]
fn a_word_written_out_of_order_can_be_stepped_back_into_place() -> Result<(), AppError> {
    assert_eq!(
        stepped("[00:01.00]<00:01.00>a <00:01.50>b <00:01.20>c\n[00:05.00]d", 0, 2)?,
        "[00:01.00]<00:01.00>a <00:01.50>b <00:01.25>c\n[00:05.00]d"
    );
    Ok(())
}

#[test]
fn a_word_with_no_stamp_takes_one_in_front_of_it() -> Result<(), AppError> {
    assert_eq!(typed(OH_YEAH, 0, 0, 1_200)?, "[00:01.00]<00:01.20>Oh <00:01.50>yeah\n[00:05.00]x");
    Ok(())
}

#[test]
fn an_end_stamp_lists_as_a_word_with_no_text() -> Result<(), AppError> {
    let draft = draft("[00:01.00]<00:01.00>a <00:02.00>\n[00:05.00]b")?;

    assert_eq!(draft.words(0).map(|word| word.text).collect::<Vec<_>>(), ["a", ""]);
    Ok(())
}

/// The copies share the stamps written once, so the copy at 30 s writes 20 s less than it sings.
#[test]
fn a_repeated_line_s_copy_writes_its_word_less_its_shift() -> Result<(), AppError> {
    assert_eq!(typed(CHORUS, 1, 1, 30_600)?, "[00:10.00][00:30.00]<00:10.00>la <00:10.60>la");
    Ok(())
}

/// Held only at its own next line, the copy at 30 s would write a stamp past 11 s, where the copy
/// at 10 s then lights whole.
#[test]
fn a_repeated_line_s_words_are_held_at_the_tightest_copy_s_bound() -> Result<(), AppError> {
    let sheet = "[00:10.00][00:30.00]<00:10.00>la <00:10.50>la\n[00:11.00]x\n[00:40.00]y";

    assert_eq!(
        typed(sheet, 2, 1, 35_000)?,
        "[00:10.00][00:30.00]<00:10.00>la <00:11.00>la\n[00:11.00]x\n[00:40.00]y"
    );
    Ok(())
}

#[test]
fn set_to_now_on_a_word_passes_the_words_either_side() -> Result<(), AppError> {
    assert_eq!(
        stamped(THREE_WORDS, 0, 1, 3_000)?,
        "[00:01.00]<00:01.00>a <00:03.00>b <00:02.00>c\n[00:05.00]d"
    );
    Ok(())
}

/// A word before its line's start would light the line whole.
#[test]
fn set_to_now_on_a_word_is_held_at_its_line_s_start() -> Result<(), AppError> {
    assert_eq!(
        stamped(THREE_WORDS, 0, 1, 500)?,
        "[00:01.00]<00:01.00>a <00:01.00>b <00:02.00>c\n[00:05.00]d"
    );
    Ok(())
}

#[test]
fn set_to_now_on_a_line_s_first_word_takes_the_line_with_it() -> Result<(), AppError> {
    assert_eq!(
        stamped(THREE_WORDS, 0, 0, 500)?,
        "[00:00.50]<00:00.50>a <00:01.50>b <00:02.00>c\n[00:05.00]d"
    );
    Ok(())
}

#[test]
fn a_ttml_word_carries_its_end() -> Result<(), AppError> {
    let line = |b: &str| {
        document(&format!(
            r#"<p begin="1s" end="3s"><span begin="1s" end="1.5s">a</span> <span {b}>b</span></p>"#
        ))
    };

    assert_eq!(
        stepped(&line(r#"begin="2s" end="3s""#), 0, 1)?,
        line(r#"begin="2.05s" end="3.05s""#)
    );
    Ok(())
}

/// Background vocals are sung under the line, so the sung word at 2 s doesn't hold them.
#[test]
fn a_background_word_is_held_within_its_part_only() -> Result<(), AppError> {
    let line = |ooh: &str| {
        document(&format!(
            r#"<p begin="1s"><span begin="1s">a</span> <span begin="2s">b</span><span ttm:role="x-bg"><span begin="{ooh}">ooh</span></span></p>"#
        ))
    };

    assert_eq!(typed(&line("2.5s"), 0, 2, 1_500)?, line("1.5s"));
    Ok(())
}
