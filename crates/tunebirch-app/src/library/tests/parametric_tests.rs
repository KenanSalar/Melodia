//! The parametric format as `AutoEq` and Equalizer APO write it. A filter read wrong plays a curve
//! nobody asked for, so every line is either a filter, passed over, or listed with its reason.
//!
//! What Import reads before the review: one size cap for a file and a paste, and a file read
//! leniently, since a profile's comments are whatever its author's editor wrote.

use std::path::{Path, PathBuf};

use super::{IMPORT_MAX_BYTES, ImportError, Imported, import_file, import_paste, parse};
use tunebirch_core::entities::correction::CorrectionOrigin;
use tunebirch_core::entities::parametric::{
    FilterError, FilterKind, FilterSetError, ParametricFilter, ProfileRefusal, SkipReason,
    SkippedLine,
};
use tunebirch_testkit::random_input::{Corpus, Sweep};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A filter every case below can stand beside, so a file isn't refused for holding none.
const FILTER_LINE: &str = "Filter 1: ON PK Fc 105 Hz Gain 6.5 dB Q 0.70";

const FILTER: ParametricFilter =
    ParametricFilter { kind: FilterKind::Peaking, freq_hz: 105.0, gain_db: 6.5, q: 0.7 };

fn filters_read(text: &str) -> Result<Vec<ParametricFilter>, ProfileRefusal> {
    parse(text).map(|profile| profile.filters.filters().to_vec())
}

/// Each listed line's reason, in a file whose first line is [`FILTER_LINE`]. The numbering has a
/// test of its own.
fn listed_after_a_filter(line: &str) -> Result<Vec<SkipReason>, ProfileRefusal> {
    let profile = parse(&format!("{FILTER_LINE}\n{line}"))?;
    Ok(profile.skipped.iter().map(|listed| listed.reason).collect())
}

fn refusal(text: &str) -> Option<ProfileRefusal> {
    parse(text).err()
}

/// `PK`, `PEQ` and `Modal` are one peaking filter, and a hand-written file needn't copy `AutoEq`'s
/// case or number its filters.
#[test]
fn each_filter_spelling_reads_into_its_kind() {
    let cases = [
        ("Filter 1: ON PK Fc 105 Hz Gain 6.5 dB Q 0.70", FILTER),
        (
            "Filter: ON PEQ Fc 1000 Hz Gain -3.0 dB Q 1.41",
            ParametricFilter {
                kind: FilterKind::Peaking,
                freq_hz: 1_000.0,
                gain_db: -3.0,
                q: 1.41,
            },
        ),
        (
            "Filter 10: ON Modal Fc 60 Hz Gain 2 dB Q 4",
            ParametricFilter { kind: FilterKind::Peaking, freq_hz: 60.0, gain_db: 2.0, q: 4.0 },
        ),
        (
            "Filter 2: ON LSC Fc 105 Hz Gain 6.0 dB Q 0.70",
            ParametricFilter { kind: FilterKind::LowShelf, freq_hz: 105.0, gain_db: 6.0, q: 0.7 },
        ),
        (
            "Filter 3: ON HSC Fc 10000 Hz Gain -2.5 dB Q 0.70",
            ParametricFilter {
                kind: FilterKind::HighShelf,
                freq_hz: 10_000.0,
                gain_db: -2.5,
                q: 0.7,
            },
        ),
        (
            "filter 4: on pk fc 200 hz gain 1 db q 2",
            ParametricFilter { kind: FilterKind::Peaking, freq_hz: 200.0, gain_db: 1.0, q: 2.0 },
        ),
    ];
    for (line, expected) in cases {
        assert_eq!(filters_read(line), Ok(vec![expected]), "{line}");
    }
}

