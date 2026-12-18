//! A line's time moved in the sheet's own text. Each expected sheet is the input with only the moved
//! stamps respelled: a save writes these bytes into the user's file, and a byte off anywhere else
//! is a file damaged without a word said.

use super::super::*;
use super::helpers::{document, draft, saved};
use crate::library::lyrics::{SheetPrint, TextHome};
use tunebirch_core::entities::lyrics::Nudge;
use tunebirch_testkit::random_input::{Corpus, Sweep, UNCAPPED};

const TWO_LINES: &str = "[00:01.00]a\n[00:02.00]b";

/// A chorus sung at 10 s and 30 s, its words timed from the first copy.
const CHORUS: &str = "[00:10.00][00:30.00]<00:10.00>la <00:10.50>la";

fn stepped(text: &str, row: usize, step: NudgeStep) -> Result<String, AppError> {
    let mut draft = draft(text)?;
    draft.step(row, step)?;
    Ok(saved(&draft))
}

fn typed(text: &str, row: usize, at_ms: i64) -> Result<String, AppError> {
    let mut draft = draft(text)?;
    draft.set_time(row, at_ms)?;
    Ok(saved(&draft))
}

fn texts(draft: &Draft) -> Vec<&str> {
    draft.rows().map(|row| row.text).collect()
}

#[test]
fn a_step_moves_a_line_fifty_milliseconds_and_nothing_else() -> Result<(), AppError> {
    assert_eq!(stepped(TWO_LINES, 0, NudgeStep::Later)?, "[00:01.05]a\n[00:02.00]b");
    Ok(())
}

#[test]
fn a_typed_time_is_held_at_the_next_line_s() -> Result<(), AppError> {
    assert_eq!(typed(TWO_LINES, 0, 1_999)?, "[00:01.999]a\n[00:02.00]b", "short of it");
    assert_eq!(typed(TWO_LINES, 0, 2_000)?, "[00:02.00]a\n[00:02.00]b", "on it");
    assert_eq!(typed(TWO_LINES, 0, 2_001)?, "[00:02.00]a\n[00:02.00]b", "past it");
    Ok(())
}

#[test]
fn a_typed_time_is_held_at_the_line_before_s() -> Result<(), AppError> {
    assert_eq!(typed(TWO_LINES, 1, 999)?, "[00:01.00]a\n[00:01.00]b", "short of it");
    assert_eq!(typed(TWO_LINES, 1, 1_000)?, "[00:01.00]a\n[00:01.00]b", "on it");
    assert_eq!(typed(TWO_LINES, 1, 1_001)?, "[00:01.00]a\n[00:01.001]b", "past it");
    Ok(())
}

/// Lines on one time list in the order they are written, so a tie would move `a`, written second,
/// below `b` while its field is open.
#[test]
fn a_tie_is_refused_where_it_would_list_the_lines_the_other_way_round() -> Result<(), AppError> {
    assert_eq!(typed("[00:02.00]b\n[00:01.00]a", 0, 2_000)?, "[00:02.00]b\n[00:01.999]a");
    Ok(())
}

/// Held at its neighbour, a press on a sheet running early would stamp each line at the next one's
/// old time.
#[test]
fn set_to_now_stamps_past_a_line_still_timed_out_of_place() -> Result<(), AppError> {
    let mut draft = draft("[00:01.00]a\n[00:02.00]b\n[00:03.00]c")?;

    draft.stamp(0, 2_500)?;

    assert_eq!(saved(&draft), "[00:02.50]a\n[00:02.00]b\n[00:03.00]c");
    Ok(())
}

#[test]
fn an_untimed_line_takes_a_stamp_spelled_like_the_sheet_s_first() -> Result<(), AppError> {
    assert_eq!(typed("b\n[1:05,2]a", 0, 60_000)?, "[1:00,0]b\n[1:05,2]a");
    Ok(())
}

