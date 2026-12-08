//! The lyrics timing editor's Rust half: the open draft, what it shows, and where its changes go.
//!
//! **Only Cancel drops changes.** Every other way the editor goes (a track change, leaving Now
//! Playing, lyrics switched off, any reload of the sheet) keeps them for the track, so Edit timing
//! there picks them back up. A save in flight owns its draft: the write reloads the sheet itself,
//! which is no way out.

mod kept;
mod rows;
mod wire;

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::{Rc, Weak as RcWeak};
use std::sync::Arc;
use std::time::Instant;

use async_compat::Compat;
use slint::{ComponentHandle, ModelRc, VecModel, Weak};

use super::sheet::{self, Shown, playing_track};
use super::{LyricsUi, NowPlayingState, follow};
use crate::ui::callbacks::macros::spawn_logged_sync;
use crate::ui::undo::{Removal, UndoWindow};
use melodia_app::library;
use melodia_app::library::lyrics::timing::Draft;
use melodia_app::state::AppState;
use melodia_core::entities::track::TrackSummary;
use melodia_core::error::{AppError, describe};
use melodia_core::utils::toast::{self, ToastKind};
use melodia_ui::{AppWindow, LyricsTiming, Player, TimingRow, TimingWord};

pub(crate) use wire::wire_timing;

pub(crate) struct TimingUi {
    session: RefCell<Option<Session>>,
    /// A save in flight whose editor has gone, kept for its track if the save fails.
    landing: RefCell<Option<(Arc<TrackSummary>, Draft)>>,
    kept: kept::Kept,
    model: Rc<VecModel<TimingRow>>,
    words: Rc<VecModel<TimingWord>>,
    /// The sung row and word last written, so a tick that leaves them writes nothing.
    sung: Cell<(i32, i32)>,
    state: AppState,
}

struct Session {
    track: Arc<TrackSummary>,
    draft: Draft,
    selected: Option<usize>,
    /// The selected line's word that Set to now and the word controls act on, `None` for the line.
    word: Option<usize>,
    shown: Shown,
    saving: bool,
}

impl Session {
    /// Picks the line at `row`, its word pick kept only where the line is already picked.
    fn pick_row(&mut self, row: usize) {
        if self.selected != Some(row) {
            self.word = None;
        }
        self.selected = Some(row);
    }
}

/// What a session leaves once it ends.
struct Ended {
    track: Arc<TrackSummary>,
    draft: Draft,
    saving: bool,
}

/// What the panel shows once the editor goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelAfter {
    /// The sheet as the editor found it.
    Restored,
    /// The draft, saved, until the write's own reload replaces it.
    AsDrafted,
}

impl TimingUi {
    pub(super) fn new(ui: &AppWindow, state: &AppState) -> Self {
        let model: Rc<VecModel<TimingRow>> = Rc::new(VecModel::default());
        let words: Rc<VecModel<TimingWord>> = Rc::new(VecModel::default());
        let global = ui.global::<LyricsTiming>();
        global.set_rows(ModelRc::from(model.clone()));
        global.set_words(ModelRc::from(words.clone()));
        Self {
            session: RefCell::new(None),
            landing: RefCell::new(None),
            kept: kept::Kept::default(),
            model,
            words,
            sung: Cell::new((-1, -1)),
            state: state.clone(),
        }
    }

    fn is_open(&self) -> bool {
        self.session.borrow().is_some()
    }

    /// Closes the editor on any way out but Cancel and Save, keeping its changes for the track.
    pub(super) fn suspend(&self, ui: &AppWindow, ly: &LyricsUi) {
        let Some(Ended { track, draft, saving }) = self.end(ui, ly, PanelAfter::Restored) else {
            return;
        };
        if saving {
            *self.landing.borrow_mut() = Some((track, draft));
            return;
        }
        if draft.is_edited() {
            toast::notify(ToastKind::LyricsTimingKept, track.title.clone());
            self.kept.keep(track, draft);
        }
    }

