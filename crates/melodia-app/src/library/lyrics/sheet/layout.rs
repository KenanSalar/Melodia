//! A sheet as the timing editor lists it: each line the panel would draw, the time it shows, and
//! where that time and the times moving with it are written. Read off the text rather than the
//! parsed sheet, which lights whole exactly the lines whose words need fixing.

use std::iter;

use melodia_core::entities::lyrics::StampSpelling;

pub(in crate::library::lyrics) struct Layout {
    /// As the panel draws them: timed lines by time, ties in the order they were written, and each
    /// untimed line after the line written above it.
    pub(in crate::library::lyrics) lines: Vec<LineLayout>,
    /// LRC's `[offset:]`: a stamp is written that far ahead of the time the panel shows. Zero in
    /// TTML.
    pub(in crate::library::lyrics) offset_ms: i64,
}

pub(in crate::library::lyrics) struct LineLayout {
    /// Where the panel shows the line, `None` for one with no time yet.
    pub(in crate::library::lyrics) at_ms: Option<i64>,
    /// The line's place in the order the sheet was written, which settles a tie in time.
    pub(in crate::library::lyrics) order: usize,
    pub(in crate::library::lyrics) text: String,
    pub(in crate::library::lyrics) time: LineTime,
}

/// How a line's time is written, which is how it can be moved.
pub(in crate::library::lyrics) enum LineTime {
    /// At `own`, with `carried` moving by as much: in LRC the word and end stamps timed from this
    /// copy, in TTML every time inside its `p`.
    Written { own: Site, carried: Vec<Site> },
    /// An LRC line with no stamp, which takes one at byte `at` spelled `spelling`.
    Insertable { at: usize, spelling: StampSpelling },
    /// Written where it can't be rewritten in place, or a TTML line with no time to rewrite.
    Fixed,
}

#[derive(Clone, Copy)]
pub(in crate::library::lyrics) struct Site {
    /// The byte the time's spelling starts at in the whole text, which is how a walk names it.
    pub(in crate::library::lyrics) at: usize,
    /// As written, before any `[offset:]`.
    pub(in crate::library::lyrics) written_ms: i64,
}

/// A line in the order the sheet writes it. `source` is the text line or `p` it was read from, so
/// the copies of a repeated line share one.
pub(super) struct Written {
    pub(super) source: usize,
    pub(super) line: LineLayout,
}

/// [`Layout::lines`]' order, from the order the lines are written in. An untimed line follows the
/// first copy of the timed line written above it, and comes first where none is.
pub(super) fn drawn_order(written: Vec<Written>) -> Vec<LineLayout> {
    let mut leading = Vec::new();
    let mut timed: Vec<(LineLayout, Vec<LineLayout>)> = Vec::new();
    // The source of the latest timed line, and where its first copy sits in `timed`.
    let mut anchor: Option<(usize, usize)> = None;

    for Written { source, line } in written {
        if line.at_ms.is_none() {
            match anchor {
                Some((_, index)) => timed[index].1.push(line),
                None => leading.push(line),
            }
            continue;
        }
        if anchor.is_none_or(|(anchored, _)| anchored != source) {
            anchor = Some((source, timed.len()));
        }
        timed.push((line, Vec::new()));
    }

    timed.sort_by_key(|(line, _)| (line.at_ms, line.order));
    let after_leading = timed.into_iter().flat_map(|(line, after)| iter::once(line).chain(after));
    leading.into_iter().chain(after_leading).collect()
}