#[test]
fn a_stamp_added_to_a_sheet_with_none_is_spelled_mm_ss_xx() -> Result<(), AppError> {
    assert_eq!(typed("a\nb", 0, 1_230)?, "[00:01.23]a\nb");
    Ok(())
}

#[test]
fn an_offset_is_added_back_as_a_stamp_is_written() -> Result<(), AppError> {
    assert_eq!(
        typed("[offset:+500]\n[00:10.00]a\n[00:12.00]b", 0, 9_000)?,
        "[offset:+500]\n[00:09.50]a\n[00:12.00]b"
    );
    Ok(())
}

/// Moved without them, its words would fall before its start and the line would light whole.
#[test]
fn a_line_carries_its_word_and_end_stamps() -> Result<(), AppError> {
    assert_eq!(
        stepped("[00:01.00]<00:01.00>a <00:01.50>b <00:02.00>\n[00:05.00]c", 0, NudgeStep::Later)?,
        "[00:01.05]<00:01.05>a <00:01.55>b <00:02.05>\n[00:05.00]c"
    );
    Ok(())
}

#[test]
fn a_blank_end_line_stays_put_when_the_line_above_moves() -> Result<(), AppError> {
    assert_eq!(
        stepped("[00:01.00]a\n[00:03.00]\n[00:05.00]c", 0, NudgeStep::Later)?,
        "[00:01.05]a\n[00:03.00]\n[00:05.00]c"
    );
    Ok(())
}

#[test]
fn the_copy_a_repeated_line_s_words_are_timed_from_carries_them() -> Result<(), AppError> {
    assert_eq!(
        stepped(CHORUS, 0, NudgeStep::Later)?,
        "[00:10.05][00:30.00]<00:10.05>la <00:10.55>la"
    );
    Ok(())
}

#[test]
fn a_later_copy_of_a_repeated_line_moves_alone() -> Result<(), AppError> {
    assert_eq!(
        stepped(CHORUS, 1, NudgeStep::Later)?,
        "[00:10.00][00:30.05]<00:10.00>la <00:10.50>la"
    );
    Ok(())
}

#[test]
fn a_ttml_line_moves_every_time_inside_its_p_in_its_own_spelling() -> Result<(), AppError> {
    let sheet = document(
        r#"<p begin="00:01.000" end="00:03.000"><span begin="1s" end="2s">a</span> <span begin="2s" end="3s">b</span></p>"#,
    );

    assert_eq!(
        stepped(&sheet, 0, NudgeStep::Later)?,
        document(
            r#"<p begin="00:01.050" end="00:03.050"><span begin="1.05s" end="2.05s">a</span> <span begin="2.05s" end="3.05s">b</span></p>"#
        )
    );
    Ok(())
}

