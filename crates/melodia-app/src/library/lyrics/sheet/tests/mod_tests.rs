//! A text that opens as TTML is TTML to every caller: never drawn as its markup, never moved as
//! LRC.

use super::*;

/// Laid out as a file is, so read as LRC each of its lines would be a row of lyrics.
const TTML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<tt xmlns="http://www.w3.org/ns/ttml">
  <body><div><p begin="1s">sung words</p></div></body>
</tt>
"#;

/// [`TTML`] half a second sooner.
const TTML_SOONER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<tt xmlns="http://www.w3.org/ns/ttml">
  <body><div><p begin="0.50s">sung words</p></div></body>
</tt>
"#;

/// [`TTML`] cut off mid-line, as a truncated tag write leaves it.
const CUT_OFF: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<tt xmlns="http://www.w3.org/ns/ttml">
  <body><div><p begin="1s">sung"#;

/// Each line's start and text, `None` where nothing parsed.
fn drawn(text: &str) -> Option<Vec<(Option<i64>, String)>> {
    parse(text, LyricsSource::Tag)
        .map(|sheet| sheet.lines.into_iter().map(|line| (line.at_ms, line.text)).collect())
}

#[test]
fn ttml_reads_as_its_lyrics_rather_than_its_markup() {
    assert_eq!(drawn(TTML), Some(vec![(Some(1_000), "sung words".to_owned())]));
}

#[test]
fn ttml_that_does_not_read_is_no_sheet_rather_than_its_markup() {
    // A sheet of markup would also hide every source behind it.
    assert_eq!(drawn(CUT_OFF), None);
}

/// Moved as LRC it holds no stamp, so a save would write it back as it was and drop the nudge.
#[test]
fn ttml_s_times_are_moved_as_ttml() -> Result<(), AppError> {
    assert_eq!(shifted(TTML, Nudge::try_from(500)?)?, TTML_SOONER);
    Ok(())
}
