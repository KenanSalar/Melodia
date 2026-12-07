//! An LRC sheet as the timing editor lists it, read with the parser's own recognisers so a line
//! lists exactly as it is drawn.

use super::super::layout::{Layout, LineLayout, LineTime, Site, Written, drawn_order};
use super::super::times::on_track;
use super::stamps::{Found, LeadingStamps, WordStamps};
use super::{REPEAT_BUDGET, Written as Parsed, is_id_tag, offset_ms, split_translation};
use melodia_core::entities::lyrics::{DecimalMark, StampSpelling, sheet_lines};

/// `mm:ss.xx`, for a sheet with no stamp of its own to copy.
const PLAIN_STAMP: StampSpelling =
    StampSpelling { minute_digits: 2, decimal_mark: DecimalMark::Point, fraction_digits: 2 };

pub(in super::super) fn layout(text: &str) -> Layout {
    let body = text.trim_prefix('\u{feff}');
    let mut reader = Reader {
        offset: offset_ms(body),
        spelling: first_spelling(body).unwrap_or(PLAIN_STAMP),
        repeat_budget: REPEAT_BUDGET,
        written: Vec::new(),
    };
    let mut line_start = text.len() - body.len();
    // The walker's split, so a byte here is the byte it rewrites.
    for (source, piece) in body.split_inclusive(['\n', '\r']).enumerate() {
        reader.line(piece.trim_end_matches(['\n', '\r']), line_start, source);
        line_start += piece.len();
    }
    Layout { lines: drawn_order(reader.written), offset_ms: reader.offset }
}

/// How the sheet's first line stamp is spelled, which a stamp the editor adds copies.
fn first_spelling(body: &str) -> Option<StampSpelling> {
    sheet_lines(body).find_map(|line| LeadingStamps::new(line).next()).map(|f| f.stamp.spelling)
}

struct Reader {
    offset: i64,
    spelling: StampSpelling,
    /// Spent as the parser spends its own, so a crafted line lists only the copies it draws.
    repeat_budget: usize,
    written: Vec<Written>,
}

impl Reader {
    /// One line of text starting at byte `start`: a row per stamp it opens with, one untimed row
    /// where it has none, and nothing for a blank line or an identification tag.
    fn line(&mut self, line: &str, start: usize, source: usize) {
        let mut leading = LeadingStamps::new(line);
        let stamps: Vec<Found> = leading.by_ref().collect();
        if stamps.is_empty() {
            if !line.trim().is_empty() && !is_id_tag(line) {
                let (text, _) = split_translation(line.trim_end());
                self.push(
                    source,
                    None,
                    text,
                    LineTime::Insertable { at: start, spelling: self.spelling },
                );
            }
            return;
        }

        let stamped_at: Vec<i64> = stamps.iter().map(|found| found.stamp.at_ms).collect();
        let parsed = Parsed::read(&line[leading.rest_at..], &stamped_at);
        let kept = self.copies_kept(stamps.len(), parsed.footprint());
        // A stamp with no words is the end of the line above, which moves with nothing.
        if parsed.text.trim().is_empty() {
            return;
        }
        let words: Vec<Site> =
            WordStamps::new(line, leading.rest_at).map(|found| site(start, &found)).collect();
        // Over every stamp, as the parser times the words: one past the kept copies is on no row,
        // and the words then stay put whichever copy moves.
        let carrier = carrier(&stamps, &words);
        for (index, found) in stamps[..kept].iter().enumerate() {
            let carried = if index == carrier { words.clone() } else { Vec::new() };
            let at_ms = on_track(found.stamp.at_ms, self.offset);
            let time = LineTime::Written { own: site(start, found), carried };
            self.push(source, Some(at_ms), parsed.text.clone(), time);
        }
    }

    /// How many of a line's `copies` the parser draws: the first, and each repeat the budget fits.
    fn copies_kept(&mut self, copies: usize, cost: usize) -> usize {
        let repeats = (copies - 1).min(self.repeat_budget / cost);
        self.repeat_budget -= repeats * cost;
        1 + repeats
    }

    fn push(&mut self, source: usize, at_ms: Option<i64>, text: String, time: LineTime) {
        let order = self.written.len();
        self.written.push(Written { source, line: LineLayout { at_ms, order, text, time } });
    }
}

fn site(line_start: usize, found: &Found) -> Site {
    Site { at: line_start + found.inside.start, written_ms: found.stamp.at_ms }
}

/// The copy a repeated line's word stamps move with: the one they are timed from, the latest stamp
/// at or before the first word, as the parser times them. The first copy where none is.
fn carrier(stamps: &[Found], words: &[Site]) -> usize {
    let Some(first_word) = words.first() else {
        return 0;
    };
    stamps
        .iter()
        .enumerate()
        .filter(|(_, found)| found.stamp.at_ms <= first_word.written_ms)
        .max_by_key(|(_, found)| found.stamp.at_ms)
        .map_or(0, |(index, _)| index)
}
