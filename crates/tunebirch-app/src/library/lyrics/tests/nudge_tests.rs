//! Which sheet a kept nudge applies to. Wrong one way, a nudge lands on a sheet timed for another
//! cut; wrong the other, a nudge set on this one never comes back.

use super::*;
use tunebirch_core::entities::lyrics::{LyricsSource, WordStamp};

fn line(at_ms: i64, text: &str) -> LyricLine {
    LyricLine {
        at_ms: Some(at_ms),
        end_ms: None,
        text: text.to_owned(),
        romanization: None,
        translation: None,
        words: Vec::new(),
    }
}

fn drawn_lines() -> Vec<LyricLine> {
    let words = vec![WordStamp { start: 0, at_ms: 3_000 }, WordStamp { start: 7, at_ms: 3_500 }];
    vec![line(1_000, "first line"), LyricLine { words, ..line(3_000, "second line") }]
}

fn sheet(lines: Vec<LyricLine>) -> Result<Lyrics, AppError> {
    Lyrics::new(lines, LyricsSource::Sidecar)
        .ok_or_else(|| AppError::validation_msg("the fixture must have words to draw"))
}

/// The print of [`drawn_lines`] with one change made to them.
fn print_edited(edit: impl FnOnce(&mut Vec<LyricLine>)) -> Result<SheetPrint, AppError> {
    let mut lines = drawn_lines();
    edit(&mut lines);
    Ok(SheetPrint::of(&sheet(lines)?))
}

fn kept_on(sheet: &Lyrics, millis: i64) -> Result<KeptNudge, AppError> {
    Ok(KeptNudge { print: SheetPrint::of(sheet), nudge: Nudge::try_from(millis)? })
}

fn nudge_of(outcome: &LyricsOutcome) -> Option<Nudge> {
    match outcome {
        LyricsOutcome::Sheet(sheet) => Some(sheet.nudge),
        _ => None,
    }
}

/// The panel keeps the print of the sheet it draws, romanized, and `for_track` matches the row
/// before romanizing.
#[test]
fn a_sheet_prints_the_same_with_or_without_its_romanization() -> Result<(), AppError> {
    let romanized = print_edited(|lines| lines[1].romanization = Some("sekando".to_owned()))?;

    assert_eq!(romanized, SheetPrint::of(&sheet(drawn_lines())?));
    Ok(())
}

#[test]
fn any_change_to_a_line_s_times_or_words_moves_the_print() -> Result<(), AppError> {
    let drawn = SheetPrint::of(&sheet(drawn_lines())?);
    let changed = [
        print_edited(|lines| lines[0].at_ms = Some(1_001))?,
        print_edited(|lines| lines[0].end_ms = Some(2_000))?,
        print_edited(|lines| lines[0].text.push('!'))?,
        print_edited(|lines| lines[0].translation = Some("gloss".to_owned()))?,
        print_edited(|lines| lines[1].words[1].at_ms = 3_501)?,
        print_edited(|lines| lines[1].words[1].start = 6)?,
        print_edited(|lines| lines.truncate(1))?,
    ];

    assert_eq!(changed.map(|print| print == drawn), [false; 7]);
    Ok(())
}

#[test]
fn a_kept_nudge_applies_to_the_sheet_it_was_set_on() -> Result<(), AppError> {
    let drawn = sheet(drawn_lines())?;
    let kept = kept_on(&drawn, 300)?;

    let attached = attach(LyricsOutcome::Sheet(drawn), Some(kept));

    assert_eq!(nudge_of(&attached), Some(Nudge::try_from(300)?));
    Ok(())
}

#[test]
fn a_nudge_kept_on_another_sheet_leaves_this_one_as_written() -> Result<(), AppError> {
    let replaced = sheet(vec![line(1_000, "another upload")])?;
    let kept = kept_on(&replaced, 300)?;

    let attached = attach(LyricsOutcome::Sheet(sheet(drawn_lines())?), Some(kept));

    assert_eq!(nudge_of(&attached), Some(Nudge::AS_WRITTEN));
    Ok(())
}
