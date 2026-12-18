//! The invariants the vocabulary carries, where a sheet's lines break, and the preference the
//! directory's answer states.

use super::*;

fn line(at_ms: Option<i64>, text: &str) -> LyricLine {
    LyricLine {
        at_ms,
        end_ms: None,
        text: text.to_owned(),
        romanization: None,
        translation: None,
        words: Vec::new(),
    }
}

/// A stamped line with one word timed at its start, the least that lights word by word.
fn word_timed(at_ms: i64, text: &str) -> LyricLine {
    LyricLine { words: vec![WordStamp { start: 0, at_ms }], ..line(Some(at_ms), text) }
}

fn split(text: &str) -> Vec<&str> {
    sheet_lines(text).collect()
}

#[test]
fn a_sheet_with_no_lines_is_no_sheet() {
    assert_eq!(Lyrics::new(Vec::new(), LyricsSource::Tag), None);
}

#[test]
fn a_sheet_of_nothing_but_blanks_is_no_sheet() {
    // A lyrics tag holding only newlines is one a tagger created and nobody filled in; drawing it
    // hands the reader a bare panel that claims to have found something.
    let blanks = vec![line(None, ""), line(None, "   \t ")];
    assert_eq!(Lyrics::new(blanks, LyricsSource::Tag), None);
}

#[test]
fn blank_lines_inside_a_sheet_are_kept() {
    // How a plain sheet spaces its verses.
    let verses = vec![line(None, "first"), line(None, ""), line(None, "second")];
    let sheet = Lyrics::new(verses, LyricsSource::Sidecar);
    assert_eq!(sheet.map(|s| s.lines.len()), Some(3));
}

#[test]
fn a_sheet_carrying_a_stamp_can_be_followed() {
    let timed = Lyrics::new(vec![line(Some(1_000), "a")], LyricsSource::Online);
    assert_eq!(timed.map(|s| s.is_synced()), Some(true));
}

#[test]
fn a_sheet_carrying_no_stamp_cannot() {
    let plain = Lyrics::new(vec![line(None, "a")], LyricsSource::Online);
    assert_eq!(plain.map(|s| s.is_synced()), Some(false));
}

#[test]
fn a_sheet_carrying_a_timed_word_can_be_followed() {
    // Read as untimed, a word-timed tag loses to any timed sheet the lookup finds.
    let words = Lyrics::new(vec![word_timed(1_000, "a")], LyricsSource::Tag);
    assert_eq!(words.map(|s| s.is_synced()), Some(true));
}

#[test]
fn a_sheet_is_timed_by_the_finest_thing_any_one_line_carries() {
    let plain = Lyrics::new(vec![line(None, "a")], LyricsSource::Tag);
    let lines = Lyrics::new(vec![line(Some(1_000), "a")], LyricsSource::Tag);
    let words =
        Lyrics::new(vec![line(Some(1_000), "a"), word_timed(2_000, "b")], LyricsSource::Tag);

    assert_eq!(
        [plain, lines, words].map(|sheet| sheet.map(|s| s.timing())),
        [Some(Timing::Plain), Some(Timing::Lines), Some(Timing::Words)]
    );
}

#[test]
fn a_lone_carriage_return_breaks_a_line() {
    // Unbroken, the whole sheet is one row and only its first line's stamps are read.
    assert_eq!(split("one\rtwo\rthree"), ["one", "two", "three"]);
}

#[test]
fn newlines_split_as_they_always_have_blank_verse_lines_included() {
    assert_eq!(split("one\n\ntwo\r\nthree"), ["one", "", "two", "three"]);
}

#[test]
fn a_carriage_return_ending_the_text_or_doubled_before_a_newline_adds_no_blank_line() {
    assert_eq!(split("one\rtwo\r"), ["one", "two"], "a closing return");
    assert_eq!(split("one\r\r\ntwo"), ["one", "two"], "a return doubled ahead of a newline");
}

#[test]
fn a_directory_answer_prefers_the_timed_sheet() {
    let answer = LyricsAnswer {
        synced: Some("[00:01.00]timed".to_owned()),
        plain: Some("untimed".to_owned()),
        instrumental: false,
    };
    assert_eq!(answer.text(), Some("[00:01.00]timed"));
}

