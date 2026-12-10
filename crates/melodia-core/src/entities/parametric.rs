//! Parametric filters as the DSP takes them, checked once where they enter, so a hand-edited
//! `eq.json` or an imported profile can't hand the audio thread a curve it can't run.

use std::ops::RangeInclusive;

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize};

use crate::error::describe;

/// The most filters one set holds; a set with more is refused, never cut.
pub const MAX_PARAMETRIC_FILTERS: usize = 20;

/// Not bounded by any one sample rate: a filter at or past a source's Nyquist sits out at that
/// rate, so one profile serves every rate.
pub const FREQUENCY_RANGE_HZ: RangeInclusive<f64> = 10.0..=24_000.0;

/// Wider than a profile's optimiser writes, so the bound refuses a typo rather than a curve.
pub const GAIN_RANGE_DB: RangeInclusive<f64> = -30.0..=30.0;

/// Above zero, where the filter's bandwidth term is defined.
pub const Q_RANGE: RangeInclusive<f64> = 0.05..=20.0;

/// The RBJ cookbook's shapes, which the profiles are fitted against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    Peaking,
    LowShelf,
    HighShelf,
}

/// One filter as a profile states it. Plain data; [`FilterSet`] holds only checked ones.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParametricFilter {
    pub kind: FilterKind,
    pub freq_hz: f64,
    pub gain_db: f64,
    pub q: f64,
}

impl ParametricFilter {
    /// Refuses a value outside its range, a NaN or an infinity among them.
    pub fn check(&self) -> Result<(), FilterError> {
        if !FREQUENCY_RANGE_HZ.contains(&self.freq_hz) {
            return Err(FilterError::Frequency(self.freq_hz));
        }
        if !GAIN_RANGE_DB.contains(&self.gain_db) {
            return Err(FilterError::Gain(self.gain_db));
        }
        if !Q_RANGE.contains(&self.q) {
            return Err(FilterError::Q(self.q));
        }
        Ok(())
    }

    /// With `edit` applied, a value outside its range held to the range's end. A NaN changes
    /// nothing, having no end to be held to.
    #[must_use]
    pub fn edited(self, edit: BandEdit) -> Self {
        match edit {
            BandEdit::Kind(kind) => Self { kind, ..self },
            BandEdit::Frequency(hz) => {
                Self { freq_hz: hold(hz, self.freq_hz, &FREQUENCY_RANGE_HZ), ..self }
            }
            BandEdit::Gain(db) => Self { gain_db: hold(db, self.gain_db, &GAIN_RANGE_DB), ..self },
            BandEdit::Q(q) => Self { q: hold(q, self.q, &Q_RANGE), ..self },
        }
    }
}

/// One value of a filter, as a typed edit changes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BandEdit {
    Kind(FilterKind),
    Frequency(f64),
    Gain(f64),
    Q(f64),
}

fn hold(value: f64, current: f64, range: &RangeInclusive<f64>) -> f64 {
    if value.is_nan() { current } else { value.clamp(*range.start(), *range.end()) }
}

#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
pub enum FilterError {
    #[error(
        "filter frequency {0} Hz is outside {low} to {high} Hz",
        low = FREQUENCY_RANGE_HZ.start(),
        high = FREQUENCY_RANGE_HZ.end()
    )]
    Frequency(f64),

    #[error(
        "filter gain {0} dB is outside {low} to {high} dB",
        low = GAIN_RANGE_DB.start(),
        high = GAIN_RANGE_DB.end()
    )]
    Gain(f64),

    #[error("filter Q {0} is outside {low} to {high}", low = Q_RANGE.start(), high = Q_RANGE.end())]
    Q(f64),
}

/// Up to [`MAX_PARAMETRIC_FILTERS`] filters, each in range: the only form the DSP accepts. Empty
/// is a curve that does nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Vec<ParametricFilter>")]
pub struct FilterSet(Box<[ParametricFilter]>);

impl FilterSet {
    pub fn filters(&self) -> &[ParametricFilter] {
        &self.0
    }

    /// Skips the checks, for a caller whose filters are in range by construction.
    pub(super) fn from_in_range(filters: Box<[ParametricFilter]>) -> Self {
        debug_assert!(
            filters.len() <= MAX_PARAMETRIC_FILTERS
                && filters.iter().all(|filter| filter.check().is_ok())
        );
        Self(filters)
    }
}

impl TryFrom<Vec<ParametricFilter>> for FilterSet {
    type Error = FilterSetError;

    fn try_from(filters: Vec<ParametricFilter>) -> Result<Self, FilterSetError> {
        if filters.len() > MAX_PARAMETRIC_FILTERS {
            return Err(FilterSetError::TooMany(filters.len()));
        }
        for (index, filter) in filters.iter().enumerate() {
            filter.check().map_err(|source| FilterSetError::Filter { index, source })?;
        }
        Ok(Self(filters.into_boxed_slice()))
    }
}

/// Reads a stored set as no filters when it, or a filter in it, won't read, or when it fails its
/// checks: an error here would drop every device's entries.
pub(super) fn set_or_none<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<FilterSet, D::Error> {
    let Some(filters) = StoredSet::deserialize(deserializer)?.read() else {
        log::warn!("A parametric set in eq.json won't read; it plays as none");
        return Ok(FilterSet::default());
    };
    Ok(FilterSet::try_from(filters).unwrap_or_else(|e| {
        log::warn!("A parametric set in eq.json was refused: {}", describe(&e));
        FilterSet::default()
    }))
}

/// A hand edit, or a kind a newer build writes, reads as `Unread` rather than as an error.
#[derive(Deserialize)]
#[serde(untagged)]
enum StoredSet {
    List(Vec<StoredFilter>),
    Unread(IgnoredAny),
}

impl StoredSet {
    fn read(self) -> Option<Vec<ParametricFilter>> {
        match self {
            Self::List(stored) => stored.into_iter().map(StoredFilter::read).collect(),
            Self::Unread(_) => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredFilter {
    Read(ParametricFilter),
    Unread(IgnoredAny),
}

impl StoredFilter {
    fn read(self) -> Option<ParametricFilter> {
        match self {
            Self::Read(filter) => Some(filter),
            Self::Unread(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
pub enum FilterSetError {
    #[error("{0} filters is more than the {MAX_PARAMETRIC_FILTERS} a set holds")]
    TooMany(usize),

    #[error("filter {} is out of range", .index + 1)]
    Filter { index: usize, source: FilterError },
}

/// A parametric file as read: the filters it runs, and every line it won't use.
#[derive(Clone, Debug)]
pub struct ParsedProfile {
    pub filters: FilterSet,
    pub skipped: Box<[SkippedLine]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkippedLine {
    /// From 1, as an editor counts.
    pub number: usize,
    pub text: Box<str>,
    pub reason: SkipReason,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SkipReason {
    /// A filter switched `OFF`.
    Off,
    /// A filter shape or width with no stage to run it.
    Unsupported,
    OutOfRange(FilterError),
    /// Not a line of the format, or one nothing here runs (`GraphicEQ:` among them).
    Unreadable,
}

/// A parametric file refused whole rather than applied in part.
#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
pub enum ProfileRefusal {
    #[error("the file sets one ear apart from the other")]
    OneEar,

    #[error("the file holds no filter that can run")]
    NoFilters,

    #[error(transparent)]
    Filters(#[from] FilterSetError),
}

#[cfg(test)]
#[path = "tests/parametric_tests.rs"]
mod tests;
