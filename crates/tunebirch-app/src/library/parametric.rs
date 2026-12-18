//! The parametric format `AutoEq` writes, which is Equalizer APO's: a `Preamp:` line, then a line
//! per filter. Keywords match in any case, so a hand-written file needn't copy `AutoEq`'s.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use tunebirch_core::entities::correction::CorrectionOrigin;
use tunebirch_core::entities::parametric::{
    FilterKind, FilterSet, ParametricFilter, ParsedProfile, ProfileRefusal, SkipReason, SkippedLine,
};
use tunebirch_core::error::AppError;

/// Far past a profile's size, leaving room for the comments and the graphic EQ line other tools
/// write beside the filters.
const IMPORT_MAX_BYTES: u64 = 64 * 1024;

/// Some Windows editors write one at the head of a UTF-8 file.
const BYTE_ORDER_MARK: char = '\u{feff}';

/// The peaking filter's three spellings.
const PEAKING: [&str; 3] = ["PK", "PEQ", "Modal"];

/// A file or paste as read, for the user to review before it applies.
pub struct Imported {
    pub origin: CorrectionOrigin,
    pub profile: ParsedProfile,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error(transparent)]
    Read(#[from] AppError),

    #[error("the profile is larger than {IMPORT_MAX_BYTES} bytes")]
    TooLarge,

    #[error(transparent)]
    Refused(#[from] ProfileRefusal),
}

/// Blocking.
pub fn import_file(path: &Path) -> Result<Imported, ImportError> {
    let text = read_import(path)?;
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
    Ok(Imported { origin: CorrectionOrigin::File { name }, profile: parse(&text)? })
}

pub fn import_paste(text: &str) -> Result<Imported, ImportError> {
    if !fits_import_cap(text.len()) {
        return Err(ImportError::TooLarge);
    }
    Ok(Imported { origin: CorrectionOrigin::Paste, profile: parse(text)? })
}

fn read_import(path: &Path) -> Result<String, ImportError> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(IMPORT_MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| AppError::io("the file could not be read", e))?;
    if !fits_import_cap(bytes.len()) {
        return Err(ImportError::TooLarge);
    }
    // Lossy, so a comment written in another codepage doesn't refuse the file.
    Ok(String::from_utf8_lossy_owned(bytes))
}

fn fits_import_cap(len: usize) -> bool {
    u64::try_from(len).is_ok_and(|len| len <= IMPORT_MAX_BYTES)
}

enum Line {
    Ignored,
    Filter(ParametricFilter),
    Skipped(SkipReason),
    OneEar,
}

/// Every filter a stage can run, and every other line that says something with its reason.
pub(crate) fn parse(text: &str) -> Result<ParsedProfile, ProfileRefusal> {
    let text = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
    let mut filters = Vec::new();
    let mut skipped = Vec::new();
    for (index, line) in text.lines().map(str::trim).enumerate() {
        match read_line(line) {
            Line::Ignored => {}
            Line::Filter(filter) => filters.push(filter),
            Line::Skipped(reason) => {
                skipped.push(SkippedLine { number: index + 1, text: line.into(), reason });
            }
            Line::OneEar => return Err(ProfileRefusal::OneEar),
        }
    }
    if filters.is_empty() {
        return Err(ProfileRefusal::NoFilters);
    }
    Ok(ParsedProfile {
        filters: FilterSet::try_from(filters)?,
        skipped: skipped.into_boxed_slice(),
    })
}

/// The file's `Preamp:` is ignored: the headroom comes off the curve that plays, the sliders
/// included.
fn read_line(line: &str) -> Line {
    if line.is_empty() || line.starts_with('#') {
        return Line::Ignored;
    }
    let Some((command, args)) = line.split_once(':') else {
        return Line::Skipped(SkipReason::Unreadable);
    };
    let command = command.trim();
    if is(command, "Preamp") {
        return Line::Ignored;
    }
    if is(command, "Channel") {
        return if is(args.trim(), "all") { Line::Ignored } else { Line::OneEar };
    }
    if !is_filter_command(command) {
        return Line::Skipped(SkipReason::Unreadable);
    }
    match read_filter(args) {
        Ok(filter) => Line::Filter(filter),
        Err(reason) => Line::Skipped(reason),
    }
}

/// `Filter`, bare or numbered.
fn is_filter_command(command: &str) -> bool {
    const FILTER: &str = "Filter";
    let Some(head) = command.get(..FILTER.len()) else {
        return false;
    };
    let number = command[FILTER.len()..].trim_start();
    is(head, FILTER) && number.bytes().all(|byte| byte.is_ascii_digit())
}

/// `ON <type> Fc <hz> Hz Gain <db> dB Q <q>`.
fn read_filter(args: &str) -> Result<ParametricFilter, SkipReason> {
    let tokens: Vec<&str> = args.split_whitespace().collect();
    let [state, rest @ ..] = tokens.as_slice() else {
        return Err(SkipReason::Unreadable);
    };
    if is(state, "OFF") {
        return Err(SkipReason::Off);
    }
    if !is(state, "ON") {
        return Err(SkipReason::Unreadable);
    }
    let [kind, shape @ ..] = rest else {
        return Err(SkipReason::Unreadable);
    };
    let kind = filter_kind(kind).ok_or(SkipReason::Unsupported)?;
    let filter = match shape {
        [fc_word, fc, hz, gain_word, gain, db, q_word, q]
            if is(fc_word, "Fc")
                && is(hz, "Hz")
                && is(gain_word, "Gain")
                && is(db, "dB")
                && is(q_word, "Q") =>
        {
            ParametricFilter { kind, freq_hz: number(fc)?, gain_db: number(gain)?, q: number(q)? }
        }
        _ => return Err(unread_shape(kind, shape)),
    };
    filter.check().map_err(SkipReason::OutOfRange)?;
    Ok(filter)
}

fn filter_kind(token: &str) -> Option<FilterKind> {
    if PEAKING.iter().any(|spelling| is(token, spelling)) {
        return Some(FilterKind::Peaking);
    }
    if is(token, "LSC") {
        return Some(FilterKind::LowShelf);
    }
    is(token, "HSC").then_some(FilterKind::HighShelf)
}

/// A shelf's slope where `Fc` is due, or a width in octaves, names a shape with no stage to run it,
/// where anything else is a line it can't read.
fn unread_shape(kind: FilterKind, shape: &[&str]) -> SkipReason {
    let slope = kind != FilterKind::Peaking && shape.first().is_some_and(|token| !is(token, "Fc"));
    let octaves = shape.iter().any(|token| is(token, "BW"));
    if slope || octaves { SkipReason::Unsupported } else { SkipReason::Unreadable }
}

/// Parses `inf` and `NaN` too, which the filter's own check refuses with the value named.
fn number(token: &str) -> Result<f64, SkipReason> {
    token.parse().map_err(|_| SkipReason::Unreadable)
}

fn is(token: &str, keyword: &str) -> bool {
    token.eq_ignore_ascii_case(keyword)
}

#[cfg(test)]
#[path = "tests/parametric_tests.rs"]
mod tests;
