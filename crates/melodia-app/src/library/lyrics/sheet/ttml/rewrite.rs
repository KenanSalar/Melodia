//! Rewriting a document's times in place, each in its own bytes and spelling, the rest as written.

use std::ops::Range;

use super::super::times::on_track;
use super::time::{push_time, read_time};
use super::{Error, markup, open};
use melodia_core::entities::lyrics::Nudge;
use roxmltree::Attribute;

/// One time the reader takes, as [`retimed`] asks about it: `at` is [`site_at`]'s.
pub(in super::super) struct TimeSite {
    pub(in super::super) at: usize,
    at_ms: i64,
}

/// `text` with every `begin` and `end` [`read_time`] reads moved by `nudge`, held at the track's
/// start. A `div`'s and the head's count from it too; a `dur` is a length and stays.
pub(in super::super) fn shifted(text: &str, nudge: Nudge) -> Result<String, Error> {
    let by = i64::from(nudge.millis());
    retimed(text, |site| Some(on_track(site.at_ms, by).unsigned_abs()))
}

/// `text` with each time `retime` answers for written at that time, refused where one of those
/// isn't written in place.
pub(in super::super) fn retimed(
    text: &str,
    mut retime: impl FnMut(&TimeSite) -> Option<u64>,
) -> Result<String, Error> {
    let markup = markup(text);
    let lead = text.len() - markup.len();
    let document = open(markup)?;

    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..lead]);
    let mut copied = 0;
    let times = document.descendants().flat_map(|node| node.attributes()).filter(is_time);
    for attribute in times {
        let Some(time) = read_time(attribute.value()) else {
            continue;
        };
        let site = TimeSite { at: site_at(lead, &attribute), at_ms: time.at_ms };
        let Some(at) = retime(&site) else {
            continue;
        };
        let written = written_at(markup, attribute)?;
        out.push_str(markup.get(copied..written.start).ok_or(Error::TimeNotInPlace)?);
        push_time(&mut out, at, time.spelling);
        copied = written.end;
    }
    out.push_str(&markup[copied..]);
    Ok(out)
}

/// What names a time to the timing editor: the byte its value starts at in the whole text, past
/// the `lead` [`markup`] leaves out. Taken even where [`written_at`] would refuse it, so a time
/// that can't be moved still has a name.
pub(super) fn site_at(lead: usize, attribute: &Attribute) -> usize {
    lead + attribute.range_value().start
}

/// `begin` or `end` in no namespace, as `time_attribute` finds them.
pub(super) fn is_time(attribute: &Attribute) -> bool {
    attribute.namespace().is_none() && matches!(attribute.name(), "begin" | "end")
}

/// Where `attribute`'s value is written in `markup`, its outer whitespace left out. Refused unless
/// those bytes are the value: an entity spells a time in other bytes, and roxmltree misplaces a
/// value behind a name or spacing past its length limits.
pub(super) fn written_at(markup: &str, attribute: Attribute) -> Result<Range<usize>, Error> {
    let range = attribute.range_value();
    let raw = markup.get(range.clone()).ok_or(Error::TimeNotInPlace)?;
    let value = raw.trim();
    if value != attribute.value().trim() {
        return Err(Error::TimeNotInPlace);
    }
    let start = range.start + (raw.len() - raw.trim_start().len());
    Ok(start..start + value.len())
}
