//! Getting a sheet for whatever is playing, and handing it back.
//!
//! **Three edges reach [`reseed`], and dropping any one shows an empty panel**: a track change, the
//! view re-opening (the sheet goes back on every close) and the header's switch. It is idempotent
//! by [`super::LyricsUi::holds`], so they may overlap: whichever gets there first pays.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use async_compat::Compat;
use slint::{ComponentHandle, SharedString, Weak};

use super::rows::rows_for;
use super::{LyricsUi, NowPlayingState, Row, follow, timing};
use crate::ui::landing::spawn_landing;
use crate::ui::signal::on_signal;
use melodia_app::library;
use melodia_app::library::lyrics::{SaveOffer, SheetPrint};
use melodia_app::state::AppState;
use melodia_core::entities::lyrics::{Lyrics as Sheet, LyricsOutcome, Nudge};
use melodia_core::entities::track::TrackSummary;
use melodia_core::error::{AppError, describe};
use melodia_core::utils::toast::{self, ToastKind};
use melodia_ui::{AppWindow, Lyrics, LyricsState, LyricsTiming};

/// A failure is logged and reads as nothing found: tags that won't read and a directory that's
/// down are both, to a reader, a panel with no words, and neither is worth a toast.
async fn fetch(state: &AppState, track: &TrackSummary) -> LyricsOutcome {
    match library::lyrics::for_track(state, track).await {
        Ok(outcome) => outcome,
        Err(e) => {
            log::debug!("ui::now_playing lyrics for {}: {}", track.id, describe(&e));
            LyricsOutcome::Absent
        }
    }
}

/// Brings the panel in line with what is playing, claiming the track before the lookup is spawned.
fn reseed(weak: &Weak<AppWindow>, state: &AppState, np_state: &Rc<NowPlayingState>) {
    let Some(ui) = weak.upgrade() else { return };
    let ly = &np_state.lyrics;

    let track = playing_track(np_state);
    // Both terms: the switch is the setting, still on behind a closed view whose source-change
    // path runs on, and a request per track there would fill a panel nobody can see.
    let wanted = np_state.renders_panel() && library::lyrics::is_enabled(state);
    let Some(track) = track.filter(|_| wanted) else {
        // Closed, switched off, or a station, which has no words to look up. Either way the
        // previous song's sheet must not sit under it.
        if ly.holding.borrow().is_some() {
            release(&ui, ly);
        }
        return;
    };
    if ly.holds(track.id) {
        return;
    }

    mark_loading(&ui, ly, track.id);
    let ticket = ly.claim_ticket.get();
    let lookup = {
        let state = state.clone();
        let track = Arc::clone(&track);
        async move { fetch(&state, &track).await }
    };
    let runtime = &state.runtime;
    let weak = weak.clone();
    let state = state.clone();
    let np_state = np_state.clone();
    let landing = spawn_landing(runtime, "ui::now_playing lyrics reseed", lookup, move |outcome| {
        let Some(ui) = weak.upgrade() else { return };
        let ly = &np_state.lyrics;
        if ly.claim_ticket.get() != ticket {
            return;
        }
        // A held handle keeps the finished task's allocation alive.
        ly.lookup.take();
        // A task that never finished still brings the panel off Loading.
        let outcome = outcome.unwrap_or(LyricsOutcome::Absent);
        apply(&ui, ly, &track, &outcome, state.lyrics_online_enabled.get());
        timing::open_awaited(&weak, &np_state, track.id);
    });
    *ly.lookup.borrow_mut() = landing;
}

/// **Reads what is playing at click time**: the menu outlives any one track, so a handle taken at
/// wire time would name the wrong song by the second verse.
pub(crate) fn wire_save_to_file(ui: &AppWindow, state: &AppState, np_state: &Rc<NowPlayingState>) {
    let state = state.clone();
    let np_state = np_state.clone();
    ui.global::<Lyrics>().on_save_to_file(move || {
        let Some(track) = playing_track(&np_state) else {
            return;
        };
        // The nudge is the held sheet's, which a track just changed to hasn't replaced yet. The
        // offer too, which the timing editor withdraws while its draft is on screen.
        let ly = &np_state.lyrics;
        if !ly.holds(track.id) || !ly.can_save() {
            return;
        }
        let kept = ly.kept_nudge();
        let state = state.clone();
        let res = slint::spawn_local(Compat::new(async move {
            if let Err(e) = library::lyrics::save_to_file(&state, &track, kept).await {
                return report_failure("lyrics save", &e);
            }
            // No reload here: the write bumps `playing_lyrics_changed` while the track plays.
            toast::notify(ToastKind::LyricsSaved, track.title.clone());
        }));
        if let Err(e) = res {
            log::warn!("ui::now_playing lyrics save spawn_local: {}", describe(&e));
        }
    });
}

