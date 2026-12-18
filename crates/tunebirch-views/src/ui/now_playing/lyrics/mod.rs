//! The lyrics panel's Rust half.
//!
//! **Every position is milliseconds in an `i32`**, as the `Player` global publishes and the rows
//! carry: it reaches past three weeks of one track and converts into `f64` without loss.

mod clock;
mod finder;
mod follow;
mod measure;
mod rows;
mod sheet;
mod timing;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use tokio::task::AbortHandle;

use super::NowPlayingState;
use crate::ui::settings::lyrics_settings;
use crate::ui::util::index_as_i32;
use tunebirch_app::library;
use tunebirch_app::library::lyrics::{KeptNudge, SaveOffer, SheetPrint};
use tunebirch_app::state::AppState;
use tunebirch_app::tasks;
use tunebirch_core::entities::lyrics::{LyricLine, Nudge, NudgeStep};
use tunebirch_core::error::describe;
use tunebirch_ui::{AppWindow, LyricRow, Lyrics, LyricsState};

pub(super) use finder::wire_finder;
pub(super) use sheet::{release, wire_reload, wire_reseed, wire_save_to_file};
pub(crate) use timing::TimingUndo;
pub(super) use timing::wire_timing;

/// Until the panel reports its own, within a second of mounting. Mid `up-next-width`'s clamp, so
/// the first draw is close.
const ASSUMED_WIDTH: f32 = 340.0;

#[derive(Clone, Copy)]
enum RowKind {
    Words,
    /// Carries where the gap ends, the row's own `at_ms` being where it starts, so the notes have
    /// both ends of the span they fill across.
    Interlude {
        until_ms: i32,
    },
}

/// A sheet's word stamp in the panel's milliseconds: `start` is the word's first byte in `text`.
#[derive(Clone, Copy)]
struct WordStamp {
    start: usize,
    at_ms: i32,
}

/// One row as the panel draws it. **The texts are `SharedString`**, so publishing a row on every
/// re-measure is a refcount bump rather than a resident second copy of the sheet.
#[derive(Clone)]
struct Row {
    kind: RowKind,
    /// `None` on an untimed sheet, the two never mixing within one sheet.
    at_ms: Option<i32>,
    text: SharedString,
    /// In time order, empty on a row lit whole.
    words: Box<[WordStamp]>,
    /// How the words sound, for a script that does not spell it. `None` for a Latin line.
    romanization: Option<SharedString>,
    /// The gloss a bilingual sheet carries under the words.
    translation: Option<SharedString>,
    /// Wrapped line count, and so this row's height in `Lyrics.line-height` units.
    lines: u8,
    /// The same for the romanization, in `Lyrics.romanization-line-height` units. Zero without
    /// one, and zero for every row while the toggle is off.
    romanization_lines: u8,
    /// The same for the gloss, in `Lyrics.translation-line-height` units. Zero without one.
    translation_lines: u8,
}

impl Row {
    /// The three counts are [`follow::remeasure`]'s to fill against the live width.
    fn words(line: &LyricLine, at_ms: Option<i32>) -> Self {
        Self {
            kind: RowKind::Words,
            at_ms,
            text: SharedString::from(line.text.as_str()),
            words: line
                .words
                .iter()
                .map(|word| WordStamp { start: word.start, at_ms: rows::millis(word.at_ms) })
                .collect(),
            romanization: line.romanization.as_deref().map(SharedString::from),
            translation: line.translation.as_deref().map(SharedString::from),
            lines: 1,
            romanization_lines: 0,
            translation_lines: 0,
        }
    }

    /// The quiet between two lines, drawn as the notes. Blank text floors at one wrapped line, so
    /// the row is a one-line verse's height and [`Metrics::row_height`] needs no arm for it.
    fn interlude(from_ms: i32, until_ms: i32) -> Self {
        Self {
            kind: RowKind::Interlude { until_ms },
            at_ms: Some(from_ms),
            text: SharedString::new(),
            words: Box::default(),
            romanization: None,
            translation: None,
            lines: 1,
            romanization_lines: 0,
            translation_lines: 0,
        }
    }
}

/// The type scale the panel draws by, taken from the `Lyrics` global so both halves lay a sheet
/// out against one set of numbers.
#[derive(Clone, Copy)]
struct Metrics {
    font_size: f32,
    line_height: f32,
    romanization_font_size: f32,
    romanization_line_height: f32,
    romanization_gap: f32,
    translation_font_size: f32,
    translation_line_height: f32,
    translation_gap: f32,
    row_gap: f32,
    row_pad_y: f32,
}