#[test]
fn an_empty_timed_field_does_not_shadow_a_real_plain_one() {
    // Each field is judged before it is preferred. Picking the timed one and testing it afterwards
    // threw away perfectly good plain lyrics whenever the directory answered with `""`.
    let answer = LyricsAnswer {
        synced: Some("   \n ".to_owned()),
        plain: Some("untimed".to_owned()),
        instrumental: false,
    };
    assert_eq!(answer.text(), Some("untimed"));
}

#[test]
fn an_answer_with_neither_field_filled_has_no_text() {
    let answer = LyricsAnswer { synced: None, plain: None, instrumental: false };
    assert_eq!(answer.text(), None);
}

#[test]
fn an_instrumental_carries_no_text_of_its_own() {
    // The flag is the answer; there is nothing to draw and nothing to store as a sheet.
    let answer = LyricsAnswer { synced: None, plain: None, instrumental: true };
    assert_eq!(answer.text(), None);
    assert!(answer.instrumental);
}

#[test]
fn a_blank_timed_field_does_not_call_an_answer_timed() {
    // This is the branch a lookup decides a second request on, and it has to read the field the
    // way `text` will: tested for presence alone, a `""` here ends the search on an answer that
    // then hands over nothing.
    let answer = LyricsAnswer { synced: Some("   ".to_owned()), plain: None, instrumental: false };
    assert!(!answer.is_synced());
}

#[test]
fn a_filled_timed_field_does() {
    let answer = LyricsAnswer {
        synced: Some("[00:01.00]timed".to_owned()),
        plain: None,
        instrumental: false,
    };
    assert!(answer.is_synced());
}

/// Every position here is a whole millisecond, which an `f64` holds exactly.
const TOLERANCE_MS: f64 = 1e-9;

#[test]
fn an_earlier_press_adds_a_step_and_a_later_one_takes_one_away() {
    let pressed =
        [NudgeStep::Earlier, NudgeStep::Later].map(|step| Nudge::AS_WRITTEN.stepped(step));

    assert_eq!(pressed.map(Nudge::millis), [100, -100]);
}

#[test]
fn a_press_past_the_limit_holds_at_it() -> Result<(), AppError> {
    let (sooner, at_soonest) = (Nudge::try_from(9_900)?, Nudge::try_from(10_000)?);
    let (later, at_latest) = (Nudge::try_from(-9_900)?, Nudge::try_from(-10_000)?);

    assert_eq!(
        [sooner, at_soonest].map(|nudge| nudge.stepped(NudgeStep::Earlier).millis()),
        [10_000, 10_000],
        "earlier"
    );
    assert_eq!(
        [later, at_latest].map(|nudge| nudge.stepped(NudgeStep::Later).millis()),
        [-10_000, -10_000],
        "later"
    );
    Ok(())
}

#[test]
fn a_positive_nudge_reads_the_sheet_ahead_of_the_song() -> Result<(), AppError> {
    let sooner = Nudge::try_from(500)?;

    let sheet_ms = sooner.to_sheet(10_000.0);

    assert!((sheet_ms - 10_500.0).abs() < TOLERANCE_MS, "10 s into the song reads {sheet_ms} ms");
    Ok(())
}

#[test]
fn a_clicked_line_seeks_back_by_the_nudge_and_no_further_than_the_start() -> Result<(), AppError> {
    let sooner = Nudge::try_from(500)?;

    assert_eq!([10_500, 300].map(|sheet_ms| sooner.to_song(sheet_ms)), [10_000, 0]);
    Ok(())
}

/// The last row is past an `i32`, where a cast would wrap it to 500 and keep it.
#[test]
fn a_kept_nudge_reads_back_within_the_limit_and_is_refused_past_it() {
    let within = [-10_000, 10_000].map(|ms| Nudge::try_from(ms).map(Nudge::millis).ok());
    let refused = [-10_001, 10_001, 4_294_967_796]
        .map(|ms| matches!(Nudge::try_from(ms), Err(AppError::Validation { .. })));

    assert_eq!(within, [Some(-10_000), Some(10_000)]);
    assert_eq!(refused, [true; 3]);
}