/// A toast as well as the log line: a write or an edit that didn't happen has to say why.
pub(super) fn report_failure(label: &str, e: &AppError) {
    let reason = describe(e);
    log::warn!("{label}: {reason}");
    toast::notify(ToastKind::OperationFailed, reason);
}

/// The track on the deck, or `None` on a station or an empty queue.
pub(super) fn playing_track(np_state: &NowPlayingState) -> Option<Arc<TrackSummary>> {
    np_state.current_source.borrow().as_ref().and_then(|s| s.track.clone())
}

pub(crate) fn wire_reseed(ui: &AppWindow, state: &AppState, np_state: &Rc<NowPlayingState>) {
    let weak_ui = ui.as_weak();
    let state = state.clone();
    let weak_np = Rc::downgrade(np_state);
    *np_state.lyrics.reseed.borrow_mut() = Some(Box::new(move || {
        let Some(np_state) = weak_np.upgrade() else {
            return;
        };
        reseed(&weak_ui, &state, &np_state);
    }));
}

/// A write that can change the playing track's sheet keeps the held track, which [`reseed`] skips.
pub(crate) fn wire_reload(ui: &AppWindow, state: &AppState, np_state: &Rc<NowPlayingState>) {
    let np_state = Rc::clone(np_state);
    let followed =
        on_signal(&state.playing_lyrics_changed, ui.as_weak(), "lyrics reload", move |ui| {
            let ly = &np_state.lyrics;
            if ly.holding.borrow().is_some() {
                ly.reload(ui);
            }
        });
    if let Err(e) = followed {
        log::warn!("The lyrics panel won't follow lyrics edits: {}", describe(&e));
    }
}

/// `online_enabled` decides only which sentence an empty panel shows.
fn apply(
    ui: &AppWindow,
    ly: &LyricsUi,
    track: &TrackSummary,
    outcome: &LyricsOutcome,
    online_enabled: bool,
) {
    ly.pinned.set(None);
    let global = ui.global::<Lyrics>();

    // Whatever the outcome, so a re-open on an answered track pays no second lookup: an outcome
    // with no rows is an answer, not an absence.
    *ly.holding.borrow_mut() = Some(track.id);

    match outcome {
        LyricsOutcome::Sheet(sheet) => {
            take_sheet(ly, track, sheet);
            ly.publish_nudge(ui);
            follow::publish_sheet(ui, ly);
            global.set_synced(sheet.is_synced());
            global.set_state(LyricsState::Ready);
            // A cue sheet's track owns no file to write a draft back into.
            ui.global::<LyricsTiming>().set_offered(!track.is_sheet_track());
        }
        LyricsOutcome::Instrumental => {
            clear(ui, ly);
            global.set_state(LyricsState::Instrumental);
        }
        LyricsOutcome::Absent => {
            clear(ui, ly);
            // Off sends the reader to the switch, Missing to the finder.
            global.set_state(if online_enabled { LyricsState::Missing } else { LyricsState::Off });
        }
        // **The claim above is still recorded, deliberately.** Nothing retries on its own, so
        // without it every tick that reaches `reseed` would start another lookup against a service
        // that has just told us to stop. A new track, a re-open and every `reload` retry.
        LyricsOutcome::Unavailable => {
            clear(ui, ly);
            global.set_state(LyricsState::Unavailable);
        }
    }
}

/// **Claims the track before the lookup starts**: it can reach a file and then a socket, and a
/// reseed landing in that window would start a second one for the same song.
fn mark_loading(ui: &AppWindow, ly: &LyricsUi, track_id: i64) {
    drop_sheet(ui, ly);
    *ly.holding.borrow_mut() = Some(track_id);
    ui.global::<Lyrics>().set_state(LyricsState::Loading);
}

/// Hands back the rows and the table with the claim, so the next open looks the sheet up again
/// rather than believing it is still on screen.
pub(crate) fn release(ui: &AppWindow, ly: &LyricsUi) {
    drop_sheet(ui, ly);
    ly.holding.borrow_mut().take();
    ui.global::<Lyrics>().set_state(LyricsState::Idle);
}