impl Metrics {
    /// Read once: each is an `out` property over a literal, so the two halves can't drift apart
    /// within a session.
    fn from_global(global: &Lyrics) -> Self {
        Self {
            font_size: global.get_font_size(),
            line_height: global.get_line_height(),
            romanization_font_size: global.get_romanization_font_size(),
            romanization_line_height: global.get_romanization_line_height(),
            romanization_gap: global.get_romanization_gap(),
            translation_font_size: global.get_translation_font_size(),
            translation_line_height: global.get_translation_line_height(),
            translation_gap: global.get_translation_gap(),
            row_gap: global.get_row_gap(),
            row_pad_y: global.get_row_pad_y(),
        }
    }

    /// Each part carries the gap above it, so no shape needs a branch. The gap between rows is the
    /// layout's `spacing`; the vertical padding is in, being what the hover fill covers.
    fn row_height(self, row: &Row) -> f32 {
        let mut height = 2.0 * self.row_pad_y + self.line_height * f32::from(row.lines);
        if row.romanization_lines > 0 {
            height += self.romanization_gap
                + self.romanization_line_height * f32::from(row.romanization_lines);
        }
        if row.translation_lines > 0 {
            height += self.translation_gap
                + self.translation_line_height * f32::from(row.translation_lines);
        }
        height
    }
}

/// What the panel is showing, and what is needed to follow it.
pub(crate) struct LyricsUi {
    rows: RefCell<Vec<Row>>,
    /// Cumulative top edge of each row in logical pixels, one entry per row.
    offsets: RefCell<Vec<f32>>,
    metrics: Metrics,
    width: Cell<f32>,
    /// Which way the romanization toggle stood when the model was last written, so a re-measure
    /// can tell a flip from a width that moved and publish only for the former.
    published_romanization: Cell<bool>,
    clock: clock::SongClock,
    nudge: Cell<Nudge>,
    /// What a nudge is kept against, `None` without a timed sheet to nudge.
    print: Cell<Option<SheetPrint>>,
    save_offer: Cell<Option<SaveOffer>>,
    /// Latched at the press, so a hold outlasting its sheet moves no other and its release still
    /// keeps what it reached.
    gesture: Cell<Option<NudgeGesture>>,
    /// A clicked row, kept lit over a later row under the same stamp.
    pinned: Cell<Option<usize>>,
    pinned_at_ms: Cell<i32>,
    /// The row and cut `Lyrics.lit-words` was last written for, so a tick between two words
    /// builds no string.
    published_cut: Cell<Option<(usize, usize)>>,
    /// The track the resident sheet belongs to, `None` once the rows are handed back. **This makes
    /// the reseed idempotent**, so the three edges reaching it cost one lookup between them. An id
    /// rather than a path, every track of an image a cue sheet splits sharing its path.
    holding: RefCell<Option<i64>>,
    /// Moved wherever a claim ends: an aborted lookup lands as nothing found, which a later claim
    /// on the same track mustn't take.
    claim_ticket: Cell<u64>,
    /// The lookup behind a Loading claim, aborted wherever the claim ends.
    lookup: RefCell<Option<AbortHandle>>,
    /// Filled after [`install`] returns, needing the `NowPlayingState` this is a field of.
    reseed: RefCell<Option<super::Hook>>,
    model: Rc<VecModel<LyricRow>>,
    /// Here because every way the held sheet goes has to close an editor open on it first.
    timing: timing::TimingUi,
}

impl LyricsUi {
    /// Looks a sheet up for what is playing, unless the panel already holds it.
    pub(super) fn kick(&self) {
        if let Some(reseed) = self.reseed.borrow().as_ref() {
            reseed();
        }
    }

    /// [`Self::kick`] past its dedupe, for a held answer that went stale under the panel.
    fn reload(&self, ui: &AppWindow) {
        release(ui, self);
        self.kick();
    }

    fn holds(&self, track_id: i64) -> bool {
        *self.holding.borrow() == Some(track_id)
    }

    /// What the panel shows for `track_id`, `None` while it holds another track or none.
    fn state_for(&self, ui: &AppWindow, track_id: i64) -> Option<LyricsState> {
        self.holds(track_id).then(|| ui.global::<Lyrics>().get_state())
    }

    /// Closes a timing editor losing its view, keeping its changes, and ends a wait to open one.
    pub(super) fn suspend_timing(&self, ui: &AppWindow) {
        self.timing.leave_view(ui, self);
    }

