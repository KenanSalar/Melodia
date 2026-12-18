//! An LRC sheet as the timing editor lists it, read with the parser's own recognisers so a line
//! lists exactly as it is drawn.

use std::iter;
use std::ops::Range;

use super::super::layout::{
    Layout, LineLayout, LineText, NewStamp, Retiming, Run, Site, StampKind, TextMap, WordLayout,
    Written, drawn_order,
};
use super::super::times::on_track;
use super::stamps::{Found, LeadingStamps, WordStamps};
use super::{REPEAT_BUDGET, Written as Parsed, is_id_tag, offset_ms};
use tunebirch_core::entities::lyrics::{DecimalMark, StampSpelling, gloss_caret, sheet_lines};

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
        line_stamps: Vec::new(),
    };
    let mut line_start = text.len() - body.len();
    // The walker's split, so a byte here is the byte it rewrites.
    for (source, piece) in body.split_inclusive(['\n', '\r']).enumerate() {
        reader.line(piece.trim_end_matches(['\n', '\r']), line_start, source);
        line_start += piece.len();
    }
    reader.bound_words();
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
    /// Every line stamp the parser keeps, blank lines' included, as the panel shows it.
    line_stamps: Vec<i64>,
}

impl Reader {
    /// One line of text starting at byte `start`: a row per stamp it opens with, one untimed row
    /// where it has none, and nothing for a blank line or an identification tag.
    fn line(&mut self, line: &str, start: usize, source: usize) {
        let mut leading = LeadingStamps::new(line);
        let stamps: Vec<Found> = leading.by_ref().collect();
        if stamps.is_empty() {
            if !line.trim().is_empty() && !is_id_tag(line) {
                let (text, _) = shown_text(line, start, leading.rest_at, &[]);
                let time = self.insertable(start, StampKind::Line);
                self.written.push(Written { source, line: LineLayout::new(None, text, time) });
            }
            return;
        }

        let stamped_at: Vec<i64> = stamps.iter().map(|found| found.stamp.at_ms).collect();
        let parsed = Parsed::read(&line[leading.rest_at..], &stamped_at);
        let kept = self.copies_kept(stamps.len(), parsed.footprint());
        let offset = self.offset;
        let kept_at = stamps[..kept].iter().map(|found| on_track(found.stamp.at_ms, offset));
        self.line_stamps.extend(kept_at);
        // A stamp with no words is the end of the line above, which moves with nothing.
        if parsed.text.trim().is_empty() {
            return;
        }
        let word_stamps: Vec<Found> = WordStamps::new(line, leading.rest_at).collect();
        let word_sites: Vec<Site> = word_stamps.iter().map(|found| site(start, found)).collect();
        let (text, sung) = shown_text(line, start, leading.rest_at, &word_stamps);
        // Over every stamp, as the parser times the words: one past the kept copies is on no row,
        // and the words then stay put whichever copy moves.
        let carrier = carrier(&stamps, &word_sites);
        for (index, found) in stamps[..kept].iter().enumerate() {
            let copy = Copy {
                own: site(start, found),
                shift_ms: found.stamp.at_ms - stamps[carrier].stamp.at_ms,
                carries: index == carrier,
            };
            let carried = if copy.carries { word_sites.clone() } else { Vec::new() };
            let time = Retiming::Written { own: copy.own, carried };
            let at_ms = on_track(found.stamp.at_ms, offset);
            let mut layout = LineLayout::new(Some(at_ms), text.clone(), time);
            layout.words = self.words(&text, &word_sites[..sung], &copy);
            layout.word_shift_ms = copy.shift_ms;
            self.written.push(Written { source, line: layout });
        }
    }

    /// How many of a line's `copies` the parser draws: the first, and each repeat the budget fits.
    fn copies_kept(&mut self, copies: usize, cost: usize) -> usize {
        let repeats = (copies - 1).min(self.repeat_budget / cost);
        self.repeat_budget -= repeats * cost;
        1 + repeats
    }

    /// A stamped line's words as `copy` sings them: each word stamp times the first word after it,
    /// and every other word, those before the first stamp included, waits for a stamp of its own.
    /// A stamp with no word after it is a word with no text.
    fn words(&self, text: &LineText, stamps: &[Site], copy: &Copy) -> Vec<WordLayout> {
        let TextMap::Runs(runs) = &text.map else {
            return Vec::new();
        };
        if stamps.is_empty() {
            return Vec::new();
        }
        let mut words = Vec::new();
        for (index, run) in runs.iter().enumerate() {
            let run_end = run.shown_at + run.source.len();
            let mut stamp = index.checked_sub(1).map(|before| stamps[before]);
            for span in word_spans(&text.shown[run.shown_at..run_end]) {
                let stamp_at = run.source.start + span.start;
                let shown = run.shown_at + span.start..run.shown_at + span.end;
                let word = match stamp.take() {
                    Some(own) => self.timed(shown, own, copy),
                    None => untimed(shown, self.insertable(stamp_at, StampKind::Word)),
                };
                words.push(word);
            }
            if let Some(own) = stamp {
                words.push(self.timed(run_end..run_end, own, copy));
            }
        }
        couple_first(&mut words, copy);
        words
    }

