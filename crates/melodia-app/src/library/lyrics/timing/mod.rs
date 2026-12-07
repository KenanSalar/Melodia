//! The timing editor's draft: the sheet's own text, every edit a splice into it.
//!
//! **What the panel previews is what a save writes back.** The preview is the same parser reading
//! the draft, and a save writes the draft's bytes, so only the bytes an edit touched change and no
//! parsed model is ever written out in place of the file.

mod save;

use std::collections::BTreeMap;
use std::iter;

use super::nudge::{self, KeptNudge};
use super::save::TextPrint;
use super::sheet::{self, Layout, LineTime};
use super::{LyricsKey, ensure_enabled, local_text};
use crate::state::AppState;
use melodia_core::entities::lyrics::{Lyrics, LyricsSource, NudgeStep};
use melodia_core::entities::track::TrackSummary;
use melodia_core::error::AppError;

pub use save::DraftSave;

/// How far one press of Earlier or Later moves a line: a word's grain, finer than the whole
/// sheet's nudge.
pub const STEP_MS: i64 = 50;

pub struct Draft {
    source: LyricsSource,
    text: String,
    layout: Layout,
    /// The text on disk when the draft opened, which a save and a resume expect to find unchanged.
    on_disk: TextPrint,
    /// The draft as it opened, so a line stepped out and back reads as no change.
    opened: TextPrint,
    edited: bool,
    /// The track's kept nudge as read at open, which a resume expects to find unchanged.
    kept: Option<KeptNudge>,
    /// Whether `kept` is baked into the text, for a save to forget.
    baked: bool,
}

/// One line as the editor lists it.
pub struct DraftRow<'a> {
    /// Where the panel shows it, `None` for a line with no time yet.
    pub at_ms: Option<i64>,
    pub text: &'a str,
    /// Whether its time can be set at all, which a line written where it can't be rewritten in
    /// place, or a TTML line with no time, can't.
    pub settable: bool,
}

/// A line by its place in the order the sheet is written, which no edit moves: none adds or
/// removes a line.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LineId(usize);

impl Draft {
    /// Opens on the track's lyrics as written, a kept nudge set on this sheet baked into its times.
    /// Refused with lyrics off, for a cue sheet's track, which owns no file, and for a sheet with
    /// no line whose time can be set.
    pub async fn open(state: &AppState, track: &TrackSummary) -> Result<Self, AppError> {
        ensure_enabled(state)?;
        if track.is_sheet_track() {
            return Err(AppError::validation_msg("A cue sheet's track has no lyrics of its own"));
        }
        let (local, kept) =
            tokio::join!(local_text(state, LyricsKey::from(track)), nudge::kept(state, track.id));
        let Some(local) = local? else {
            return Err(AppError::io_other("No lyrics are on disk to time"));
        };

        let source = local.home.source();
        let on_disk = TextPrint::of(&local.text);
        let baked_nudge = kept.filter(|kept| {
            sheet::parse(&local.text, source).is_some_and(|sheet| kept.set_on(&sheet))
        });
        let text = match baked_nudge {
            Some(kept) => sheet::shifted(&local.text, kept.nudge)?,
            None => local.text,
        };
        let layout = sheet::layout(&text)?;
        if !layout.lines.iter().any(|line| settable(&line.time)) {
            return Err(AppError::validation_msg("These lyrics have no times to edit"));
        }

        let opened = TextPrint::of(&text);
        let baked = baked_nudge.is_some();
        Ok(Self { source, text, layout, on_disk, opened, edited: false, kept, baked })
    }

    /// Whether the draft can pick up again for the track it was kept for: neither the lyrics on
    /// disk nor the kept nudge moved since it opened.
    pub async fn matches_disk(
        &self,
        state: &AppState,
        track: &TrackSummary,
    ) -> Result<bool, AppError> {
        ensure_enabled(state)?;
        let (local, kept) =
            tokio::join!(local_text(state, LyricsKey::from(track)), nudge::kept(state, track.id));
        let file_unchanged = local?.is_some_and(|local| TextPrint::of(&local.text) == self.on_disk);
        Ok(file_unchanged && kept == self.kept)
    }

