//! A keystroke spliced into the sheet's own text. Each expected sheet is the input with only what
//! was typed changed, every stamp the change leaves alone still on its word.

use super::*;
use crate::library::lyrics::timing::tests::helpers::{document, draft, saved};

/// Two words, each behind its own stamp.
const ONE_TWO: &str = "[00:01.00]<00:01.00>one <00:01.50>two";

const MISSPELT: &str = "[00:01.00]<00:01.00>helo <00:01.50>world";

/// Two TTML words, a node each and a third between them holding only their space.
fn rock_roll(rock: &str) -> String {
    document(&format!(
        r#"<p begin="1s"><span begin="1s">{rock}</span> <span begin="2s">roll</span></p>"#
    ))
}

/// The sheet once `typed` replaces the line at `row`, the field's cursor at byte `cursor`.
fn edited(text: &str, row: usize, typed: &str, cursor: usize) -> Result<String, AppError> {
    let mut draft = draft(text)?;
    draft.edit_text(row, typed, cursor)?;
    Ok(saved(&draft))
}

fn refused(edit: &Result<String, AppError>) -> bool {
    matches!(edit, Err(AppError::Validation { .. }))
}

#[test]
fn a_respelled_word_keeps_its_stamp() -> Result<(), AppError> {
    assert_eq!(edited(MISSPELT, 0, "hello world", 4)?, "[00:01.00]<00:01.00>hello <00:01.50>world");
    Ok(())
}

/// So it has no time of its own and lights with the word before.
#[test]
fn text_typed_at_a_stamp_goes_in_front_of_it() -> Result<(), AppError> {
    assert_eq!(edited(ONE_TWO, 0, "one xtwo", 5)?, "[00:01.00]<00:01.00>one x<00:01.50>two");
    Ok(())
}

/// The text reads the same whichever `l` was typed; the cursor says which side of a stamp it went.
#[test]
fn the_cursor_puts_a_letter_typed_beside_its_double_on_its_side() -> Result<(), AppError> {
    let doubled = "[00:01.00]<00:01.00>l<00:01.20>l";

    assert_eq!(edited(doubled, 0, "lll", 1)?, "[00:01.00]l<00:01.00>l<00:01.20>l", "first");
    assert_eq!(edited(doubled, 0, "lll", 2)?, "[00:01.00]<00:01.00>ll<00:01.20>l", "middle");
    assert_eq!(edited(doubled, 0, "lll", 3)?, "[00:01.00]<00:01.00>l<00:01.20>ll", "last");
    Ok(())
}

#[test]
fn a_stamp_the_removal_starts_at_stays_where_text_is_left() -> Result<(), AppError> {
    assert_eq!(edited(ONE_TWO, 0, "one o", 4)?, "[00:01.00]<00:01.00>one <00:01.50>o");
    Ok(())
}

#[test]
fn a_stamp_inside_removed_text_goes_with_it() -> Result<(), AppError> {
    assert_eq!(edited(ONE_TWO, 0, "onewo", 3)?, "[00:01.00]<00:01.00>onewo");
    Ok(())
}

#[test]
fn a_stamp_at_the_end_of_removed_text_stays() -> Result<(), AppError> {
    assert_eq!(edited(ONE_TWO, 0, "two", 0)?, "[00:01.00]<00:01.50>two");
    Ok(())
}

#[test]
fn a_typed_trailing_space_survives() -> Result<(), AppError> {
    assert_eq!(edited("[00:01.00]a\n[00:02.00]b", 0, "a ", 2)?, "[00:01.00]a \n[00:02.00]b");
    Ok(())
}

#[test]
fn a_line_cannot_be_emptied() {
    assert!(refused(&edited("[00:01.00]a\n[00:02.00]b", 0, "", 0)));
}

#[test]
fn a_caret_cannot_be_typed_into_an_lrc_line() {
    assert!(refused(&edited("[00:01.00]words", 0, "words^", 6)));
}

#[test]
fn a_stamp_cannot_be_typed_into_a_line() {
    assert!(refused(&edited(ONE_TWO, 0, "one <00:01.20>two", 14)));
}

#[test]
fn typed_markup_characters_are_escaped_in_a_ttml_node() -> Result<(), AppError> {
    assert_eq!(edited(&rock_roll("rock"), 0, "rock & roll", 6)?, rock_roll("rock &amp;"));
    Ok(())
}

#[test]
fn untouched_characters_keep_their_references() -> Result<(), AppError> {
    let line = |dont: &str| {
        document(&format!(
            r#"<p begin="1s"><span begin="1s">{dont}</span> <span begin="2s">stop</span></p>"#
        ))
    };

    assert_eq!(edited(&line("don&#39;t"), 0, "don't! stop", 6)?, line("don&#39;t!"));
    Ok(())
}

/// The span would be left no text node to type back into.
#[test]
fn a_ttml_word_cannot_be_emptied() {
    let sheet =
        document(r#"<p begin="1s"><span begin="1s">a</span> <span begin="2s">b</span></p>"#);

    assert!(refused(&edited(&sheet, 0, "a ", 2)));
}

#[test]
fn an_edit_across_two_ttml_text_nodes_is_refused() {
    assert!(refused(&edited(&rock_roll("rock"), 0, "rocoll", 3)));
}

/// The reader joins the two into one node it gives the first part's bytes, so the characters
/// shown can't all be found in the file, even where an edit lands in the part that can.
#[test]
fn a_ttml_node_joined_with_cdata_cannot_be_edited() {
    let sheet = document(r#"<p begin="1s"><span begin="1s">ab<![CDATA[cd]]></span></p>"#);

    assert!(refused(&edited(&sheet, 0, "aXbcd", 2)));
}

#[test]
fn a_word_row_respells_its_own_stretch_of_the_line() -> Result<(), AppError> {
    let mut draft = draft("[00:01.00]<00:01.00>hello <00:01.50>wrld")?;

    draft.edit_word_text(0, 1, "world", 2)?;

    assert_eq!(saved(&draft), "[00:01.00]<00:01.00>hello <00:01.50>world");
    Ok(())
}

/// A new word would leave the row being typed in under another word.
#[test]
fn a_space_typed_inside_an_lrc_word_is_refused() -> Result<(), AppError> {
    let mut draft = draft("[00:01.00]<00:01.00>one <00:01.50>world")?;

    let edit = draft.edit_word_text(0, 1, "wor ld", 4);

    assert!(matches!(edit, Err(AppError::Validation { .. })));
    Ok(())
}