    /// The track and timed sheet a step would move.
    fn nudge_target(&self) -> Option<(i64, SheetPrint)> {
        let track_id = (*self.holding.borrow())?;
        Some((track_id, self.print.get()?))
    }

    fn latch_gesture(&self) {
        self.gesture.set(self.nudge_target().map(|(track_id, print)| NudgeGesture {
            track_id,
            kept: KeptNudge { print, nudge: self.nudge.get() },
        }));
    }

    fn can_save(&self) -> bool {
        self.save_offer.get().is_some_and(|offer| offer.offered(self.nudge.get()))
    }

    fn publish_nudge(&self, ui: &AppWindow) {
        let global = ui.global::<Lyrics>();
        global.set_nudge_ms(self.nudge.get().millis());
        global.set_can_save_to_file(self.can_save());
    }

    /// The held sheet's nudge for a save to write in, `None` as written.
    fn kept_nudge(&self) -> Option<KeptNudge> {
        let nudge = self.nudge.get();
        if nudge == Nudge::AS_WRITTEN {
            return None;
        }
        Some(KeptNudge { print: self.print.get()?, nudge })
    }
}

/// One press of the timing stepper and the hold after it.
#[derive(Clone, Copy)]
struct NudgeGesture {
    track_id: i64,
    kept: KeptNudge,
}

pub(super) fn install(ui: &AppWindow, state: &AppState) -> Rc<LyricsUi> {
    let model: Rc<VecModel<LyricRow>> = Rc::new(VecModel::default());
    let global = ui.global::<Lyrics>();
    global.set_rows(ModelRc::from(model.clone()));

    let ly = Rc::new(LyricsUi {
        rows: RefCell::new(Vec::new()),
        offsets: RefCell::new(Vec::new()),
        metrics: Metrics::from_global(&global),
        width: Cell::new(ASSUMED_WIDTH),
        published_romanization: Cell::new(state.lyrics_romanization_shown.get()),
        clock: clock::SongClock::new(),
        nudge: Cell::new(Nudge::AS_WRITTEN),
        print: Cell::new(None),
        save_offer: Cell::new(None),
        gesture: Cell::new(None),
        pinned: Cell::new(None),
        pinned_at_ms: Cell::new(0),
        published_cut: Cell::new(None),
        holding: RefCell::new(None),
        claim_ticket: Cell::new(0),
        lookup: RefCell::new(None),
        reseed: RefCell::new(None),
        model,
        timing: timing::TimingUi::new(ui, state),
    });

    wire_toggles(ui, state, &ly);
    wire_panel_input(ui, &ly);
    wire_nudge(ui, state, &ly);

    ly
}

/// The header's switch and the three menu rows the Settings card carries as well.
fn wire_toggles(ui: &AppWindow, state: &AppState, ly: &Rc<LyricsUi>) {
    let global = ui.global::<Lyrics>();

    // Off the shadows, the Settings card writing the same fields. Every handler is the card's, so
    // the two controls of a switch can't drift; what's left here is what each owes the panel.
    global.set_enabled(state.lyrics_enabled.get());
    {
        let persist = lyrics_settings::enabled_handler(ui, state);
        let state = state.clone();
        let ly_toggle = ly.clone();
        global.on_set_enabled(move |on| {
            persist(on);
            // On, a sheet is looked up now rather than at the next track; off, the reseed releases
            // what it holds.
            ly_toggle.kick();
            // The store stops growing here just as it does on a close, which skips its own prune
            // while lyrics are off.
            if !on {
                tasks::lyrics_cache::spawn(&tasks::TaskSpawner::from_state(&state), &state);
            }
        });
    }

    global.set_romanization_shown(state.lyrics_romanization_shown.get());
    {
        let persist = lyrics_settings::romanization_handler(ui, state);
        let weak = ui.as_weak();
        let ly_remeasure = ly.clone();
        global.on_set_romanization_shown(move |shown| {
            persist(shown);
            // Nothing is resolved again: the rows already carry the romanization, so the flip is a
            // re-measure of the sheet on screen against the heights it is now drawn at.
            if let Some(ui) = weak.upgrade() {
                follow::remeasure(&ui, &ly_remeasure);
            }
        });
    }

    global.set_online_enabled(state.lyrics_online_enabled.get());
    global.on_set_online_enabled(with_panel_reask(
        ui,
        ly,
        lyrics_settings::online_handler(ui, state),
    ));

    global.set_auto_lookup(state.lyrics_auto_lookup.get());
    global.on_set_auto_lookup(with_panel_reask(
        ui,
        ly,
        lyrics_settings::auto_lookup_handler(ui, state),
    ));
}