/// Its bytes aren't its value, so a new time can't be written over them.
#[test]
fn a_ttml_time_written_through_an_entity_cannot_be_set() -> Result<(), AppError> {
    let draft = draft(&document(r#"<p begin="0:10&#46;000">a</p><p begin="0:20.000">b</p>"#))?;

    assert_eq!(draft.rows().map(|row| row.settable).collect::<Vec<_>>(), [false, true]);
    Ok(())
}

#[test]
fn a_sheet_with_no_time_to_set_is_refused() {
    let opened = draft(&document("<p>a</p>"));

    assert!(matches!(opened, Err(AppError::Validation { .. })));
}

/// The nudge `millis` kept for `text` as the panel parsed it.
fn kept_on(text: &str, millis: i64) -> Result<KeptNudge, AppError> {
    let sheet = sheet::parse(text, LyricsSource::Tag)
        .ok_or_else(|| AppError::validation_msg("the fixture must parse"))?;
    Ok(KeptNudge { print: SheetPrint::of(&sheet), nudge: Nudge::try_from(millis)? })
}

fn opened_under(text: &str, kept: KeptNudge) -> Result<Draft, AppError> {
    Draft::opened_on(LocalText { text: text.to_owned(), home: TextHome::Tag }, Some(kept))
}

const TEN_TWELVE: &str = "[00:10.00]a\n[00:12.00]b";

#[test]
fn a_kept_nudge_is_baked_into_the_draft_it_opens() -> Result<(), AppError> {
    let draft = opened_under(TEN_TWELVE, kept_on(TEN_TWELVE, 500)?)?;

    assert_eq!(saved(&draft), "[00:09.50]a\n[00:11.50]b");
    Ok(())
}

/// Written into the file, a nudge still kept would move the saved sheet a second time.
#[test]
fn a_save_forgets_the_nudge_it_baked_in() -> Result<(), AppError> {
    let draft = opened_under(TEN_TWELVE, kept_on(TEN_TWELVE, 500)?)?;

    assert!(draft.to_save().baked);
    Ok(())
}

#[test]
fn a_nudge_kept_for_another_sheet_is_left_out() -> Result<(), AppError> {
    let draft = opened_under(TEN_TWELVE, kept_on("[00:10.00]a\n[00:13.00]b", 500)?)?;

    assert_eq!(saved(&draft), TEN_TWELVE);
    Ok(())
}

#[test]
fn a_line_stepped_out_and_back_is_no_change() -> Result<(), AppError> {
    let mut draft = draft(TWO_LINES)?;

    draft.step(0, NudgeStep::Later)?;
    draft.step(0, NudgeStep::Earlier)?;

    assert!(!draft.is_edited());
    Ok(())
}

#[test]
fn an_untimed_line_lists_after_the_line_written_above_it() -> Result<(), AppError> {
    let draft = draft("[00:02.00]a\nloose\n[00:01.00]b")?;

    assert_eq!(texts(&draft), ["b", "a", "loose"]);
    Ok(())
}

/// The editor opens on text from a tag or a download, and a panic on the UI thread ends the app
/// with the draft unsaved. Each document holds what one of the splices branches on.
#[test]
fn no_edit_panics_a_sheet() {
    let corpus = Corpus {
        documents: &[
            "[ti:Song]\n[offset:+500]\n[00:01.00]<00:01.00>one <00:01.50>two <00:02.00>\nloose line\n[00:10.00][00:30.00]<00:10.00>la <00:10.50>la^gloss\n[00:20.00]\n",
            "[1:05,2]Oh <1:05,5>yeah\r\n[1:07,0]<1:07,0>안녕 <1:07,5>세계\r\nplain\r\n",
            r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><div><p begin="00:01.000" end="00:03.000"><span begin="1s" end="2s">it&#39;s</span> <span begin="2s" end="3s">rock &amp; roll</span><span ttm:role="x-bg"><span begin="2.5s" end="3s">(ooh)</span></span></p><p begin="0:10&#46;000">fixed</p><p begin="5s">ab<![CDATA[cd]]></p></div></body></tt>"#,
        ],
        tokens: &[
            "<00:01.00>",
            "[00:01.00]",
            "<",
            ">",
            "[",
            "]",
            "^",
            " ",
            "\n",
            "\r",
            "&amp;",
            "&#39;",
            "<![CDATA[x]]>",
            r#"<span begin="1s">"#,
            "</span>",
            r#" begin=""#,
            "\"",
            "\u{3000}",
            "é",
        ],
        max_bytes: UNCAPPED,
    };

    // One row per case, each edit laying the whole sheet out again.
    Sweep::default().text(&corpus, |text| {
        let Ok(mut draft) = draft(text) else { return };
        let row = draft.rows().len() / 2;
        let shown = draft.rows().nth(row).map_or_default(|line| line.text.to_owned());
        let half = &shown[..shown.floor_char_boundary(shown.len() / 2)];
        let _ = draft.edit_text(row, &format!("{shown}é"), shown.len() + 'é'.len_utf8());
        let _ = draft.edit_text(row, half, half.len());
        let _ = draft.step(row, NudgeStep::Later);
        let _ = draft.step_word(row, 0, NudgeStep::Earlier);
        let _ = draft.edit_word_text(row, 0, "x", 1);
    });
}
