//! The lyrics timing editor's Rust half: the open draft, what it shows, and where its changes go.
//!
//! **Only Cancel drops changes.** Every other way the editor goes (a track change, leaving Now
//! Playing, lyrics switched off, any reload of the sheet) keeps them for the track, so Edit timing
//! there picks them back up. A save in flight owns its draft: the write reloads the sheet itself,
//! which is no way out.

mod kept;
mod rows;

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
use melodia_core::entities::lyrics::NudgeStep;
use melodia_core::entities::track::TrackSummary;
use melodia_core::error::{AppError, describe};
use melodia_core::utils::toast::{self, ToastKind};
use melodia_ui::{AppWindow, LyricsTiming, Player, TimingRow};

pub(crate) struct TimingUi {
    session: RefCell<Option<Session>>,
    /// A save in flight whose editor has gone, kept for its track if the save fails.
    landing: RefCell<Option<(Arc<TrackSummary>, Draft)>>,
    kept: kept::Kept,
    model: Rc<VecModel<TimingRow>>,
    /// The sung row last written, so a tick that leaves it writes nothing.
    sung: Cell<i32>,
    state: AppState,
}

struct Session {
    track: Arc<TrackSummary>,
    draft: Draft,
    selected: Option<usize>,
    shown: Shown,
    saving: bool,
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
        ui.global::<LyricsTiming>().set_rows(ModelRc::from(model.clone()));
        Self {
            session: RefCell::new(None),
            landing: RefCell::new(None),
            kept: kept::Kept::default(),
            model,
            sung: Cell::new(-1),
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

    /// Lights the row the song is in, by the editor's own rows: in a narrow window the panel that
    /// would show it isn't there.
    pub(super) fn follow(&self, ui: &AppWindow, position_ms: f64) {
        let sung = {
            let session = self.session.borrow();
            let Some(session) = session.as_ref() else {
                return;
            };
            session
                .draft
                .rows()
                .enumerate()
                .filter_map(|(index, row)| Some((index, row.at_ms?)))
                .take_while(|&(_, at_ms)| f64::from(clamp_ms(at_ms)) <= position_ms)
                .last()
                .map(|(index, _)| index)
        };
        let index = sung.and_then(|index| i32::try_from(index).ok()).unwrap_or(-1);
        if self.sung.replace(index) != index {
            ui.global::<LyricsTiming>().set_sung_index(index);
        }
    }

    fn begin(&self, ui: &AppWindow, ly: &LyricsUi, track: Arc<TrackSummary>, draft: Draft) {
        sheet::end_lookup(ly);
        let selected = first_pick(&draft, follow::song_position(ui, ly));
        let shown = Shown::of(ui, ly);
        *self.session.borrow_mut() = Some(Session { track, draft, selected, shown, saving: false });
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

    /// Writes the session's rows and flags, then shows its draft in the panel.
    fn refresh(&self, ui: &AppWindow, ly: &LyricsUi) {
        let preview = {
            let session = self.session.borrow();
            let Some(session) = session.as_ref() else {
                return;
            };
            rows::publish(&self.model, session.draft.rows());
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
            session.selected = Some(row);
            ui.global::<LyricsTiming>().set_selected(row_index(Some(row)));
        }
    }

    /// Stamps the line where the song is and picks the one listed after it, so a sheet is timed by
    /// pressing along with it. The pick follows lines rather than rows: the stamp can carry its
    /// line past others still timed out of place.
    fn set_now(&self, ui: &AppWindow, ly: &LyricsUi, row: usize) {
        let at_ms = pressed_ms(follow::song_position(ui, ly));
        self.edit(ui, ly, |session| {
            let draft = &mut session.draft;
            let (stamped, next) = (draft.line_at(row), draft.line_at(row + 1));
            draft.stamp(row, at_ms)?;
            session.selected = next.or(stamped).and_then(|line| draft.listed_at(line));
            Ok(())
        });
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
        self.sung.set(-1);
        let global = ui.global::<LyricsTiming>();
        global.set_open(false);
        global.set_saving(false);
        global.set_selected(-1);
        global.set_sung_index(-1);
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

pub(crate) fn wire_timing(ui: &AppWindow, np_state: &Rc<NowPlayingState>, undo: &Rc<UndoWindow>) {
    let global = ui.global::<LyricsTiming>();
    let weak = ui.as_weak();

    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_open_editor(move || open_editor(&weak, &np));
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_select(move |row| {
            let (Some(ui), Some(row)) = (weak.upgrade(), row_of(row)) else { return };
            np.lyrics.timing.select(&ui, row);
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_step(move |row, direction| {
            let (Some(ui), Some(row)) = (weak.upgrade(), row_of(row)) else { return };
            let step = if direction < 0 { NudgeStep::Earlier } else { NudgeStep::Later };
            np.lyrics.timing.edit(&ui, &np.lyrics, |session| {
                session.selected = Some(row);
                session.draft.step(row, step)
            });
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_set_time(move |row, text| {
            let (Some(ui), Some(row)) = (weak.upgrade(), row_of(row)) else { return };
            np.lyrics.timing.edit(&ui, &np.lyrics, |session| {
                session.selected = Some(row);
                let at_ms = rows::parsed(&text).ok_or_else(|| {
                    AppError::validation_msg("A time reads like 1:23.45, minutes then seconds")
                })?;
                session.draft.set_time(row, at_ms)
            });
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_set_now(move |row| {
            let (Some(ui), Some(row)) = (weak.upgrade(), row_of(row)) else { return };
            np.lyrics.timing.set_now(&ui, &np.lyrics, row);
        });
    }
    {
        let (weak, np) = (weak.clone(), np_state.clone());
        global.on_play_from(move |row| {
            let (Some(ui), Some(row)) = (weak.upgrade(), row_of(row)) else { return };
            np.lyrics.timing.play_from(&ui, &np.lyrics, row);
        });
    }
    {
        let (weak, np, undo) = (weak.clone(), np_state.clone(), undo.clone());
        global.on_close(move || {
            let Some(ui) = weak.upgrade() else { return };
            np.lyrics.timing.close(&ui, &np.lyrics, &undo, Rc::downgrade(&np));
        });
    }
    {
        let np = np_state.clone();
        global.on_save(move || {
            let Some(ui) = weak.upgrade() else { return };
            np.lyrics.timing.save(&ui, &np);
        });
    }
}

fn refused(e: &AppError) {
    sheet::report_failure("lyrics timing", e);
}

fn on_ui_thread(label: &'static str, task: impl Future<Output = ()> + 'static) {
    if let Err(e) = slint::spawn_local(Compat::new(task)) {
        log::warn!("{label} spawn_local: {}", describe(&e));
    }
}

fn row_of(row: i32) -> Option<usize> {
    usize::try_from(row).ok()
}

fn row_index(row: Option<usize>) -> i32 {
    row.and_then(|row| i32::try_from(row).ok()).unwrap_or(-1)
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
