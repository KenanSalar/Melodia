//! What a save expects to find on disk before it writes. A check passing a file edited outside the
//! app since it was read writes over that edit.

use super::*;

const TITLED: &str = "[ti:Song]\n[00:01.00]a";

/// [`TITLED`] retitled outside the app, its one line as it was.
const RETITLED: &str = "[ti:Other]\n[00:01.00]a";

fn on_disk(text: &str) -> LocalText {
    LocalText { text: text.to_owned(), home: TextHome::Tag }
}

fn sheet_print(text: &str) -> Result<SheetPrint, AppError> {
    let sheet = sheet::parse(text, LyricsSource::Tag)
        .ok_or_else(|| AppError::validation_msg("the fixture must parse"))?;
    Ok(SheetPrint::of(&sheet))
}

#[test]
fn a_draft_save_holds_over_the_text_it_opened_on() {
    assert!(Expected::Text(TextPrint::of(TITLED)).holds(&on_disk(TITLED)));
}

/// A draft writes its whole text, so it would put back what the outside edit changed.
#[test]
fn a_draft_save_refuses_a_file_edited_only_outside_its_lines() {
    assert!(!Expected::Text(TextPrint::of(TITLED)).holds(&on_disk(RETITLED)));
}

/// A nudge rewrites only the stamps in the file it finds, so an edit the sheet doesn't show
/// survives it.
#[test]
fn a_nudge_save_holds_over_a_file_that_reads_as_the_same_sheet() -> Result<(), AppError> {
    assert!(Expected::Sheet(sheet_print(TITLED)?).holds(&on_disk(RETITLED)));
    Ok(())
}

#[test]
fn a_nudge_save_refuses_a_file_whose_stamp_moved() -> Result<(), AppError> {
    assert!(!Expected::Sheet(sheet_print("[00:01.00]a")?).holds(&on_disk("[00:01.50]a")));
    Ok(())
}
