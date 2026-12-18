//! Apple's TTML as the panel gets it and as a save writes it back. A time read or written in the
//! wrong unit runs a line's highlight late, and every misread here is silent.

use super::*;
use tunebirch_core::entities::lyrics::Nudge;
use tunebirch_testkit::random_input::{Corpus, Sweep, UNCAPPED};

/// A sheet holding `lines`, its namespaces bound as Apple binds them.
fn document(lines: &str) -> String {
    format!(
        r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><div>{lines}</div></body></tt>"#
    )
}

fn sheet(lines: &str) -> Result<Vec<LyricLine>, Error> {
    let lyrics = parse(&document(lines), LyricsSource::Tag)?;
    Ok(lyrics.map_or_else(Vec::new, |lyrics| lyrics.lines))
}

/// Each line's start and text, in the order the panel draws them.
fn drawn(lines: &str) -> Result<Vec<(Option<i64>, String)>, Error> {
    Ok(sheet(lines)?.into_iter().map(|line| (line.at_ms, line.text)).collect())
}

/// A line's word stamps as `(start, at)`, a start being a byte into the line's drawn text.
type Words = Vec<(usize, i64)>;

/// Each line's text beside its word stamps, which the background rules move together.
fn sung(lines: &str) -> Result<Vec<(String, Words)>, Error> {
    Ok(sheet(lines)?
        .into_iter()
        .map(|line| (line.text, line.words.iter().map(|word| (word.start, word.at_ms)).collect()))
        .collect())
}

fn ends(lines: &str) -> Result<Vec<Option<i64>>, Error> {
    Ok(sheet(lines)?.into_iter().map(|line| line.end_ms).collect())
}