    /// Lights the row the song is in, and the picked line's word, by the editor's own rows: in a
    /// narrow window the panel that would show them isn't there.
    pub(super) fn follow(&self, ui: &AppWindow, position_ms: f64) {
        let sung = {
            let session = self.session.borrow();
            let Some(session) = session.as_ref() else {
                return;
            };
            let draft = &session.draft;
            let row = last_due(draft.rows().map(|row| row.at_ms), position_ms);
            let word = row
                .filter(|&row| session.selected == Some(row))
                .and_then(|row| last_due(draft.words(row).map(|word| word.at_ms), position_ms));
            (row_index(row), row_index(word))
        };
        let (row, word) = sung;
        let (was_row, was_word) = self.sung.replace(sung);
        let global = ui.global::<LyricsTiming>();
        if was_row != row {
            global.set_sung_index(row);
        }
        if was_word != word {
            global.set_sung_word(word);
        }
    }

    fn begin(&self, ui: &AppWindow, ly: &LyricsUi, track: Arc<TrackSummary>, draft: Draft) {
        sheet::end_lookup(ly);
        let selected = first_pick(&draft, follow::song_position(ui, ly));
        let shown = Shown::of(ui, ly);
        let session = Session { track, draft, selected, word: None, shown, saving: false };
        *self.session.borrow_mut() = Some(session);
        self.stop_at_track_end(true);
        ui.global::<LyricsTiming>().set_open(true);
        self.refresh(ui, ly);
    }

    /// The kept draft where it still matches the file, else one opened afresh. One whose check
    /// failed is kept again, so a read that failed once loses nothing.
    async fn loaded(
        &self,
        track: &Arc<TrackSummary>,
        kept: Option<Draft>,
    ) -> Result<Draft, AppError> {
        if let Some(kept) = kept {
            match kept.matches_disk(&self.state, track).await {
                Ok(true) => return Ok(kept),
                Ok(false) => toast::notify(ToastKind::LyricsTimingStale, track.title.clone()),
                Err(e) => {
                    self.kept.keep(Arc::clone(track), kept);
                    return Err(e);
                }
            }
        }
        Draft::open(&self.state, track).await
    }

    /// Writes the session's rows, words and flags, then shows its draft in the panel.
    fn refresh(&self, ui: &AppWindow, ly: &LyricsUi) {
        let preview = {
            let session = self.session.borrow();
            let Some(session) = session.as_ref() else {
                return;
            };
            rows::publish(&self.model, session.draft.rows().map(rows::timing_row).collect());
            self.publish_words(ui, session);
            let global = ui.global::<LyricsTiming>();
            global.set_selected(row_index(session.selected));
            global.set_unsaved(session.draft.is_edited());
            global.set_saving(session.saving);
            global.set_untimed_count(row_index(Some(session.draft.untimed_count())));
            session.draft.preview()
        };
        // Past the borrow: publishing re-enters `follow` above.
        if let Some(sheet) = preview {
            sheet::show_draft(ui, ly, &sheet);
        }
    }

    fn publish_words(&self, ui: &AppWindow, session: &Session) {
        let words = session
            .selected
            .map_or_default(|row| session.draft.words(row).map(rows::timing_word).collect());
        rows::publish(&self.words, words);
        ui.global::<LyricsTiming>().set_picked_word(row_index(session.word));
    }

    /// Runs `edit` on the open draft, refused while a save is in flight, and shows the outcome.
    fn edit(
        &self,
        ui: &AppWindow,
        ly: &LyricsUi,
        edit: impl FnOnce(&mut Session) -> Result<(), AppError>,
    ) {
        let outcome = {
            let mut session = self.session.borrow_mut();
            match session.as_mut() {
                Some(session) if !session.saving => edit(session),
                _ => return,
            }
        };
        if let Err(e) = outcome {
            refused(&e);
        }
        self.refresh(ui, ly);
    }

