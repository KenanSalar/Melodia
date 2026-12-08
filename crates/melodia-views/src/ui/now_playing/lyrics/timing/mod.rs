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
use std::collections::HashSet;
use std::future::Future;
use std::rc::{Rc, Weak as RcWeak};
use std::sync::Arc;
use std::time::Instant;

use async_compat::Compat;
use slint::{ComponentHandle, ModelRc, VecModel, Weak};

use super::sheet::{self, Shown, playing_track};
use super::{LyricsUi, NowPlayingState, follow};
use crate::ui::callbacks::macros::spawn_logged_sync;
use crate::ui::model_diff;
use crate::ui::undo::{Removal, UndoWindow};
use melodia_app::library;
use melodia_app::library::lyrics::timing::{Draft, LineId};
use melodia_app::state::AppState;
use melodia_core::entities::track::TrackSummary;
use melodia_core::error::{AppError, describe};
use melodia_core::utils::toast::{self, ToastKind};
use melodia_ui::{AppWindow, LyricsState, LyricsTiming, Player, TimingRow};
use rows::Listed;

pub(crate) use wire::wire_timing;

pub(crate) struct TimingUi {
    session: RefCell<Option<Session>>,
    /// A save in flight whose editor has gone, kept for its track if the save fails.
    landing: RefCell<Option<(Arc<TrackSummary>, Draft)>>,
    /// A track whose editor opens once the panel's lookup of its sheet lands. Set before the
    /// reload's `sheet::release`, which leaves it.
    awaited: Cell<Option<i64>>,
    kept: kept::Kept,
    model: Rc<VecModel<TimingRow>>,
    /// The listed rows of the sung line and word last written, so a tick that leaves them writes
    /// nothing.
    sung: Cell<(i32, i32)>,
    state: AppState,
}

struct Session {
    track: Arc<TrackSummary>,
    draft: Draft,
    picked: Option<Listed>,
    /// The lines listing their words under them, by line, so a line re-sorted by its new time
    /// takes its words along.
    expanded: HashSet<LineId>,
    /// The line Set to now's walk expanded, for the walk to collapse again as it leaves.
    walk_opened: Option<LineId>,
    /// What each of the model's rows is, as last published.
    listed: Vec<Listed>,
    shown: Shown,
    saving: bool,
}

impl Session {
    fn is_expanded(&self, row: usize) -> bool {
        self.draft.line_at(row).is_some_and(|line| self.expanded.contains(&line))
    }

    fn listed_row(&self, entry: Listed) -> Option<usize> {
        self.listed.iter().position(|&listed| listed == entry)
    }

    /// Stamps the line where the song is, then picks the line listed after it before the stamp,
    /// wherever the stamp moved it.
    fn stamp_line(&mut self, row: usize, at_ms: i64) -> Result<(), AppError> {
        let draft = &mut self.draft;
        let (stamped, next) = (draft.line_at(row), draft.line_at(row + 1));
        draft.stamp(row, at_ms)?;
        self.picked = next.or(stamped).and_then(|line| draft.listed_at(line)).map(Listed::Line);
        Ok(())
    }

    /// Stamps the word where the song is, then picks the next word, else the next line's first
    /// word, or that line itself where it has none.
    fn stamp_word(&mut self, row: usize, word: usize, at_ms: i64) -> Result<(), AppError> {
        let draft = &mut self.draft;
        let (stamped, next) = (draft.line_at(row), draft.line_at(row + 1));
        draft.stamp_word(row, word, at_ms)?;
        let here = stamped.and_then(|line| draft.listed_at(line));
        let holds = |row: usize, word: usize| word < draft.words(row).len();
        if let Some(here) = here.filter(|&here| holds(here, word + 1)) {
            self.picked = Some(Listed::Word(here, word + 1));
            return Ok(());
        }
        let Some((next, next_row)) = next.and_then(|line| Some((line, draft.listed_at(line)?)))
        else {
            self.picked = here.map(|here| Listed::Word(here, word));
            return Ok(());
        };
        let has_words = holds(next_row, 0);
        self.picked =
            Some(if has_words { Listed::Word(next_row, 0) } else { Listed::Line(next_row) });
        self.walk_on(stamped, next, has_words);
        Ok(())
    }