/// A switch deciding whether the directory is asked, plus what it owes the panel. On, the claim
/// goes too: `reseed` dedupes on the sheet it holds, here the empty answer the switch just
/// invalidated. Off re-runs only an empty panel, so it stops naming a lookup that can no longer
/// run while a sheet on screen is kept.
fn with_panel_reask(
    ui: &AppWindow,
    ly: &Rc<LyricsUi>,
    persist: impl Fn(bool) + 'static,
) -> impl Fn(bool) + 'static {
    let weak = ui.as_weak();
    let ly = ly.clone();
    move |on| {
        persist(on);
        let Some(ui) = weak.upgrade() else { return };
        if on || ly.rows.borrow().is_empty() {
            ly.reload(&ui);
        }
    }
}

/// What the sheet reports back: the width it was laid out at, the pointer over it, the follow
/// tick, and a click asking to be taken to a line.
fn wire_panel_input(ui: &AppWindow, ly: &Rc<LyricsUi>) {
    let global = ui.global::<Lyrics>();

    {
        let weak = ui.as_weak();
        let ly = ly.clone();
        global.on_report_width(move |width| {
            // A pixel either way changes no wrap, and this arrives on every tick.
            if (ly.width.get() - width).abs() < 1.0 {
                return;
            }
            let Some(ui) = weak.upgrade() else { return };
            ly.width.set(width);
            follow::remeasure(&ui, &ly);
        });
    }

    {
        let weak = ui.as_weak();
        let ly = ly.clone();
        global.on_hover_at(move |y| {
            let Some(ui) = weak.upgrade() else { return };
            let found = follow::row_at(&ly.offsets.borrow(), &ly.rows.borrow(), ly.metrics, y);
            let index = index_as_i32(found);
            // `Property::set` is value-compared, so the rows are only dirtied when the pointer
            // crosses from one line to the next rather than on every motion event.
            ui.global::<Lyrics>().set_hover_index(index);
        });
    }

    {
        let weak = ui.as_weak();
        let ly = ly.clone();
        global.on_tick(move || {
            let Some(ui) = weak.upgrade() else { return };
            follow::follow(&ui, &ly);
        });
    }

    {
        let weak = ui.as_weak();
        let ly = ly.clone();
        global.on_seek_at(move |y| {
            let Some(ui) = weak.upgrade() else { return };
            follow::seek_at(&ui, &ly, y);
        });
    }
}

/// The menu's timing stepper.
fn wire_nudge(ui: &AppWindow, state: &AppState, ly: &Rc<LyricsUi>) {
    let global = ui.global::<Lyrics>();
    global.set_nudge_limit_ms(Nudge::LIMIT_MS);

    {
        let weak = ui.as_weak();
        let ly = ly.clone();
        global.on_step_nudge(move |direction, held_ticks| {
            let Some(ui) = weak.upgrade() else { return };
            if held_ticks == 0 {
                ly.latch_gesture();
            }
            let step = if direction < 0 { NudgeStep::Earlier } else { NudgeStep::Later };
            step_nudge(&ui, &ly, step);
        });
    }

    {
        let state = state.clone();
        let ly = ly.clone();
        global.on_commit_nudge(move || {
            let Some(NudgeGesture { track_id, kept }) = ly.gesture.take() else { return };
            let task_state = state.clone();
            state.runtime.spawn(async move {
                if let Err(e) = library::lyrics::keep_nudge(&task_state, track_id, kept).await {
                    log::warn!("ui::now_playing lyrics nudge for {track_id}: {}", describe(&e));
                }
            });
        });
    }
}

/// One step of a press or its hold, moving only the sheet the press found.
fn step_nudge(ui: &AppWindow, ly: &LyricsUi, step: NudgeStep) {
    let Some(mut gesture) = ly.gesture.get() else { return };
    let on_its_sheet = ly.nudge_target() == Some((gesture.track_id, gesture.kept.print));
    if !on_its_sheet {
        return;
    }

    gesture.kept.nudge = gesture.kept.nudge.stepped(step);
    ly.gesture.set(Some(gesture));
    ly.nudge.set(gesture.kept.nudge);
    ly.publish_nudge(ui);
    // Now rather than at the next tick, which a paused panel takes only now and then.
    follow::follow(ui, ly);
}

#[cfg(test)]
#[path = "tests/lyrics_tests.rs"]
mod tests;