/// Every way the held sheet goes. A timing editor open on it closes first, keeping its changes for
/// the track, as any way out but its own Cancel does.
fn drop_sheet(ui: &AppWindow, ly: &LyricsUi) {
    ly.timing.suspend(ui, ly);
    end_lookup(ly);
    clear(ui, ly);
}

/// Moves the ending claim's ticket and aborts its lookup: a skipped song's stops while it waits
/// its turn at the directory, before it sends.
pub(super) fn end_lookup(ly: &LyricsUi) {
    ly.claim_ticket.set(ly.claim_ticket.get().wrapping_add(1));
    if let Some(lookup) = ly.lookup.take() {
        lookup.abort();
    }
}

fn clear(ui: &AppWindow, ly: &LyricsUi) {
    ly.rows.borrow_mut().clear();
    ly.offsets.borrow_mut().clear();
    ly.nudge.set(Nudge::AS_WRITTEN);
    ly.print.set(None);
    ly.save_offer.set(None);
    ly.pinned.set(None);
    // The next sheet can sing the same row to the same cut, which must still write its own words.
    ly.published_cut.set(None);
    ly.model.set_vec(Vec::new());

    ly.publish_nudge(ui);
    let global = ui.global::<Lyrics>();
    global.set_synced(false);
    global.set_active_index(-1);
    global.set_active_offset(0.0);
    global.set_active_height(0.0);
    global.set_active_word_timed(false);
    global.set_lit_words(SharedString::new());
    global.set_unlit_words(SharedString::new());
    ui.global::<LyricsTiming>().set_offered(false);
}

/// Keep the sheet's text, stamps and nudge. Heights are not kept, following the width instead.
fn take_sheet(ly: &LyricsUi, track: &TrackSummary, sheet: &Sheet) {
    *ly.rows.borrow_mut() = rows_for(sheet);
    ly.nudge.set(sheet.nudge);
    ly.print.set(sheet.is_synced().then(|| SheetPrint::of(sheet)));
    ly.save_offer.set(Some(SaveOffer::of(track, sheet)));
}

/// The sheet on screen as the timing editor found it, for the editor to put back as it goes.
pub(super) struct Shown {
    rows: Vec<Row>,
    nudge: Nudge,
    print: Option<SheetPrint>,
    save_offer: Option<SaveOffer>,
    synced: bool,
}

impl Shown {
    pub(super) fn of(ui: &AppWindow, ly: &LyricsUi) -> Self {
        Self {
            rows: ly.rows.borrow().clone(),
            nudge: ly.nudge.get(),
            print: ly.print.get(),
            save_offer: ly.save_offer.get(),
            synced: ui.global::<Lyrics>().get_synced(),
        }
    }
}

/// A timing draft in place of the sheet, written over the rows already up so the panel keeps its
/// place. The draft carries no romanization, which is derived off the UI thread, so each line keeps
/// the one its text had.
///
/// The nudge is baked into the draft's times, so the panel follows it as written, and neither the
/// nudge nor Save to file is offered on a sheet that isn't on disk.
pub(super) fn show_draft(ui: &AppWindow, ly: &LyricsUi, sheet: &Sheet) {
    let mut rows = rows_for(sheet);
    carry_romanization(&ly.rows.borrow(), &mut rows);
    *ly.rows.borrow_mut() = rows;
    ly.nudge.set(Nudge::AS_WRITTEN);
    ly.print.set(None);
    ly.save_offer.set(None);
    ly.pinned.set(None);
    ly.publish_nudge(ui);
    follow::publish_sheet(ui, ly);
    ui.global::<Lyrics>().set_synced(sheet.is_synced());
}

/// Puts back the sheet [`Shown::of`] took.
pub(super) fn restore(ui: &AppWindow, ly: &LyricsUi, shown: Shown) {
    *ly.rows.borrow_mut() = shown.rows;
    ly.nudge.set(shown.nudge);
    ly.print.set(shown.print);
    ly.save_offer.set(shown.save_offer);
    ly.pinned.set(None);
    ly.publish_nudge(ui);
    follow::publish_sheet(ui, ly);
    ui.global::<Lyrics>().set_synced(shown.synced);
}

fn carry_romanization(held: &[Row], rows: &mut [Row]) {
    let by_text: HashMap<&str, &SharedString> = held
        .iter()
        .filter_map(|row| Some((row.text.as_str(), row.romanization.as_ref()?)))
        .collect();
    for row in rows {
        if let Some(&sound) = by_text.get(row.text.as_str()) {
            row.romanization = Some(sound.clone());
        }
    }
}