/// The review shows every line that won't run before anything applies, so a reason read
/// wrong tells the user to fix the wrong thing.
#[test]
fn each_line_it_cannot_use_is_listed_with_its_reason() {
    let cases = [
        ("Filter 2: OFF PK Fc 200 Hz Gain 3 dB Q 1", SkipReason::Off),
        ("Filter 2: ON LP Fc 18000 Hz", SkipReason::Unsupported),
        ("Filter 2: ON HP Fc 20 Hz", SkipReason::Unsupported),
        ("Filter 2: ON LS 6dB Fc 100 Hz Gain 5 dB", SkipReason::Unsupported),
        ("Filter 2: ON LSC 12.0 dB Fc 100 Hz Gain 5.0 dB", SkipReason::Unsupported),
        ("Filter 2: ON PK Fc 1000 Hz Gain 3 dB BW Oct 1.0", SkipReason::Unsupported),
        (
            "Filter 2: ON PK Fc 1000 Hz Gain 45 dB Q 1",
            SkipReason::OutOfRange(FilterError::Gain(45.0)),
        ),
        (
            "Filter 2: ON PK Fc 1000 Hz Gain 3 dB Q inf",
            SkipReason::OutOfRange(FilterError::Q(f64::INFINITY)),
        ),
        ("Filter 2: ON PK Fc 1000 Hz Gain x dB Q 1", SkipReason::Unreadable),
        ("Filter 2: ON PK Fc 1000 Hz Q 1 Gain 3 dB", SkipReason::Unreadable),
        ("Filter 2: PK Fc 1000 Hz Gain 3 dB Q 1", SkipReason::Unreadable),
        ("Filters 2: ON PK Fc 1000 Hz Gain 3 dB Q 1", SkipReason::Unreadable),
        ("Filter 2 ON PK Fc 1000 Hz Gain 3 dB Q 1", SkipReason::Unreadable),
        ("GraphicEQ: 20 -3.1; 25 -2.9", SkipReason::Unreadable),
    ];
    for (line, reason) in cases {
        assert_eq!(listed_after_a_filter(line), Ok(vec![reason]), "{line}");
    }
}

#[test]
fn a_line_that_changes_no_filter_is_passed_over() {
    let lines = ["", "   ", "# a comment", "Preamp: -6.2 dB", "Channel: all", "channel: ALL"];
    for line in lines {
        assert_eq!(listed_after_a_filter(line), Ok(Vec::new()), "{line:?}");
    }
}

#[test]
fn a_file_setting_one_ear_apart_is_refused_whole() {
    for channel in ["Channel: L", "Channel: R", "Channel: 1"] {
        let text = format!("{FILTER_LINE}\n{channel}\n{FILTER_LINE}");

        assert_eq!(refusal(&text), Some(ProfileRefusal::OneEar), "{channel}");
    }
}