    fn select(&self, ui: &AppWindow, row: usize) {
        if let Some(session) = self.session.borrow_mut().as_mut() {
            session.pick_row(row);
            self.publish_words(ui, session);
            ui.global::<LyricsTiming>().set_selected(row_index(Some(row)));
        }
    }

    fn pick_word(&self, ui: &AppWindow, word: usize) {
        if let Some(session) = self.session.borrow_mut().as_mut() {
            session.word = Some(word);
            ui.global::<LyricsTiming>().set_picked_word(row_index(Some(word)));
        }
    }

    /// Stamps the line, or its picked word, where the song is, and picks what comes after it, so a
    /// sheet is timed by pressing along with it. The pick follows lines rather than rows: the stamp
    /// can carry its line past others still timed out of place.
    fn set_now(&self, ui: &AppWindow, ly: &LyricsUi, row: usize, word: Option<usize>) {
        let at_ms = pressed_ms(follow::song_position(ui, ly));
        self.edit(ui, ly, |session| {
            let draft = &mut session.draft;
            let (stamped, next) = (draft.line_at(row), draft.line_at(row + 1));
            let Some(word) = word else {
                draft.stamp(row, at_ms)?;
                session.selected = next.or(stamped).and_then(|line| draft.listed_at(line));
                session.word = None;
                return Ok(());
            };
            draft.stamp_word(row, word, at_ms)?;
            let here = stamped.and_then(|line| draft.listed_at(line));
            let next = next.and_then(|line| draft.listed_at(line));
            let holds = |row: usize, word: usize| word < draft.words(row).len();
            (session.selected, session.word) = match (here, next) {
                (Some(here), _) if holds(here, word + 1) => (Some(here), Some(word + 1)),
                // On to the next line's words, or the line itself where it has none.
                (_, Some(next)) => (Some(next), holds(next, 0).then_some(0)),
                (here, None) => (here, Some(word)),
            };
            Ok(())
        });
    }

    /// Splices a keystroke into the line at `row`. Where the line reads back otherwise than typed,
    /// refused or folded, the field is put back to what it reads.
    fn edit_text(&self, ui: &AppWindow, ly: &LyricsUi, row: usize, typed: &str, cursor: usize) {
        let mut put_back = true;
        self.edit(ui, ly, |session| {
            session.pick_row(row);
            let words = session.draft.words(row).len();
            session.draft.edit_text(row, typed, cursor)?;
            // The pick is by place, which a word added or dropped shifts onto a neighbour.
            if session.draft.words(row).len() != words {
                session.word = None;
            }
            put_back = session.draft.rows().nth(row).is_none_or(|line| line.text != typed);
            Ok(())
        });
        if put_back {
            let global = ui.global::<LyricsTiming>();
            global.set_text_reset(global.get_text_reset().wrapping_add(1));
        }
    }

    /// Seeks to the line and plays from there, the panel's clock jumping with it so the line
    /// lights on the click rather than at the next position tick.
    fn play_from(&self, ui: &AppWindow, ly: &LyricsUi, row: usize) {
        self.select(ui, row);
        let at_ms = {
            let session = self.session.borrow();
            session.as_ref().and_then(|session| session.draft.rows().nth(row)?.at_ms)
        };
        let Some(at_ms) = at_ms else { return };
        let song_ms = clamp_ms(at_ms);
        ly.clock.jump_to(song_ms, Instant::now());
        ui.global::<Player>().set_seek_pending_ms(song_ms);

        let s = self.state.clone();
        let ctx = s.playback_ctx();
        library::playback::request_seek(&ctx, at_ms.unsigned_abs());
        spawn_logged_sync!(s, "lyrics timing play from", library::playback::player_play_from(&ctx));
    }

