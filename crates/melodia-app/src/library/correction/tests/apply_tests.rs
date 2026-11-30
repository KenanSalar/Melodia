//! What Import reads before the review: one size cap for a file and a paste, and a file read
//! leniently, since a profile's comments are whatever its author's editor wrote.

use std::path::{Path, PathBuf};

use super::{IMPORT_MAX_BYTES, ImportError, Imported, import_file, import_paste};
use melodia_core::entities::correction::CorrectionOrigin;
use melodia_testkit::random_input::{Corpus, Sweep};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const FILTER_LINE: &str = "Filter 1: ON PK Fc 105 Hz Gain 6.5 dB Q 0.70";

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
fn no_pasted_profile_panics_its_import() -> TestResult {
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
        max_len: usize::try_from(IMPORT_MAX_BYTES)?,
    };

    Sweep::default().text(&corpus, |text| {
        let _ = import_paste(text);
    });
    Ok(())
}