    fn timed(&self, shown: Range<usize>, own: Site, copy: &Copy) -> WordLayout {
        WordLayout {
            at_ms: Some(on_track(own.written_ms.saturating_add(copy.shift_ms), self.offset)),
            shown,
            part: 0,
            moves_line: false,
            time: Retiming::Written { own, carried: Vec::new() },
        }
    }

    fn insertable(&self, at: usize, kind: StampKind) -> Retiming {
        Retiming::Insertable { at, stamp: NewStamp { spelling: self.spelling, kind } }
    }

    /// Sets every copy's `words_until_ms`, a repeated line's copies at the tightest of their bounds:
    /// they share their word stamps, so a word moved on one moves on all.
    fn bound_words(&mut self) {
        self.line_stamps.sort_unstable();
        let stamps = &self.line_stamps;
        let next_later = |at_ms: i64| stamps.get(stamps.partition_point(|&stamp| stamp <= at_ms));
        for copies in self.written.chunk_by_mut(|a, b| a.source == b.source) {
            // In the time of the copy the words are timed from, which every copy shifts from.
            let carrier_until = copies
                .iter()
                .filter_map(|copy| {
                    let until = *next_later(copy.line.at_ms?)?;
                    Some(until.saturating_sub(copy.line.word_shift_ms))
                })
                .min();
            for Written { line, .. } in copies {
                line.words_until_ms =
                    carrier_until.map(|until| until.saturating_add(line.word_shift_ms));
            }
        }
    }
}

/// One copy of a stamped line: its own stamp, how much later it sings the words than they are
/// written, and whether they are timed from it.
struct Copy {
    own: Site,
    shift_ms: i64,
    carries: bool,
}

/// Sets the first word's `moves_line`, on the copy the words are timed from.
fn couple_first(words: &mut [WordLayout], copy: &Copy) {
    let Some(first) = words.first_mut() else { return };
    let Retiming::Written { own, carried } = &mut first.time else { return };
    if copy.carries && own.written_ms == copy.own.written_ms {
        carried.push(copy.own);
        first.moves_line = true;
    }
}

fn untimed(shown: Range<usize>, time: Retiming) -> WordLayout {
    WordLayout { at_ms: None, shown, part: 0, moves_line: false, time }
}

fn site(line_start: usize, found: &Found) -> Site {
    Site { at: line_start + found.inside.start, written_ms: found.stamp.at_ms }
}

/// The line from byte `from` as the editor shows it, `stamps` taken out and cut at its translation
/// mark, with how many of `stamps` come before that cut. `start` is the line's first byte in the
/// whole text.
fn shown_text(line: &str, start: usize, from: usize, stamps: &[Found]) -> (LineText, usize) {
    let mut shown = String::with_capacity(line.len() - from);
    let mut runs = Vec::with_capacity(stamps.len() + 1);
    let mut copied = from;
    for found in stamps {
        // `inside` leaves out the brackets, a byte each.
        let opened = found.inside.start - 1;
        runs.push(Run { shown_at: shown.len(), source: start + copied..start + opened });
        shown.push_str(&line[copied..opened]);
        copied = found.inside.end + 1;
    }
    runs.push(Run { shown_at: shown.len(), source: start + copied..start + line.len() });
    shown.push_str(&line[copied..]);

    if let Some(caret) = gloss_caret(&shown) {
        // A stamp right at the mark is still the sung half's: the end the parser reads.
        runs.truncate(runs.partition_point(|run| run.shown_at <= caret));
        if let Some(last) = runs.last_mut() {
            last.source.end = last.source.start + (caret - last.shown_at);
        }
        shown.truncate(caret);
    }
    let sung = runs.len() - 1;
    (LineText { shown, map: TextMap::Runs(runs) }, sung)
}

fn word_spans(text: &str) -> impl Iterator<Item = Range<usize>> {
    let mut rest = text;
    iter::from_fn(move || {
        let trimmed = rest.trim_start();
        let word_len = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
        if word_len == 0 {
            return None;
        }
        rest = &trimmed[word_len..];
        let start = text.len() - trimmed.len();
        Some(start..start + word_len)
    })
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