    /// Cancel, refused while a save is in flight, which owns the draft.
    fn close(&self, ui: &AppWindow, ly: &LyricsUi, undo: &UndoWindow, np: RcWeak<NowPlayingState>) {
        let saving = self.session.borrow().as_ref().is_some_and(|session| session.saving);
        if saving {
            return;
        }
        let Some(Ended { track, draft, .. }) = self.end(ui, ly, PanelAfter::Restored) else {
            return;
        };
        if draft.is_edited() {
            undo.offer(Removal::LyricsTiming(TimingUndo { track, draft, np }));
        }
    }

    fn save(&self, ui: &AppWindow, np: &Rc<NowPlayingState>) {
        let (save, track) = {
            let mut session = self.session.borrow_mut();
            let Some(session) = session.as_mut().filter(|s| !s.saving && s.draft.is_edited())
            else {
                return;
            };
            session.saving = true;
            (session.draft.to_save(), session.track.clone())
        };
        ui.global::<LyricsTiming>().set_saving(true);

        let state = self.state.clone();
        let weak = ui.as_weak();
        let np = np.clone();
        on_ui_thread("lyrics timing save", async move {
            let outcome = save.write(&state, &track).await;
            let Some(ui) = weak.upgrade() else { return };
            np.lyrics.timing.saved(&ui, &np.lyrics, &track, outcome);
        });
    }

    fn saved(
        &self,
        ui: &AppWindow,
        ly: &LyricsUi,
        track: &Arc<TrackSummary>,
        outcome: Result<(), AppError>,
    ) {
        let open_on_it =
            self.session.borrow().as_ref().is_some_and(|s| s.saving && s.track.id == track.id);
        let gone = self.landing.borrow_mut().take_if(|(kept_for, _)| kept_for.id == track.id);
        match outcome {
            Ok(()) => {
                toast::notify(ToastKind::LyricsSaved, track.title.clone());
                if open_on_it {
                    self.end(ui, ly, PanelAfter::AsDrafted);
                }
            }
            Err(e) => {
                refused(&e);
                if open_on_it {
                    if let Some(session) = self.session.borrow_mut().as_mut() {
                        session.saving = false;
                    }
                    self.refresh(ui, ly);
                } else if let Some((track, draft)) = gone {
                    toast::notify(ToastKind::LyricsTimingKept, track.title.clone());
                    self.kept.keep(track, draft);
                }
            }
        }
    }

    fn end(&self, ui: &AppWindow, ly: &LyricsUi, after: PanelAfter) -> Option<Ended> {
        let Session { track, draft, shown, saving, .. } = self.session.borrow_mut().take()?;
        self.stop_at_track_end(false);
        self.model.set_vec(Vec::new());
        self.words.set_vec(Vec::new());
        self.sung.set((-1, -1));
        let global = ui.global::<LyricsTiming>();
        global.set_open(false);
        global.set_saving(false);
        global.set_selected(-1);
        global.set_picked_word(-1);
        global.set_sung_index(-1);
        global.set_sung_word(-1);
        if after == PanelAfter::Restored {
            sheet::restore(ui, ly, shown);
        }
        Some(Ended { track, draft, saving })
    }

    /// Held for as long as the editor is open, so a song being timed stops at its end rather than
    /// running on into the next, which would close the editor.
    fn stop_at_track_end(&self, armed: bool) {
        let ctx = self.state.playback_ctx();
        if let Err(e) = library::playback::player_set_timing_editor_stop(&ctx, armed) {
            log::warn!("lyrics timing stop at track end: {}", describe(&e));
        }
    }
}

/// Cancel's undo: the changes kept for their track again, and the editor reopened on them where
/// that track's sheet is still in Now Playing.
pub struct TimingUndo {
    track: Arc<TrackSummary>,
    draft: Draft,
    np: RcWeak<NowPlayingState>,
}

