//! The draft's lines and words as the editor's models, and a time as the editor writes and reads
//! it.

use slint::{Model, SharedString, VecModel};

use melodia_app::library::lyrics::timing::{DraftRow, DraftWord};
use melodia_ui::{TimingRow, TimingWord};

/// Writes `rows` over the model in place where the count holds: an edit moves one line or word,
/// and a row rebuilt would take a field being typed in with it.
pub(super) fn publish<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    if model.row_count() != rows.len() {
        model.set_vec(rows);
        return;
    }
    for (index, row) in rows.into_iter().enumerate() {
        if model.row_data(index).as_ref() != Some(&row) {
            model.set_row_data(index, row);
        }
    }
}

pub(super) fn timing_row(DraftRow { at_ms, text, settable }: DraftRow<'_>) -> TimingRow {
    TimingRow { time: at_ms.map_or_default(spelled), text: text.into(), settable }
}

pub(super) fn timing_word(DraftWord { at_ms, text, settable }: DraftWord<'_>) -> TimingWord {
    TimingWord { time: at_ms.map_or_default(spelled), text: text.into(), settable }
}

/// `m:ss.cc`, or to the millisecond where a time holds one, so a time typed back as shown lands
/// where it was.
fn spelled(at_ms: i64) -> SharedString {
    let at_ms = at_ms.max(0);
    let (minutes, within) = (at_ms / 60_000, at_ms % 60_000);
    let (seconds, millis) = (within / 1000, within % 1000);
    let spelled = if millis % 10 == 0 {
        format!("{minutes}:{seconds:02}.{:02}", millis / 10)
    } else {
        format!("{minutes}:{seconds:02}.{millis:03}")
    };
    spelled.into()
}

/// A typed time: `m:ss` or bare seconds, either with a fraction after `.` or `,`. `None` for
/// anything else, seconds of 60 or more after a minute included.
pub(super) fn parsed(text: &str) -> Option<i64> {
    const MS_PER_MINUTE: i64 = 60_000;

    let text = text.trim();
    let (minutes, seconds) = match text.split_once(':') {
        Some((minutes, seconds)) => (digits(minutes)?, seconds),
        None => (0, text),
    };
    let (whole, fraction) = seconds.split_once(['.', ',']).unwrap_or((seconds, ""));
    let whole = digits(whole)?;
    if text.contains(':') && whole >= 60 {
        return None;
    }
    minutes
        .checked_mul(MS_PER_MINUTE)?
        .checked_add(whole.checked_mul(1000)?)?
        .checked_add(thousandths(fraction)?)
}

fn digits(field: &str) -> Option<i64> {
    if field.is_empty() || !field.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    field.parse().ok()
}

/// A fraction in thousandths, past the third digit dropped: the stamp holds no finer.
fn thousandths(fraction: &str) -> Option<i64> {
    if !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let padded = format!("{fraction:0<3}");
    padded.get(..3)?.parse().ok()
}