fn filter_lines(count: usize) -> String {
    (1..=count)
        .map(|n| format!("Filter {n}: ON PK Fc 1000 Hz Gain 1 dB Q 1"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Cut to fit, it would play a curve its author never drew.
#[test]
fn a_file_holding_more_filters_than_a_set_is_refused_whole() {
    let cases = [(20, None), (21, Some(ProfileRefusal::Filters(FilterSetError::TooMany(21))))];
    for (count, expected) in cases {
        assert_eq!(refusal(&filter_lines(count)), expected, "{count} filters");
    }
}

/// A filter out of range is a listed line, so a file holding only that one holds none.
#[test]
fn a_file_with_no_filter_that_can_run_is_refused() {
    let cases = [
        ("nothing", ""),
        ("comments alone", "# AutoEq\nPreamp: -6 dB"),
        ("one filter out of range", "Filter 1: ON PK Fc 5 Hz Gain 3 dB Q 1"),
    ];
    for (what, text) in cases {
        assert_eq!(refusal(text), Some(ProfileRefusal::NoFilters), "{what}");
    }
}

/// Left in, the mark makes the first filter an unreadable line.
#[test]
fn a_byte_order_mark_does_not_hide_the_first_filter() {
    let text = format!("\u{feff}{FILTER_LINE}");

    assert_eq!(filters_read(&text), Ok(vec![FILTER]));
}

/// The review points the user at a line by number, so a blank or a comment above it still counts.
#[test]
fn a_listed_line_is_numbered_as_an_editor_counts_it() {
    let lines = [
        "# AutoEq",
        "",
        "Filter 1: ON PK Fc 105 Hz Gain 6.5 dB Q 0.70",
        "  Filter 2: OFF PK Fc 200 Hz Gain 3 dB Q 1",
        "",
    ];
    let expected = SkippedLine {
        number: 4,
        text: "Filter 2: OFF PK Fc 200 Hz Gain 3 dB Q 1".into(),
        reason: SkipReason::Off,
    };
    for ending in ["\n", "\r\n"] {
        let text = lines.join(ending);

        let listed = parse(&text).map(|profile| profile.skipped.to_vec());

        assert_eq!(listed.ok(), Some(vec![expected.clone()]), "{ending:?} line endings");
    }
}

/// Every kind of line a profile holds, read or listed.
const APO_PROFILE: &str = "# AutoEq
Preamp: -6.2 dB
Channel: all
Filter 1: ON PK Fc 105 Hz Gain 6.5 dB Q 0.70
Filter 2: ON LSC Fc 105 Hz Gain 6.0 dB Q 0.70
Filter 3: ON HSC Fc 10000 Hz Gain -2.5 dB Q 0.70
Filter 4: OFF PK Fc 200 Hz Gain 3 dB Q 1
Filter: ON PEQ Fc 1000 Hz Gain -3.0 dB Q 1.41
Filter 10: ON Modal Fc 60 Hz Gain 2 dB Q 4
Filter 5: ON LP Fc 18000 Hz
Filter 6: ON LS 6dB Fc 100 Hz Gain 5 dB
Filter 7: ON PK Fc 1000 Hz Gain 3 dB BW Oct 1.0
GraphicEQ: 20 -3.1; 25 -2.9
";

/// One filter padded out with a comment to exactly `len` bytes.
fn profile_of_len(len: usize) -> String {
    let header = format!("{FILTER_LINE}\n# ");
    format!("{header}{}", "x".repeat(len - header.len()))
}

/// How an import ended, as the dialog tells them apart.
fn outcome(read: &Result<Imported, ImportError>) -> &'static str {
    match read {
        Ok(_) => "read",
        Err(ImportError::TooLarge) => "too large",
        Err(ImportError::Refused(_)) => "refused",
        Err(ImportError::Read(_)) => "unread",
    }
}

fn written(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let path = dir.join(name);
    std::fs::write(&path, bytes)?;
    Ok(path)
}

#[test]
fn a_paste_is_held_to_the_import_cap() -> TestResult {
    let cap = usize::try_from(IMPORT_MAX_BYTES)?;

    let cases = [(cap, "read"), (cap + 1, "too large")];
    for (len, expected) in cases {
        assert_eq!(outcome(&import_paste(&profile_of_len(len))), expected, "{len} bytes");
    }
    Ok(())
}

#[test]
fn a_file_is_held_to_the_import_cap() -> TestResult {
    let cap = usize::try_from(IMPORT_MAX_BYTES)?;
    let dir = tempfile::tempdir()?;

    let cases = [(cap, "read"), (cap + 1, "too large")];
    for (len, expected) in cases {
        let path = written(dir.path(), "profile.txt", profile_of_len(len).as_bytes())?;

        assert_eq!(outcome(&import_file(&path)), expected, "{len} bytes");
    }
    Ok(())
}

/// A comment saved in Latin-1 is not UTF-8, and refusing the file over it would refuse filters
/// that read perfectly well.
#[test]
fn a_file_with_a_comment_in_another_codepage_is_read() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut bytes = b"# \xE9couteurs\n".to_vec();
    bytes.extend_from_slice(FILTER_LINE.as_bytes());
    let path = written(dir.path(), "latin1.txt", &bytes)?;

    assert_eq!(outcome(&import_file(&path)), "read");
    Ok(())
}

/// The card names a file's correction by the file, never by where it sat on disk.
#[test]
fn a_file_import_is_named_by_its_file_alone() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = written(dir.path(), "DT 990 Pro ParametricEQ.txt", FILTER_LINE.as_bytes())?;

    let read = import_file(&path);

    let name = match read.map(|imported| imported.origin) {
        Ok(CorrectionOrigin::File { name }) => Some(name),
        _ => None,
    };
    assert_eq!(name.as_deref(), Some("DT 990 Pro ParametricEQ.txt"));
    Ok(())
}

#[test]
fn no_pasted_profile_panics_its_import() {
    let corpus = Corpus {
        documents: &[APO_PROFILE, FILTER_LINE, "Channel: L\nFilter 1: ON PK Fc 1 Hz Gain 1 dB Q 1"],
        tokens: &[
            "Preamp:",
            "Channel:",
            "all",
            "Filter",
            "Filte",
            "Filter 1:",
            ":",
            " ON ",
            " OFF ",
            " PK ",
            " PEQ ",
            " Modal ",
            " LSC ",
            " HSC ",
            " LP ",
            " BW Oct ",
            " Fc ",
            " Hz ",
            " Gain ",
            " dB ",
            " Q ",
            "GraphicEQ:",
            "-",
            ".",
            "#",
            "\n",
            "\r\n",
        ],
        max_bytes: IMPORT_MAX_BYTES,
    };

    Sweep::default().text(&corpus, |text| {
        let _ = import_paste(text);
    });
}
