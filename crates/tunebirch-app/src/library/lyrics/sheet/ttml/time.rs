//! A TTML time read in the spellings Apple writes, and written back in the one it was read in.

use std::fmt::Write as _;

use super::super::times::{digits, fraction_width, thousandths};
use tunebirch_core::entities::lyrics::{DecimalMark, push_fraction};

/// A clock field's length in seconds by how many fields follow it, up to `h:mm:ss`. A fourth field
/// is TTML's frames, which need a frame rate Apple's files don't carry.
const CLOCK_UNITS: [u64; 3] = [1, 60, 3_600];

pub(super) struct Time {
    pub(super) at_ms: i64,
    pub(super) spelling: TimeSpelling,
}

/// How a time is written, so a rewrite keeps the spelling it found.
#[derive(Clone, Copy)]
pub(super) struct TimeSpelling {
    form: TimeForm,
    /// The leading field's zero-padded width.
    lead_digits: usize,
    fraction_digits: usize,
}

impl TimeSpelling {
    fn new(form: TimeForm, lead: &str, fraction: &str) -> Self {
        let lead = lead.trim();
        // Only a leading zero shows padding, so `10.5` moved earlier reads `9.5`.
        let lead_digits = if lead.starts_with('0') { lead.len() } else { 1 };
        Self { form, lead_digits, fraction_digits: fraction.trim().len() }
    }
}

#[derive(Clone, Copy)]
enum TimeForm {
    /// A clock, by its leading field's length in seconds.
    Clock {
        lead_unit: u64,
    },
    Offset(Metric),
}

#[derive(Clone, Copy)]
struct Metric {
    suffix: &'static str,
    ms: u32,
}

impl Metric {
    /// `self` where its count holds `ms` exactly, else seconds: a count reads to the thousandth of
    /// its metric, so one in minutes moves in 60 ms steps.
    fn holding(self, ms: u64) -> Self {
        let unit = u64::from(self.ms);
        let held = (ms % unit * 1_000).is_multiple_of(unit);
        if held { self } else { SECONDS }
    }
}

const SECONDS: Metric = Metric { suffix: "s", ms: 1_000 };

/// `ms` is tried before `s`, whose strip leaves `450m`.
const METRICS: [Metric; 4] = [
    Metric { suffix: "ms", ms: 1 },
    SECONDS,
    Metric { suffix: "m", ms: 60_000 },
    Metric { suffix: "h", ms: 3_600_000 },
];

/// A time, or `None` for a spelling not read rather than a wrong time: a clock of one to three
/// fields (`15.7`, `0:15.716`, `1:02:03.456`) or a count with its metric (`15.7s`, `450ms`,
/// `1.5m`). Frames and ticks need rates Apple's files don't carry.
pub(super) fn read_time(value: &str) -> Option<Time> {
    let value = value.trim();
    match split_metric(value) {
        Some((count, metric)) => read_offset(count, metric),
        None => read_clock(value),
    }
}

fn split_metric(value: &str) -> Option<(&str, Metric)> {
    METRICS.iter().find_map(|&metric| Some((value.strip_suffix(metric.suffix)?, metric)))
}

/// A count's fraction counts in its metric, so `1.5m` is 90 s.
fn read_offset(count: &str, metric: Metric) -> Option<Time> {
    let (whole, fraction) = count.split_once('.').unwrap_or((count, ""));
    let metric_ms = i64::from(metric.ms);
    let part_ms = thousandths(fraction)?.checked_mul(metric_ms)? / 1_000;
    let at_ms = digits(whole)?.checked_mul(metric_ms)?.checked_add(part_ms)?;
    Some(Time { at_ms, spelling: TimeSpelling::new(TimeForm::Offset(metric), whole, fraction) })
}

fn read_clock(value: &str) -> Option<Time> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    let &lead_unit = CLOCK_UNITS.get(whole.matches(':').count())?;
    let seconds = whole
        .split(':')
        .try_fold(0_i64, |sum, field| sum.checked_mul(60)?.checked_add(digits(field)?))?;
    let at_ms = seconds.checked_mul(1_000)?.checked_add(thousandths(fraction)?)?;
    let lead = whole.split_once(':').map_or(whole, |(lead, _)| lead);
    Some(Time { at_ms, spelling: TimeSpelling::new(TimeForm::Clock { lead_unit }, lead, fraction) })
}

/// Writes `ms` in `spelling`, the leading field taking whatever the others can't hold.
pub(super) fn push_time(out: &mut String, ms: u64, spelling: TimeSpelling) {
    let lead_digits = spelling.lead_digits;
    // Writing into a String cannot fail.
    match spelling.form {
        TimeForm::Clock { lead_unit } => {
            let seconds = ms / 1_000;
            let _ = write!(out, "{:0lead_digits$}", seconds / lead_unit);
            let mut unit = lead_unit;
            while unit > 1 {
                unit /= 60;
                let _ = write!(out, ":{:02}", seconds / unit % 60);
            }
            push_fitted_fraction(out, ms % 1_000, spelling.fraction_digits);
        }
        TimeForm::Offset(metric) => {
            let metric = metric.holding(ms);
            let unit = u64::from(metric.ms);
            let _ = write!(out, "{:0lead_digits$}", ms / unit);
            push_fitted_fraction(out, ms % unit * 1_000 / unit, spelling.fraction_digits);
            out.push_str(metric.suffix);
        }
    }
}

fn push_fitted_fraction(out: &mut String, thousandths: u64, written: usize) {
    push_fraction(out, thousandths, DecimalMark::Point, fraction_width(written, thousandths));
}
