//! A time as the editor's field shows it and as the user types it back, which the draft then writes
//! into the sheet.

use super::*;

#[test]
fn a_typed_time_reads_minutes_and_seconds_or_bare_seconds() {
    assert_eq!(parsed("1:05.5"), Some(65_500), "minutes and seconds");
    assert_eq!(parsed("75"), Some(75_000), "bare seconds past a minute");
    assert_eq!(parsed("1:05,25"), Some(65_250), "a decimal comma");
    assert_eq!(parsed(" 0:01.2345 "), Some(1_234), "padded, a fourth digit dropped");
}

#[test]
fn sixty_seconds_after_a_minute_is_no_time() {
    assert_eq!(parsed("1:59.999"), Some(119_999), "the last millisecond of the minute");
    assert_eq!(parsed("1:60"), None, "a whole minute's worth");
}

#[test]
fn text_that_is_no_time_is_refused() {
    assert_eq!(parsed(""), None, "empty");
    assert_eq!(parsed("1:"), None, "no seconds");
    assert_eq!(parsed(":05"), None, "no minutes");
    assert_eq!(parsed("-1"), None, "signed");
    assert_eq!(parsed("1:05.x"), None, "a fraction that isn't digits");
    assert_eq!(parsed("99999999999999999999"), None, "past what a time holds");
}

#[test]
fn a_time_shows_to_the_hundredth_unless_it_holds_a_millisecond() {
    assert_eq!(spelled(61_010), "1:01.01", "hundredths");
    assert_eq!(spelled(61_005), "1:01.005", "a millisecond");
    assert_eq!(spelled(3_600_000), "60:00.00", "minutes past the hour");
    assert_eq!(spelled(-5), "0:00.00", "before the track's start");
}

#[test]
fn a_time_typed_back_as_shown_lands_where_it_was() {
    assert_eq!(parsed(&spelled(61_010)), Some(61_010), "hundredths");
    assert_eq!(parsed(&spelled(61_005)), Some(61_005), "a millisecond");
    assert_eq!(parsed(&spelled(3_600_000)), Some(3_600_000), "minutes past the hour");
}
