//! The checks a filter set passes on its way to the audio thread. A hand-edited `eq.json` and an
//! imported file both reach the DSP through these alone, and a typed value is held inside them.

use super::super::parametric::{
    BandEdit, FilterError, FilterKind, FilterSet, FilterSetError, MAX_PARAMETRIC_FILTERS,
    ParametricFilter,
};

const IN_RANGE: ParametricFilter =
    ParametricFilter { kind: FilterKind::Peaking, freq_hz: 1_000.0, gain_db: 3.0, q: 1.0 };

fn with_freq(freq_hz: f64) -> ParametricFilter {
    ParametricFilter { freq_hz, ..IN_RANGE }
}

fn with_gain(gain_db: f64) -> ParametricFilter {
    ParametricFilter { gain_db, ..IN_RANGE }
}

fn with_q(q: f64) -> ParametricFilter {
    ParametricFilter { q, ..IN_RANGE }
}

/// Which range refused the filter, `None` for none. A token rather than the error, whose `f64`
/// can be a NaN that equals nothing.
fn refused_by(filter: ParametricFilter) -> Option<&'static str> {
    match filter.check() {
        Ok(()) => None,
        Err(FilterError::Frequency(_)) => Some("frequency"),
        Err(FilterError::Gain(_)) => Some("gain"),
        Err(FilterError::Q(_)) => Some("q"),
    }
}

#[test]
fn each_range_takes_its_edges_and_refuses_the_step_past_them() {
    let cases = [
        ("lowest frequency", with_freq(10.0), None),
        ("under the lowest frequency", with_freq(10.0_f64.next_down()), Some("frequency")),
        ("highest frequency", with_freq(24_000.0), None),
        ("over the highest frequency", with_freq(24_000.0_f64.next_up()), Some("frequency")),
        ("deepest cut", with_gain(-30.0), None),
        ("past the deepest cut", with_gain((-30.0_f64).next_down()), Some("gain")),
        ("largest boost", with_gain(30.0), None),
        ("past the largest boost", with_gain(30.0_f64.next_up()), Some("gain")),
        ("narrowest Q", with_q(20.0), None),
        ("past the narrowest Q", with_q(20.0_f64.next_up()), Some("q")),
        ("widest Q", with_q(0.05), None),
        ("past the widest Q", with_q(0.05_f64.next_down()), Some("q")),
    ];
    for (what, filter, expected) in cases {
        assert_eq!(refused_by(filter), expected, "{what}");
    }
}

/// A file can spell `inf` or `nan` where a number goes, and Rust parses both.
#[test]
fn a_value_that_is_not_finite_is_refused_by_its_own_range() {
    let cases = [
        ("NaN frequency", with_freq(f64::NAN), Some("frequency")),
        ("infinite frequency", with_freq(f64::INFINITY), Some("frequency")),
        ("NaN gain", with_gain(f64::NAN), Some("gain")),
        ("infinite cut", with_gain(f64::NEG_INFINITY), Some("gain")),
        ("NaN Q", with_q(f64::NAN), Some("q")),
    ];
    for (what, filter, expected) in cases {
        assert_eq!(refused_by(filter), expected, "{what}");
    }
}

#[test]
fn a_set_holds_zero_to_twenty_filters() {
    let cases = [
        (0, Ok(0)),
        (1, Ok(1)),
        (MAX_PARAMETRIC_FILTERS, Ok(20)),
        (MAX_PARAMETRIC_FILTERS + 1, Err(FilterSetError::TooMany(21))),
    ];
    for (count, expected) in cases {
        let built = FilterSet::try_from(vec![IN_RANGE; count]);

        assert_eq!(built.map(|set| set.filters().len()), expected, "{count} filters");
    }
}

/// An error naming the wrong filter sends the user to fix one that reads fine.
#[test]
fn a_set_names_the_filter_that_is_out_of_range() {
    let filters = vec![IN_RANGE, IN_RANGE, with_q(0.0), IN_RANGE];

    let built = FilterSet::try_from(filters);

    assert_eq!(built, Err(FilterSetError::Filter { index: 2, source: FilterError::Q(0.0) }));
}

/// A typed value left past its range is written to `eq.json` and refused when it reads back,
/// taking the device's every band with it.
#[test]
fn an_edit_holds_a_value_past_its_range_to_the_end() {
    let cases = [
        ("a frequency in range", BandEdit::Frequency(2_400.0), with_freq(2_400.0)),
        ("a frequency over the top", BandEdit::Frequency(50_000.0), with_freq(24_000.0)),
        ("a frequency under the bottom", BandEdit::Frequency(1.0), with_freq(10.0)),
        ("a cut past the deepest", BandEdit::Gain(-99.0), with_gain(-30.0)),
        ("a boost past the largest", BandEdit::Gain(99.0), with_gain(30.0)),
        ("a Q of zero", BandEdit::Q(0.0), with_q(0.05)),
        ("a Q past the narrowest", BandEdit::Q(99.0), with_q(20.0)),
    ];
    for (what, edit, expected) in cases {
        assert_eq!(IN_RANGE.edited(edit), expected, "{what}");
    }
}

/// `clamp` passes a NaN through, which `eq.json` would then refuse on read.
#[test]
fn an_edit_that_is_not_a_number_keeps_the_value() {
    let edits = [BandEdit::Frequency(f64::NAN), BandEdit::Gain(f64::NAN), BandEdit::Q(f64::NAN)];
    for edit in edits {
        assert_eq!(IN_RANGE.edited(edit), IN_RANGE, "{edit:?}");
    }
}