    pub fn rows(&self) -> impl ExactSizeIterator<Item = DraftRow<'_>> {
        self.layout.lines.iter().map(|line| DraftRow {
            at_ms: line.at_ms,
            text: &line.text,
            settable: settable(&line.time),
        })
    }

    pub fn untimed_count(&self) -> usize {
        self.layout.lines.iter().filter(|line| line.at_ms.is_none()).count()
    }

    pub fn is_edited(&self) -> bool {
        self.edited
    }

    /// The sheet as the panel would read the draft saved.
    pub fn preview(&self) -> Option<Lyrics> {
        sheet::parse(&self.text, self.source)
    }

    /// What a save writes, taken so the draft can stay open while it lands.
    pub fn to_save(&self) -> DraftSave {
        DraftSave { text: self.text.clone(), on_disk: self.on_disk, baked: self.baked }
    }

    /// Moves a line one [`STEP_MS`] earlier or later, as [`Self::set_time`] moves it.
    pub fn step(&mut self, row: usize, step: NudgeStep) -> Result<(), AppError> {
        let at_ms = self.line(row)?.at_ms.ok_or_else(no_time_yet)?;
        let by = match step {
            NudgeStep::Earlier => -STEP_MS,
            NudgeStep::Later => STEP_MS,
        };
        self.set_time(row, at_ms + by)
    }

    /// Moves a line to `at_ms`, held between the timed lines either side, and everything timed
    /// with it by as much. A line with no stamp takes one. Held, so the row stays under the button
    /// or field that moved it, which acts on whatever row it sits on.
    pub fn set_time(&mut self, row: usize, at_ms: i64) -> Result<(), AppError> {
        let at_ms = self.held(row, at_ms)?;
        self.move_line(row, at_ms)
    }

    /// Moves a line to `at_ms` as [`Self::set_time`] does, but past any line timed in its way: a
    /// press along with the song says when the line starts, whatever the lines around it still say.
    pub fn stamp(&mut self, row: usize, at_ms: i64) -> Result<(), AppError> {
        self.move_line(row, at_ms)
    }

    /// The line at `row`, to find again after an edit that can move it to another row.
    pub fn line_at(&self, row: usize) -> Option<LineId> {
        self.layout.lines.get(row).map(|line| LineId(line.order))
    }

    /// The row `line` is listed at now.
    pub fn listed_at(&self, line: LineId) -> Option<usize> {
        self.layout.lines.iter().position(|listed| listed.order == line.0)
    }

    fn move_line(&mut self, row: usize, at_ms: i64) -> Result<(), AppError> {
        // The `[offset:]` comes off a stamp as it is read, so it goes on as it is written.
        let written = at_ms.saturating_add(self.layout.offset_ms).max(0);
        let text = match &self.line(row)?.time {
            LineTime::Written { own, carried } => {
                let by = written - own.written_ms;
                let moves: BTreeMap<usize, u64> = iter::once((own.at, written))
                    .chain(carried.iter().map(|site| (site.at, site.written_ms.saturating_add(by))))
                    .map(|(at, ms)| (at, ms.max(0).unsigned_abs()))
                    .collect();
                sheet::retimed(&self.text, &moves)?
            }
            LineTime::Insertable { at, spelling } => {
                sheet::stamped(&self.text, *at, written.unsigned_abs(), *spelling)
            }
            LineTime::Fixed => {
                return Err(AppError::validation_msg("This line's time can't be changed here"));
            }
        };
        self.replace(text)
    }

    /// `at_ms` held between the timed lines either side, so no row moves past another. A tie is
    /// allowed only where the order the two were written in already puts them this way round.
    fn held(&self, row: usize, at_ms: i64) -> Result<i64, AppError> {
        let order = self.line(row)?.order;
        let lines = &self.layout.lines;
        let floor = lines[..row]
            .iter()
            .rev()
            .find_map(|other| Some(other.at_ms? + i64::from(other.order > order)));
        let ceiling = lines[row + 1..]
            .iter()
            .find_map(|other| Some(other.at_ms? - i64::from(other.order < order)));
        let at_ms = at_ms.max(floor.unwrap_or(0));
        Ok(ceiling.map_or(at_ms, |ceiling| at_ms.min(ceiling)))
    }

    fn line(&self, row: usize) -> Result<&sheet::LineLayout, AppError> {
        self.layout.lines.get(row).ok_or_else(|| AppError::validation_msg("No such line"))
    }

    fn replace(&mut self, text: String) -> Result<(), AppError> {
        self.layout = sheet::layout(&text)?;
        self.edited = TextPrint::of(&text) != self.opened;
        self.text = text;
        Ok(())
    }
}

fn settable(time: &LineTime) -> bool {
    !matches!(time, LineTime::Fixed)
}

fn no_time_yet() -> AppError {
    AppError::validation_msg("This line has no time to move yet")
}
