//! The time arithmetic LRC and TTML share, so a rule for reading or rewriting one holds for both.

/// A field that is nothing but ASCII digits, refusing the sign `i64::from_str` would take.
pub(super) fn digits(field: &str) -> Option<i64> {
    let field = field.trim();
    if field.is_empty() || !field.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    field.parse().ok()
}

/// The fractional field in thousandths of its unit, so `.5`, `.50` and `.500` agree.
pub(super) fn thousandths(fraction: &str) -> Option<i64> {
    const FIRST_PLACE: i64 = 100;

    let mut total = 0;
    let mut place = FIRST_PLACE;
    for byte in fraction.trim().bytes() {
        if !byte.is_ascii_digit() {
            return None;
        }
        // Past the third place `place` is zero, so a fourth digit is dropped rather than refused.
        total += i64::from(byte - b'0') * place;
        place /= 10;
    }
    Some(total)
}

/// A stamp moved by an `[offset:]`, or a nudge of the same sign, held at the track's start.
pub(super) fn on_track(stamp: i64, offset: i64) -> i64 {
    stamp.saturating_sub(offset).max(0)
}

/// A widened fraction's least width, LRC's usual, even where one digit would do.
const HUNDREDTHS: usize = 2;

/// A fraction `written` places wide, widened where it can't hold `thousandths` of its unit.
pub(super) fn fraction_width(written: usize, thousandths: u64) -> usize {
    let needed = match thousandths {
        0 => 0,
        part if part % 100 == 0 => 1,
        part if part % 10 == 0 => 2,
        _ => 3,
    };
    if needed <= written { written } else { needed.max(HUNDREDTHS) }
}