/// Where a line whose `p` begins at `begin` starts, `None` where the time doesn't read.
fn start_of(begin: &str) -> Result<Option<i64>, Error> {
    let lines = drawn(&format!(r#"<p begin="{begin}">a</p>"#))?;
    Ok(lines.first().and_then(|(at_ms, _)| *at_ms))
}

fn untimed(text: &str) -> LyricLine {
    LyricLine {
        at_ms: None,
        end_ms: None,
        text: text.to_owned(),
        romanization: None,
        translation: None,
        words: Vec::new(),
    }
}

// --- Which text is TTML ---

#[test]
fn text_opening_on_an_xml_declaration_or_a_tt_element_is_ttml() {
    assert!(is_ttml(r#"<?xml version="1.0" encoding="UTF-8"?><tt>"#), "a declaration");
    assert!(is_ttml(r#"<tt xmlns="http://www.w3.org/ns/ttml">"#), "the root itself");
    assert!(is_ttml(r#"<tt:tt xmlns:tt="http://www.w3.org/ns/ttml">"#), "a prefixed root");
    assert!(is_ttml("\u{feff}\r\n\t <tt>"), "past a byte-order mark and whitespace");
}

#[test]
fn text_opening_any_other_way_is_not_ttml() {
    assert!(!is_ttml("[00:01.00]a"), "an LRC sheet");
    assert!(!is_ttml("<3 you"), "plain words opening on an angle bracket");
    assert!(!is_ttml("words before <tt>"), "a tt element past the start");
}

// --- Documents refused ---

#[test]
fn a_document_cut_off_mid_tag_is_refused_as_not_xml() {
    let cut_off = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="1s">a</p></di"#;

    assert!(matches!(parse(cut_off, LyricsSource::Tag), Err(Error::Xml(_))));
}

#[test]
fn xml_whose_root_is_not_ttml_s_tt_is_refused() {
    // Taking every `p` by its local name would read any XHTML page as lyrics.
    let xhtml = r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><body><p>a</p></body></html>"#;
    let unbound = "<tt><body><div><p>a</p></div></body></tt>";

    assert!(matches!(parse(xhtml, LyricsSource::Tag), Err(Error::NotTtml)), "another vocabulary");
    assert!(
        matches!(parse(unbound, LyricsSource::Tag), Err(Error::NotTtml)),
        "a tt in no namespace"
    );
}

/// A readable document exactly `len` bytes long, padded with a comment.
fn padded_to(len: usize) -> String {
    let open =
        r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="1s">a</p></div></body><!--"#;
    let close = "--></tt>";
    format!("{open}{}{close}", "x".repeat(len - open.len() - close.len()))
}

#[test]
fn a_document_at_the_byte_cap_reads_and_one_byte_longer_is_refused() {
    let at_cap = parse(&padded_to(MAX_TTML_BYTES), LyricsSource::Tag);
    let past_cap = parse(&padded_to(MAX_TTML_BYTES + 1), LyricsSource::Tag);

    assert!(matches!(at_cap, Ok(Some(_))), "at the cap");
    assert!(matches!(past_cap, Err(Error::TooLong)), "a byte past it");
}

#[test]
fn a_document_past_the_node_cap_is_refused_as_too_long() {
    // Well inside the byte cap: empty elements pack a node into every few bytes.
    let spans = "<span/>".repeat(MAX_TTML_NODES as usize);
    let text = document(&format!(r#"<p begin="1s">a{spans}</p>"#));

    assert!(matches!(parse(&text, LyricsSource::Tag), Err(Error::TooLong)));
}

/// A one-line sheet whose text sits `depth` spans below its `p`.
fn nested(depth: usize) -> String {
    let (open, close) = ("<span>".repeat(depth), "</span>".repeat(depth));
    document(&format!(r#"<p begin="1s">{open}a{close}</p>"#))
}

#[test]
fn a_line_nested_to_the_depth_cap_reads_and_one_level_deeper_is_refused() {
    let at_cap = parse(&nested(MAX_LINE_DEPTH), LyricsSource::Tag);
    let past_cap = parse(&nested(MAX_LINE_DEPTH + 1), LyricsSource::Tag);

    assert!(matches!(at_cap, Ok(Some(_))), "at the cap");
    assert!(matches!(past_cap, Err(Error::TooDeep)), "a level past it");
}

#[test]
fn a_line_nested_deeper_than_a_stack_holds_is_refused_rather_than_aborting() {
    // Inside both the byte and the node cap. A reader recursing once per element overflows the
    // stack here, which aborts the player rather than panicking.
    assert!(matches!(parse(&nested(25_000), LyricsSource::Tag), Err(Error::TooDeep)));
}

// --- Times ---

#[test]
fn a_clock_time_reads_with_one_two_or_three_fields() -> Result<(), Error> {
    // Apple writes all three; TTML's own grammar has only the last.
    assert_eq!(start_of("15.716")?, Some(15_716), "seconds");
    assert_eq!(start_of("1:15.716")?, Some(75_716), "minutes and seconds");
    assert_eq!(start_of("1:02:03.456")?, Some(3_723_456), "hours, minutes and seconds");
    Ok(())
}

#[test]
fn an_offset_reads_in_each_of_its_metrics() -> Result<(), Error> {
    assert_eq!(start_of("15s")?, Some(15_000));
    assert_eq!(start_of("450ms")?, Some(450), "milliseconds, not minutes followed by an s");
    assert_eq!(start_of("2m")?, Some(120_000));
    assert_eq!(start_of("1h")?, Some(3_600_000));
    Ok(())
}

#[test]
fn an_offset_s_fraction_counts_in_its_metric() -> Result<(), Error> {
    assert_eq!(start_of("1.5m")?, Some(90_000), "a minute and a half");
    assert_eq!(start_of("15.7s")?, Some(15_700));
    assert_eq!(start_of("250.5ms")?, Some(250), "finer than a stamp holds");
    Ok(())
}

#[test]
fn frames_and_ticks_read_as_no_time() -> Result<(), Error> {
    // Both count at rates a document has to declare, which Apple's files don't.
    assert_eq!(start_of("00:00:15:12")?, None, "a clock's fourth field");
    assert_eq!(start_of("12f")?, None, "a frame count");
    assert_eq!(start_of("100t")?, None, "a tick count");
    Ok(())
}

#[test]
fn a_spelling_outside_both_grammars_reads_as_no_time() -> Result<(), Error> {
    assert_eq!(start_of("-1.5s")?, None, "a sign");
    assert_eq!(start_of("1:02.5s")?, None, "a metric after a clock");
    assert_eq!(start_of("")?, None, "nothing");
    Ok(())
}

#[test]
fn the_last_millisecond_an_i64_holds_is_a_time_and_the_next_is_not() -> Result<(), Error> {
    assert_eq!(start_of("9223372036854775.807")?, Some(i64::MAX));
    assert_eq!(start_of("9223372036854775.808")?, None);
    Ok(())
}

#[test]
fn a_count_whose_metric_overflows_milliseconds_is_no_time() -> Result<(), Error> {
    // The most whole hours an i64 of milliseconds holds, and one more.
    assert_eq!(start_of("2562047788015h")?, Some(9_223_372_036_854_000_000));
    assert_eq!(start_of("2562047788016h")?, None);
    Ok(())
}

// --- Lines ---

#[test]
fn every_p_in_the_body_is_a_line_in_time_order_whatever_div_holds_it() -> Result<(), Error> {
    let lines = r#"<div><p begin="5s">second</p></div><div><p begin="1s">first</p></div>"#;

    assert_eq!(
        drawn(lines)?,
        vec![(Some(1_000), "first".to_owned()), (Some(5_000), "second".to_owned())]
    );
    Ok(())
}

#[test]
fn a_line_with_no_begin_starts_at_its_first_word() -> Result<(), Error> {
    assert_eq!(
        drawn(r#"<p>Oh <span begin="2.5s">yeah</span></p>"#)?,
        vec![(Some(2_500), "Oh yeah".to_owned())]
    );
    Ok(())
}

#[test]
fn a_line_with_no_text_is_dropped() -> Result<(), Error> {
    // The panel would centre on it as on any line.
    let lines = r#"<p begin="1s"> <span begin="1s"></span> </p><p begin="2s">words</p>"#;

    assert_eq!(drawn(lines)?, vec![(Some(2_000), "words".to_owned())]);
    Ok(())
}

#[test]
fn a_sheet_with_any_timed_line_keeps_only_those() -> Result<(), Error> {
    let lines = r#"<p begin="1s">a</p><p>stray</p><p begin="2s">b</p>"#;

    assert_eq!(drawn(lines)?, vec![(Some(1_000), "a".to_owned()), (Some(2_000), "b".to_owned())]);
    Ok(())
}

#[test]
fn a_sheet_with_no_times_reads_as_plain_lyrics_in_the_file_s_order() -> Result<(), Error> {
    assert_eq!(sheet("<p>first</p><p>second</p>")?, vec![untimed("first"), untimed("second")]);
    Ok(())
}

/// A one-line sheet whose root carries `itunes:timing="None"`, the prefix bound to `namespace`.
fn said_untimed(namespace: &str) -> String {
    format!(
        r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="{namespace}" itunes:timing="None"><body><div><p begin="1s" end="2s"><span begin="1s">a</span></p></div></body></tt>"#
    )
}

#[test]
fn a_document_saying_it_is_untimed_reads_as_plain_whatever_times_it_carries() -> Result<(), Error> {
    // Apple binds the prefix to one namespace in the files it serves and another in its guide.
    let served =
        parse(&said_untimed("http://music.apple.com/lyric-ttml-internal"), LyricsSource::Tag)?;
    let documented =
        parse(&said_untimed("http://itunes.apple.com/lyric-ttml-extensions"), LyricsSource::Tag)?;

    assert_eq!(served.map(|sheet| sheet.lines), Some(vec![untimed("a")]), "as Apple serves it");
    assert_eq!(
        documented.map(|sheet| sheet.lines),
        Some(vec![untimed("a")]),
        "as its guide has it"
    );
    Ok(())
}

// --- Whitespace ---

#[test]
fn an_indented_document_reads_as_the_same_document_on_one_line() -> Result<(), Error> {
    let one_line = r#"<p begin="1s"><span begin="1s">one</span> <span begin="1.5s">two</span></p>"#;
    let indented = "
      <p begin=\"1s\">
        <span begin=\"1s\">one</span>
        <span begin=\"1.5s\">two</span>
      </p>
    ";
    let expected = vec![("one two".to_owned(), vec![(0, 1_000), (4, 1_500)])];

    assert_eq!(sung(one_line)?, expected, "on one line");
    assert_eq!(sung(indented)?, expected, "indented");
    Ok(())
}

#[test]
fn a_br_is_a_space_between_the_words_either_side() -> Result<(), Error> {
    assert_eq!(
        drawn(r#"<p begin="1s">one<br/>two</p>"#)?,
        vec![(Some(1_000), "one two".to_owned())]
    );
    Ok(())
}

#[test]
fn a_full_width_space_is_text_rather_than_whitespace() -> Result<(), Error> {
    // XML folds its own four whitespace characters, and a Japanese sheet spaces with this one.
    let lines =
        "<p begin=\"1s\"><span begin=\"1s\">一</span>\u{3000}<span begin=\"2s\">二</span></p>";

    assert_eq!(drawn(lines)?, vec![(Some(1_000), "一\u{3000}二".to_owned())]);
    Ok(())
}

#[test]
fn an_inline_translation_or_romanization_is_not_sung() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">愛</span><span ttm:role="x-translation">love</span><span ttm:role="x-roman">ai</span></p>"#;

    assert_eq!(drawn(lines)?, vec![(Some(1_000), "愛".to_owned())]);
    Ok(())
}

// --- Words ---

#[test]
fn each_timed_span_is_a_word_stamped_at_its_first_byte() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">one</span> <span begin="1.5s">two</span></p>"#;

    assert_eq!(sung(lines)?, vec![("one two".to_owned(), vec![(0, 1_000), (4, 1_500)])]);
    Ok(())
}

#[test]
fn a_word_s_start_counts_bytes_rather_than_characters() -> Result<(), Error> {
    // The panel cuts the text at it, where a character count lights the wrong syllables.
    let lines = r#"<p begin="1s"><span begin="1s">안녕</span> <span begin="1.5s">세계</span></p>"#;

    assert_eq!(sung(lines)?, vec![("안녕 세계".to_owned(), vec![(0, 1_000), (7, 1_500)])]);
    Ok(())
}

#[test]
fn syllables_with_nothing_between_them_read_as_one_word_lit_in_turn() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">Hel</span><span begin="1.2s">lo</span></p>"#;

    assert_eq!(sung(lines)?, vec![("Hello".to_owned(), vec![(0, 1_000), (3, 1_200)])]);
    Ok(())
}

#[test]
fn a_timed_span_holding_no_timed_span_is_one_word_whatever_its_text() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">two <span>words</span></span></p>"#;

    assert_eq!(sung(lines)?, vec![("two words".to_owned(), vec![(0, 1_000)])]);
    Ok(())
}

#[test]
fn a_timed_span_holding_timed_spans_gives_way_to_them() -> Result<(), Error> {
    // Its own text ahead of them lights with the line rather than on its begin.
    let lines = r#"<p begin="1s"><span begin="1s">oh <span begin="1.2s">one</span> <span begin="1.5s">two</span></span></p>"#;

    assert_eq!(sung(lines)?, vec![("oh one two".to_owned(), vec![(3, 1_200), (7, 1_500)])]);
    Ok(())
}

#[test]
fn a_span_whose_begin_does_not_read_keeps_its_text_untimed() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">one</span> <span begin="12f">two</span></p>"#;

    assert_eq!(sung(lines)?, vec![("one two".to_owned(), vec![(0, 1_000)])]);
    Ok(())
}

// --- Which word times light a line ---

#[test]
fn words_out_of_order_light_their_line_whole() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">a</span> <span begin="1.5s">b</span> <span begin="1.2s">c</span></p>"#;

    assert_eq!(sung(lines)?, vec![("a b c".to_owned(), Vec::new())]);
    Ok(())
}

#[test]
fn two_words_on_one_instant_are_in_order() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">a</span> <span begin="1s">b</span></p>"#;

    assert_eq!(sung(lines)?, vec![("a b".to_owned(), vec![(0, 1_000), (2, 1_000)])]);
    Ok(())
}

#[test]
fn a_line_s_first_word_may_fall_on_its_begin_and_not_before_it() -> Result<(), Error> {
    let on = r#"<p begin="1s"><span begin="1s">a</span></p>"#;
    let before = r#"<p begin="1s"><span begin="0.999s">a</span></p>"#;

    assert_eq!(sung(on)?, vec![("a".to_owned(), vec![(0, 1_000)])], "on the line's begin");
    assert_eq!(sung(before)?, vec![("a".to_owned(), Vec::new())], "a millisecond before it");
    Ok(())
}

#[test]
fn a_line_s_words_may_run_past_the_next_line_s_start() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">a</span> <span begin="3s">b</span></p><p begin="2s">c</p>"#;

    assert_eq!(
        sung(lines)?,
        vec![("a b".to_owned(), vec![(0, 1_000), (2, 3_000)]), ("c".to_owned(), Vec::new())]
    );
    Ok(())
}

// --- Ends ---

#[test]
fn a_line_ends_at_its_own_end_over_its_words() -> Result<(), Error> {
    assert_eq!(
        ends(r#"<p begin="1s" end="4s"><span begin="1s" end="2s">a</span></p>"#)?,
        vec![Some(4_000)]
    );
    Ok(())
}

#[test]
fn a_line_with_no_end_of_its_own_ends_at_its_latest_word_s_end() -> Result<(), Error> {
    // A note held over the next word ends after it.
    let lines = r#"<p begin="1s"><span begin="1s" end="3s">held</span> <span begin="1.5s" end="2s">short</span></p>"#;

    assert_eq!(ends(lines)?, vec![Some(3_000)]);
    Ok(())
}

#[test]
fn a_word_with_no_text_ends_nothing() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s" end="1.5s">sung</span><span begin="2s" end="9s"> </span></p>"#;

    assert_eq!(ends(lines)?, vec![Some(1_500)]);
    Ok(())
}

#[test]
fn an_end_may_fall_on_the_last_word_and_not_before_it() -> Result<(), Error> {
    let on = r#"<p begin="1s" end="2s"><span begin="1s">a</span> <span begin="2s">b</span></p>"#;
    let before =
        r#"<p begin="1s" end="1.999s"><span begin="1s">a</span> <span begin="2s">b</span></p>"#;

    assert_eq!(ends(on)?, vec![Some(2_000)], "on the last word");
    assert_eq!(ends(before)?, vec![None], "a millisecond before it");
    Ok(())
}

#[test]
fn a_line_lit_whole_may_end_on_its_start_and_not_before_it() -> Result<(), Error> {
    assert_eq!(ends(r#"<p begin="2s" end="2s">a</p>"#)?, vec![Some(2_000)], "on its start");
    assert_eq!(ends(r#"<p begin="2s" end="1.999s">a</p>"#)?, vec![None], "a millisecond before it");
    Ok(())
}

// --- Background vocals ---

#[test]
fn background_vocals_follow_their_line_in_parentheses() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">main</span><span ttm:role="x-bg"><span begin="3s">ooh</span></span></p>"#;

    assert_eq!(drawn(lines)?, vec![(Some(1_000), "main (ooh)".to_owned())]);
    Ok(())
}

#[test]
fn background_vocals_written_ahead_of_the_line_still_follow_it() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span ttm:role="x-bg"><span begin="1s">ooh</span></span><span begin="2s">main</span></p>"#;

    assert_eq!(drawn(lines)?, vec![(Some(1_000), "main (ooh)".to_owned())]);
    Ok(())
}

#[test]
fn background_vocals_already_in_parentheses_take_no_second_pair() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">main</span><span ttm:role="x-bg"><span begin="3s">(ooh)</span></span></p>"#;

    assert_eq!(drawn(lines)?, vec![(Some(1_000), "main (ooh)".to_owned())]);
    Ok(())
}

#[test]
fn a_line_of_background_vocals_alone_is_a_line_of_its_own() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">main</span></p><p begin="3s"><span ttm:role="x-bg"><span begin="3s">ooh</span></span></p>"#;

    assert_eq!(
        sung(lines)?,
        vec![("main".to_owned(), vec![(0, 1_000)]), ("(ooh)".to_owned(), vec![(0, 3_000)])]
    );
    Ok(())
}

#[test]
fn a_background_word_sung_after_the_line_lights_on_its_time_from_its_parenthesis()
-> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">main</span><span ttm:role="x-bg"><span begin="3s">ooh</span></span></p>"#;

    assert_eq!(sung(lines)?, vec![("main (ooh)".to_owned(), vec![(0, 1_000), (5, 3_000)])]);
    Ok(())
}

#[test]
fn a_background_word_sung_under_the_line_lights_with_its_last_word() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">one</span> <span begin="2s">two</span><span ttm:role="x-bg"><span begin="1.2s">ooh</span></span></p>"#;

    assert_eq!(
        sung(lines)?,
        vec![("one two (ooh)".to_owned(), vec![(0, 1_000), (4, 2_000), (8, 2_000)])]
    );
    Ok(())
}

#[test]
fn a_background_part_timed_as_a_whole_lights_on_its_own_begin() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">main</span><span ttm:role="x-bg" begin="3s">ooh</span></p>"#;

    assert_eq!(sung(lines)?, vec![("main (ooh)".to_owned(), vec![(0, 1_000), (5, 3_000)])]);
    Ok(())
}

#[test]
fn a_background_part_timed_as_a_whole_can_end_its_line() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s" end="2s">main</span><span ttm:role="x-bg" begin="3s" end="4s">ooh</span></p>"#;

    assert_eq!(ends(lines)?, vec![Some(4_000)]);
    Ok(())
}

#[test]
fn untimed_background_vocals_are_kept() -> Result<(), Error> {
    let lines = r#"<p begin="1s"><span begin="1s">main</span><span ttm:role="x-bg">ooh</span></p>"#;

    assert_eq!(sung(lines)?, vec![("main (ooh)".to_owned(), vec![(0, 1_000)])]);
    Ok(())
}

// --- Times moved for a save ---

/// The nudge fails as an `AppError` and the shift as an [`Error`].
type ShiftResult<T> = Result<T, Box<dyn std::error::Error>>;

/// `text` as Save to file writes it under a nudge of `millis`, positive lighting lines sooner.
fn shift(text: &str, millis: i64) -> ShiftResult<String> {
    Ok(shifted(text, Nudge::try_from(millis)?)?)
}

fn begins_at(begin: &str) -> String {
    document(&format!(r#"<p begin="{begin}">a</p>"#))
}

#[test]
fn every_begin_and_end_moves_and_a_dur_stays() -> ShiftResult<()> {
    let sheet = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body dur="0:30.000"><div begin="0:10.000" end="0:20.000"><p begin="0:10.000" end="0:12.000"><span begin="0:10.000" end="0:11.000">a</span></p></div></body></tt>"#;

    assert_eq!(
        shift(sheet, 500)?,
        r#"<tt xmlns="http://www.w3.org/ns/ttml"><body dur="0:30.000"><div begin="0:09.500" end="0:19.500"><p begin="0:09.500" end="0:11.500"><span begin="0:09.500" end="0:10.500">a</span></p></div></body></tt>"#
    );
    Ok(())
}

#[test]
fn a_clock_keeps_its_fields_and_pads_only_a_field_written_padded() -> ShiftResult<()> {
    assert_eq!(shift(&begins_at("10.5"), 1_000)?, begins_at("9.5"), "seconds alone");
    assert_eq!(shift(&begins_at("00:15.716"), 500)?, begins_at("00:15.216"), "padded minutes");
    assert_eq!(shift(&begins_at("1:02:03.456"), 500)?, begins_at("1:02:02.956"), "hours");
    assert_eq!(shift(&begins_at("0:59.800"), -500)?, begins_at("1:00.300"), "a minute carried");
    Ok(())
}

#[test]
fn a_time_s_fraction_widens_only_where_the_new_time_needs_one() -> ShiftResult<()> {
    assert_eq!(shift(&begins_at("0:10"), 1_000)?, begins_at("0:09"), "whole seconds");
    assert_eq!(shift(&begins_at("0:10"), 500)?, begins_at("0:09.50"), "to hundredths");
    Ok(())
}

#[test]
fn an_offset_keeps_its_metric_where_a_count_in_it_holds_the_new_time() -> ShiftResult<()> {
    assert_eq!(shift(&begins_at("15.7s"), 500)?, begins_at("15.2s"), "seconds");
    assert_eq!(shift(&begins_at("450ms"), -200)?, begins_at("650ms"), "milliseconds");
    assert_eq!(shift(&begins_at("1.5m"), -6_000)?, begins_at("1.6m"), "minutes");
    Ok(())
}

#[test]
fn an_offset_in_minutes_falls_to_seconds_where_minutes_cannot_hold_the_new_time() -> ShiftResult<()>
{
    assert_eq!(shift(&begins_at("1.5m"), 100)?, begins_at("89.9s"));
    Ok(())
}

#[test]
fn a_time_in_frames_or_ticks_is_left_as_written() -> ShiftResult<()> {
    let line = |begin| {
        document(&format!(
            r#"<p begin="{begin}"><span begin="12f">a</span> <span begin="100t">b</span></p>"#
        ))
    };

    assert_eq!(shift(&line("0:10.000"), 500)?, line("0:09.500"));
    Ok(())
}

#[test]
fn a_time_moved_before_the_track_s_start_is_held_there() -> ShiftResult<()> {
    assert_eq!(shift(&begins_at("0:00.300"), 500)?, begins_at("0:00.000"));
    Ok(())
}

/// A save rewrites the user's own file, so only a time's own bytes may change.
#[test]
fn every_byte_but_a_time_is_written_back_as_it_was() -> ShiftResult<()> {
    let sheet = |begin| {
        format!(
            "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tt xmlns=\"http://www.w3.org/ns/ttml\">\n  <!-- begin=\"0:10.000\" -->\n  <body><div><p begin=' {begin} '>a &amp; b</p></div></body>\n</tt>\n"
        )
    };

    assert_eq!(shift(&sheet("0:10.000"), 500)?, sheet("0:09.500"));
    Ok(())
}

/// Its bytes aren't its value, so the span a new time would replace isn't the old one's.
#[test]
fn a_time_spelled_through_an_entity_refuses_the_shift() -> ShiftResult<()> {
    let shifting = shifted(&begins_at("0:10&#46;000"), Nudge::try_from(500)?);

    assert!(matches!(shifting, Err(Error::TimeNotInPlace)));
    Ok(())
}

// --- Random input ---

/// The documents cover each branch the walk takes; the tokens are what it branches on.
#[test]
fn no_ttml_document_panics_its_parse_or_its_layout() {
    let corpus = Corpus {
        documents: &[
            r#"<?xml version="1.0" encoding="UTF-8"?><tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" itunes:timing="Word" xml:lang="en"><head><metadata><ttm:agent type="person" xml:id="v1"/></metadata></head><body dur="1:02.5"><div begin="0:15.716" end="1:02.5"><p begin="0:15.716" end="0:18.2" ttm:agent="v1"><span begin="0:15.716" end="0:16.1">Hel</span><span begin="0:16.1" end="0:16.5">lo</span> <span begin="0:16.5" end="0:17">world</span><span ttm:role="x-bg"><span begin="0:17" end="0:18.2">(ooh)</span></span></p><p><span ttm:role="x-bg" begin="20.5" end="21">ahh</span></p></div></body></tt>"#,
            "\u{feff}<tt xmlns=\"http://www.w3.org/ns/ttml\" xmlns:ttm=\"http://www.w3.org/ns/ttml#metadata\">\n  <body>\n    <div>\n      <p begin=\"15.7s\" end=\"18200ms\">line<br/>one <span ttm:role=\"x-translation\">gloss</span></p>\n      <p begin=\"1:02:03.456\"><span begin=\"1.5m\">안녕</span>\u{3000}<span begin=\"12f\">세계</span></p>\n    </div>\n  </body>\n</tt>\n",
            r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://itunes.apple.com/lyric-ttml-extensions" itunes:timing="None"><body><div><p>plain</p><p begin="0s">words</p></div></body></tt>"#,
            r#"<tt:tt xmlns:tt="http://www.w3.org/ns/ttml"><tt:body><tt:div><tt:p begin="1s"><tt:span begin="1s">a</tt:span></tt:p></tt:div></tt:body></tt:tt>"#,
        ],
        tokens: &[
            r#"<span begin="1s">"#,
            r#"<span ttm:role="x-bg">"#,
            r#"<span ttm:role="x-bg" begin="2s" end="3s">"#,
            "</span>",
            r#"<p begin="0:01">"#,
            "</p>",
            "<br/>",
            r#" begin=""#,
            r#" end=""#,
            "\"",
            "9223372036854775807",
            "2562047788016h",
            "ms",
            "s",
            "m",
            "h",
            ":",
            ".",
            "-",
            "<",
            ">",
            "/",
            "(",
            ")",
            "&amp;",
            "&#x3000;",
            " ",
            "\n",
            "\u{3000}",
        ],
        max_bytes: UNCAPPED,
    };

    Sweep::default().text(&corpus, |text| {
        let _ = (parse(text, LyricsSource::Online), layout(text));
    });
}