    /// Expands the line the walk enters where it has words, and collapses the one it leaves where
    /// the walk expanded it, so timing word by word moves down the list a line at a time.
    fn walk_on(&mut self, left: Option<LineId>, entered: LineId, has_words: bool) {
        if let Some(opened) = self.walk_opened.take_if(|opened| Some(*opened) == left) {
            self.expanded.remove(&opened);
        }
        if has_words && self.expanded.insert(entered) {
            self.walk_opened = Some(entered);
        }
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
        ui.global::<LyricsTiming>().set_rows(ModelRc::from(model.clone()));
        Self {
            session: RefCell::new(None),
            landing: RefCell::new(None),
            awaited: Cell::new(None),
            kept: kept::Kept::default(),
            model,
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

    /// [`Self::suspend`] as the view closes, which also ends a wait for a sheet to open on.
    pub(super) fn leave_view(&self, ui: &AppWindow, ly: &LyricsUi) {
        self.awaited.set(None);
        self.suspend(ui, ly);
    }

    fn await_sheet(&self, track_id: i64) {
        self.awaited.set(Some(track_id));
    }

    /// Lights the line the song is in, and its word where its words are listed, by the editor's own
    /// rows: in a narrow window the panel that would show them isn't there.
    pub(super) fn follow(&self, ui: &AppWindow, position_ms: f64) {
        let sung = {
            let session = self.session.borrow();
            let Some(session) = session.as_ref() else {
                return;
            };
            let draft = &session.draft;
            let line = last_due(draft.rows().map(|row| row.at_ms), position_ms);
            let word = line.filter(|&row| session.is_expanded(row)).and_then(|row| {
                let word = last_due(draft.words(row).map(|word| word.at_ms), position_ms)?;
                Some(Listed::Word(row, word))
            });
            let line = line.map(Listed::Line);
            let listed_row =
                |entry: Option<Listed>| entry.and_then(|entry| session.listed_row(entry));
            (row_index(listed_row(line)), row_index(listed_row(word)))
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
        let picked = first_pick(&draft, follow::song_position(ui, ly)).map(Listed::Line);
        let shown = Shown::of(ui, ly);
        let session = Session {
            track,
            draft,
            picked,
            expanded: HashSet::new(),
            walk_opened: None,
            listed: Vec::new(),
            shown,
            saving: false,
        };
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

    /// Writes the session's rows and flags, then shows its draft in the panel.
    fn refresh(&self, ui: &AppWindow, ly: &LyricsUi) {
        let preview = {
            let mut session = self.session.borrow_mut();
            let Some(session) = session.as_mut() else {
                return;
            };
            self.publish_rows(ui, session);
            let global = ui.global::<LyricsTiming>();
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

    fn publish_rows(&self, ui: &AppWindow, session: &mut Session) {
        let (listed, rows) = rows::listing(&session.draft, |row| session.is_expanded(row));
        session.listed = listed;
        model_diff::splice_rows(&self.model, rows);
        let selected = row_index(session.picked.and_then(|picked| session.listed_row(picked)));
        let global = ui.global::<LyricsTiming>();
        global.set_selected(selected);
        // The field is the pick's, moved where a copy of its line above gains or loses a word.
        if global.get_text_row() >= 0 {
            global.set_text_row(selected);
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

    /// [`Self::edit`] on the line or word listed at `row`, picked first.
    fn edit_at(
        &self,
        ui: &AppWindow,
        ly: &LyricsUi,
        row: usize,
        edit: impl FnOnce(Listed, &mut Draft) -> Result<(), AppError>,
    ) {
        self.edit(ui, ly, |session| {
            let Some(&picked) = session.listed.get(row) else { return Ok(()) };
            session.picked = Some(picked);
            edit(picked, &mut session.draft)
        });
    }

    fn select(&self, ui: &AppWindow, row: usize) {
        if let Some(session) = self.session.borrow_mut().as_mut()
            && let Some(&picked) = session.listed.get(row)
        {
            session.picked = Some(picked);
            ui.global::<LyricsTiming>().set_selected(row_index(Some(row)));
        }
    }

    /// Collapsing a line whose word is picked hands the pick to the line.
    fn toggle_words(&self, ui: &AppWindow, ly: &LyricsUi, row: usize) {
        {
            let mut session = self.session.borrow_mut();
            let Some(session) = session.as_mut() else { return };
            let Some(Listed::Line(line_row)) = session.listed.get(row).copied() else { return };
            let Some(line) = session.draft.line_at(line_row) else { return };
            if session.expanded.remove(&line) {
                if session.picked.is_some_and(|picked| picked.row() == line_row) {
                    session.picked = Some(Listed::Line(line_row));
                }
            } else {
                session.expanded.insert(line);
            }
            session.walk_opened.take_if(|opened| *opened == line);
            self.publish_rows(ui, session);
        }
        // Past the borrow. The rows under this one moved, the sung ones perhaps among them.
        self.follow(ui, follow::song_position(ui, ly));
    }

    /// Stamps the line or word listed at `row` where the song is, and picks what comes after it, so
    /// a sheet is timed by pressing along with it. The pick follows lines rather than rows: the
    /// stamp can carry its line past others still timed out of place.
    fn set_now(&self, ui: &AppWindow, ly: &LyricsUi, row: usize) {
        let at_ms = pressed_ms(follow::song_position(ui, ly));
        self.edit(ui, ly, |session| match session.listed.get(row).copied() {
            Some(Listed::Line(row)) => session.stamp_line(row, at_ms),
            Some(Listed::Word(row, word)) => session.stamp_word(row, word, at_ms),
            None => Ok(()),
        });
    }

    /// Splices a keystroke into the line or word listed at `row`, the field put back where it reads
    /// otherwise than typed. An emptied field sends nothing: spliced empty, a line or a word would
    /// be refused and put back before it could be retyped.
    fn edit_text(&self, ui: &AppWindow, ly: &LyricsUi, row: usize, typed: &str, cursor: usize) {
        if typed.trim().is_empty() {
            return;
        }
        let mut put_back = true;
        self.edit_at(ui, ly, row, |picked, draft| {
            picked.edit_text(draft, typed, cursor)?;
            put_back = picked.text(draft) != Some(typed);
            Ok(())
        });
        if put_back {
            let global = ui.global::<LyricsTiming>();
            global.set_text_reset(global.get_text_reset().wrapping_add(1));
        }
    }

    /// Seeks to the line or word and plays from there, the panel's clock jumping with it so it
    /// lights on the click rather than at the next position tick.
    fn play_from(&self, ui: &AppWindow, ly: &LyricsUi, row: usize) {
        self.select(ui, row);
        let at_ms = {
            let session = self.session.borrow();
            session.as_ref().and_then(|session| session.listed.get(row)?.at_ms(&session.draft))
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
        self.sung.set((-1, -1));
        let global = ui.global::<LyricsTiming>();
        global.set_open(false);
        global.set_saving(false);
        global.set_selected(-1);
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
        open_editor(ui, &np, track_id);
    }
}

/// Whether the editor can open on a track's sheet: the track playing, its sheet in Now Playing and
/// no editor open. Not in the miniplayer's column, which holds the sheet with no editor to show.
enum Openable {
    Now(Arc<TrackSummary>),
    /// Once the panel's lookup of the sheet lands.
    OnLanding,
    No,
}

fn openable(ui: &AppWindow, np: &NowPlayingState, track_id: i64) -> Openable {
    let ly = &np.lyrics;
    let Some(track) = playing_track(np).filter(|track| track.id == track_id) else {
        return Openable::No;
    };
    if !np.open.get() || ly.timing.is_open() {
        return Openable::No;
    }
    match ly.state_for(ui, track_id) {
        Some(LyricsState::Ready) => Openable::Now(track),
        Some(LyricsState::Loading) => Openable::OnLanding,
        _ => Openable::No,
    }
}

/// Opens the editor on `track_id`'s sheet, picking up the changes kept for it where the file and
/// its nudge haven't moved since. A sheet still being looked up is waited for.
fn open_editor(weak: &Weak<AppWindow>, np: &Rc<NowPlayingState>, track_id: i64) {
    let Some(ui) = weak.upgrade() else { return };
    let track = match openable(&ui, np, track_id) {
        Openable::Now(track) => track,
        Openable::OnLanding => return np.lyrics.timing.await_sheet(track_id),
        Openable::No => return,
    };
    let kept = np.lyrics.timing.kept.take(track.id);

    let (weak, np) = (weak.clone(), np.clone());
    on_ui_thread("lyrics timing open", async move {
        let draft = match np.lyrics.timing.loaded(&track, kept).await {
            Ok(draft) => draft,
            Err(e) => return refused(&e),
        };
        let Some(ui) = weak.upgrade() else { return };
        let ly = &np.lyrics;
        // The file was read off this thread, and the song or its sheet may have moved on meanwhile.
        match openable(&ui, &np, track.id) {
            Openable::Now(current) => return ly.timing.begin(&ui, ly, current, draft),
            Openable::OnLanding => ly.timing.await_sheet(track.id),
            Openable::No => {}
        }
        if draft.is_edited() {
            ly.timing.kept.keep(track, draft);
        }
    });
}

/// Waits for the reload a save started on `track_id`, which happens only while that track plays
/// and the panel holds it.
fn await_reload(np: &NowPlayingState, track_id: i64) {
    let playing = playing_track(np).is_some_and(|track| track.id == track_id);
    if playing && np.lyrics.holds(track_id) {
        np.lyrics.timing.await_sheet(track_id);
    }
}

/// Opens the editor a wait was kept for, now that the panel's lookup of `track_id`'s sheet has
/// landed. Every landing ends the wait, one for another track meaning the song moved on.
pub(super) fn open_awaited(weak: &Weak<AppWindow>, np: &Rc<NowPlayingState>, track_id: i64) {
    if np.lyrics.timing.awaited.take() == Some(track_id) {
        open_editor(weak, np, track_id);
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