impl TimingUndo {
    pub fn restore(self, ui: &Weak<AppWindow>) {
        let Some(np) = self.np.upgrade() else { return };
        let track_id = self.track.id;
        np.lyrics.timing.kept.keep(self.track, self.draft);
        if np.open.get() && np.lyrics.holds(track_id) {
            open_editor(ui, &np);
        }
    }
}

/// Opens the editor on the playing track's sheet, picking up the changes kept for it where the
/// file and its nudge haven't moved since.
fn open_editor(weak: &Weak<AppWindow>, np: &Rc<NowPlayingState>) {
    let Some(track) = playing_track(np) else { return };
    let ly = &np.lyrics;
    if ly.timing.is_open() || !ly.holds(track.id) {
        return;
    }
    let kept = ly.timing.kept.take(track.id);

    let (weak, np) = (weak.clone(), np.clone());
    on_ui_thread("lyrics timing open", async move {
        let draft = match np.lyrics.timing.loaded(&track, kept).await {
            Ok(draft) => draft,
            Err(e) => return refused(&e),
        };
        let Some(ui) = weak.upgrade() else { return };
        let ly = &np.lyrics;
        // The file was read off this thread, and the song may have moved on meanwhile.
        let still_playing = playing_track(&np).is_some_and(|playing| playing.id == track.id);
        if ly.timing.is_open() || !ly.holds(track.id) || !still_playing {
            if draft.is_edited() {
                ly.timing.kept.keep(track, draft);
            }
            return;
        }
        ly.timing.begin(&ui, ly, track, draft);
    });
}

fn refused(e: &AppError) {
    sheet::report_failure("lyrics timing", e);
}

fn on_ui_thread(label: &'static str, task: impl Future<Output = ()> + 'static) {
    if let Err(e) = slint::spawn_local(Compat::new(task)) {
        log::warn!("{label} spawn_local: {}", describe(&e));
    }
}

fn row_index(row: Option<usize>) -> i32 {
    row.and_then(|row| i32::try_from(row).ok()).unwrap_or(-1)
}

/// The last of `times` the song has reached, in the order they are listed: a later one not yet
/// due stops the walk, as the panel stops lighting there. An untimed one is passed over.
fn last_due(times: impl Iterator<Item = Option<i64>>, position_ms: f64) -> Option<usize> {
    times
        .enumerate()
        .filter_map(|(index, at_ms)| Some((index, at_ms?)))
        .take_while(|&(_, at_ms)| f64::from(clamp_ms(at_ms)) <= position_ms)
        .last()
        .map(|(index, _)| index)
}

/// The row Set to now is ready on as the editor opens: the first with no time on a sheet being
/// timed from scratch, else the next to be sung, or the last once the song is past them all.
fn first_pick(draft: &Draft, position_ms: f64) -> Option<usize> {
    let settable = || draft.rows().enumerate().filter(|(_, row)| row.settable);
    let untimed = settable().find(|(_, row)| row.at_ms.is_none());
    let ahead = || {
        settable().find(|(_, row)| {
            row.at_ms.is_some_and(|at_ms| f64::from(clamp_ms(at_ms)) > position_ms)
        })
    };
    untimed.or_else(ahead).or_else(|| settable().last()).map(|(row, _)| row)
}

/// A time as the panel's clock and the `Player` global carry it, saturating at an `i32`'s reach.
fn clamp_ms(at_ms: i64) -> i32 {
    i32::try_from(at_ms).unwrap_or(i32::MAX)
}

/// What a press of Set to now is rounded to: a stamp the editor adds is written to the hundredth,
/// and a press's millisecond, noise anyway, would widen it and every stamp added after it.
const PRESS_GRAIN_MS: f64 = 10.0;

#[expect(
    clippy::cast_possible_truncation,
    reason = "a song position, rounded and far inside an i64's range"
)]
fn pressed_ms(position_ms: f64) -> i64 {
    ((position_ms / PRESS_GRAIN_MS).round() * PRESS_GRAIN_MS).max(0.0) as i64
}
