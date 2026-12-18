//! What the undo slot holds: one arm per surface, each wrapping the token its surface hands over.
//! Each arm's restore is its own surface's, so no surface names another's.

use slint::{ComponentHandle, SharedString};

use crate::ui::callbacks::FavoriteRemovalUndo;
use crate::ui::correction::ClearUndo;
use crate::ui::equalizer::{CurveChange, CurveUndo};
use crate::ui::now_playing::TimingUndo;
use crate::ui::playlists::{PlaylistConvertUndo, PlaylistCutUndo, PlaylistDeleteUndo};
use crate::ui::queue_panel::{QueueClearUndo, QueueCutUndo, QueueReplaceUndo};
use crate::ui::radio::StationRemovalUndo;
use crate::ui::search::RecentClearUndo;
use crate::ui::shell::notifications::RowText;
use crate::ui::util::len_as_i32;
use tunebirch_app::state::AppState;
use tunebirch_core::entities::radio::KeptList;
use tunebirch_core::entities::undo::{RemovalSize, UNDO_HOLD_CAP, UndoKind};
use tunebirch_core::error::AppError;
use tunebirch_ui::{AppWindow, UndoText};

/// Renders the notice in the language active now.
pub(super) type Recipe = Box<dyn Fn(&AppWindow) -> RowText>;

/// Renders a title alone, for a notice that can't undo.
pub(super) type Title = Box<dyn Fn(&AppWindow) -> SharedString>;

pub enum Removal {
    Equalizer(CurveUndo),
    Correction(ClearUndo),
    RecentSearches(RecentClearUndo),
    PlaylistTracks(PlaylistCutUndo),
    Playlists(PlaylistDeleteUndo),
    PlaylistRules(PlaylistConvertUndo),
    RadioStations(StationRemovalUndo),
    Favorites(FavoriteRemovalUndo),
    QueueRows(QueueCutUndo),
    QueueCleared(QueueClearUndo),
    QueueReplaced(QueueReplaceUndo),
    LyricsTiming(TimingUndo),
}

/// How a later removal lands on the one held.
pub(super) enum Absorbed {
    Merged,
    /// It took from somewhere else, so it replaces the hold.
    Distinct(Removal),
    /// Together they would hold more than [`UNDO_HOLD_CAP`] records, so none of the run can be
    /// undone: undoing only its newest part would leave the notice's count wrong.
    OverCap(Title),
}

impl Removal {
    /// Takes `next` into this hold when both took from the same place. A whole-state hold, a
    /// device's curve or a replaced queue, keeps the older one: undoing newest first ends there.
    pub(super) fn absorb(&mut self, next: Removal) -> Absorbed {
        match (self, next) {
            (Removal::Equalizer(held), Removal::Equalizer(next)) if held.same_device(&next) => {
                Absorbed::Merged
            }
            (Removal::QueueReplaced(_), Removal::QueueReplaced(_)) => Absorbed::Merged,
            (Removal::RecentSearches(held), Removal::RecentSearches(next)) => {
                held.absorb(next);
                Absorbed::Merged
            }
            (Removal::PlaylistTracks(held), Removal::PlaylistTracks(next))
                if held.same_playlist(&next) =>
            {
                let rows = held.count() + next.count();
                if rows > UNDO_HOLD_CAP {
                    return Absorbed::OverCap(Box::new(tracks_removed_from(rows, next.name())));
                }
                held.absorb(next);
                Absorbed::Merged
            }
            (Removal::Playlists(held), Removal::Playlists(next)) => {
                if held.items() + next.items() > UNDO_HOLD_CAP {
                    let count = held.count() + next.count();
                    return Absorbed::OverCap(Box::new(playlists_deleted(count, next.name())));
                }
                held.absorb(next);
                Absorbed::Merged
            }
            (Removal::RadioStations(held), Removal::RadioStations(next))
                if held.same_list(&next) =>
            {
                let count = held.count() + next.count();
                if count > UNDO_HOLD_CAP {
                    let title = stations_removed(next.list(), count, next.name());
                    return Absorbed::OverCap(Box::new(title));
                }
                held.absorb(next);
                Absorbed::Merged
            }
            // No cap check on these three, which `FavoriteRemovalUndo`, `QueueCut` and
            // `take_cleared` argue.
            (Removal::Favorites(held), Removal::Favorites(next)) => {
                held.absorb(next);
                Absorbed::Merged
            }
            (Removal::QueueRows(held), Removal::QueueRows(next)) => {
                held.absorb(next);
                Absorbed::Merged
            }
            (Removal::QueueCleared(held), Removal::QueueCleared(next)) => {
                held.absorb(next);
                Absorbed::Merged
            }
            (_, next) => Absorbed::Distinct(next),
        }
    }

    pub(super) fn kind(&self) -> UndoKind {
        match self {
            Removal::Equalizer(_) => UndoKind::Equalizer,
            Removal::Correction(_) => UndoKind::Correction,
            Removal::RecentSearches(_) => UndoKind::RecentSearches,
            Removal::PlaylistTracks(_) | Removal::Playlists(_) | Removal::PlaylistRules(_) => {
                UndoKind::Playlists
            }
            Removal::RadioStations(_) => UndoKind::Radio,
            Removal::Favorites(_) => UndoKind::Favorites,
            Removal::QueueRows(_) | Removal::QueueCleared(_) | Removal::QueueReplaced(_) => {
                UndoKind::Queue
            }
            Removal::LyricsTiming(_) => UndoKind::LyricsTiming,
        }
    }

    /// What the notice would count, a whole state counting nothing.
    pub(super) fn size(&self) -> RemovalSize {
        match self {
            Removal::Equalizer(_)
            | Removal::Correction(_)
            | Removal::RecentSearches(_)
            | Removal::PlaylistRules(_)
            | Removal::QueueCleared(_)
            | Removal::QueueReplaced(_)
            | Removal::LyricsTiming(_) => RemovalSize::Whole,
            Removal::PlaylistTracks(cut) => RemovalSize::Items(cut.count()),
            Removal::Playlists(deleted) => RemovalSize::Items(deleted.count()),
            Removal::RadioStations(removed) => RemovalSize::Items(removed.count()),
            Removal::Favorites(removed) => RemovalSize::Items(removed.count()),
            Removal::QueueRows(cut) => RemovalSize::Items(cut.count()),
        }
    }

    pub(super) fn recipe(&self) -> Recipe {
        match self {
            Removal::Equalizer(taken) => match taken.change() {
                CurveChange::Reset => titled(|ui| ui.global::<UndoText>().invoke_equalizer_reset()),
                CurveChange::Import => {
                    titled(|ui| ui.global::<UndoText>().invoke_equalizer_replaced())
                }
            },
            Removal::Correction(_) => {
                titled(|ui| ui.global::<UndoText>().invoke_correction_cleared())
            }
            Removal::RecentSearches(_) => {
                titled(|ui| ui.global::<UndoText>().invoke_recent_searches_cleared())
            }
            Removal::PlaylistTracks(cut) => titled(tracks_removed_from(cut.count(), cut.name())),
            Removal::Playlists(deleted) => {
                titled(playlists_deleted(deleted.count(), deleted.name()))
            }
            Removal::PlaylistRules(converted) => {
                let name = converted.name();
                titled(move |ui| ui.global::<UndoText>().invoke_playlist_converted(name.clone()))
            }
            Removal::RadioStations(removed) => {
                titled(stations_removed(removed.list(), removed.count(), removed.name()))
            }
            Removal::Favorites(removed) => {
                let count = len_as_i32(removed.count());
                titled(move |ui| {
                    ui.global::<UndoText>().invoke_tracks_removed_from_favorites(count)
                })
            }
            Removal::QueueRows(cut) => {
                let count = len_as_i32(cut.count());
                titled(move |ui| ui.global::<UndoText>().invoke_tracks_removed_from_queue(count))
            }
            Removal::QueueCleared(_) => titled(|ui| ui.global::<UndoText>().invoke_queue_cleared()),
            Removal::QueueReplaced(_) => {
                titled(|ui| ui.global::<UndoText>().invoke_queue_replaced())
            }
            Removal::LyricsTiming(_) => {
                titled(|ui| ui.global::<UndoText>().invoke_lyrics_timing_dropped())
            }
        }
    }

    /// Answers a failed write, for the one failure notice. The equalizer's and the correction's
    /// writes log their own, and the queue's and the timing editor's write nothing, so none of
    /// them fails here; a replace's resume reports an unplayable track as any start does.
    pub(super) async fn restore(
        self,
        state: &AppState,
        ui: &slint::Weak<AppWindow>,
    ) -> Result<(), AppError> {
        match self {
            Removal::Equalizer(taken) => {
                taken.restore();
                Ok(())
            }
            Removal::Correction(cleared) => {
                cleared.restore();
                Ok(())
            }
            Removal::RecentSearches(cleared) => cleared.restore(state, ui).await,
            Removal::PlaylistTracks(cut) => cut.restore(state, ui).await,
            Removal::Playlists(deleted) => deleted.restore(state, ui).await,
            Removal::PlaylistRules(converted) => converted.restore(state, ui).await,
            Removal::RadioStations(removed) => removed.restore(state, ui).await,
            Removal::Favorites(removed) => removed.restore(state).await,
            Removal::QueueRows(cut) => {
                cut.restore(state);
                Ok(())
            }
            Removal::QueueCleared(cleared) => {
                cleared.restore(state);
                Ok(())
            }
            Removal::QueueReplaced(replaced) => {
                replaced.restore(state);
                Ok(())
            }
            Removal::LyricsTiming(dropped) => {
                dropped.restore(ui);
                Ok(())
            }
        }
    }
}

/// "3 tracks removed from Road Trip", whether the notice can undo it or not.
pub fn tracks_removed_from(
    count: usize,
    playlist: SharedString,
) -> impl Fn(&AppWindow) -> SharedString + 'static {
    let count = len_as_i32(count);
    move |ui| ui.global::<UndoText>().invoke_tracks_removed_from_playlist(count, playlist.clone())
}

/// "Road Trip deleted", or "3 playlists deleted", whether the notice can undo it or not.
pub fn playlists_deleted(
    count: usize,
    name: SharedString,
) -> impl Fn(&AppWindow) -> SharedString + 'static {
    let count = len_as_i32(count);
    move |ui| ui.global::<UndoText>().invoke_playlists_deleted(count, name.clone())
}

/// "Jazz FM removed from Favorites", or "3 stations removed from Recently Played", whether the
/// notice can undo it or not.
pub fn stations_removed(
    from: KeptList,
    count: usize,
    name: SharedString,
) -> impl Fn(&AppWindow) -> SharedString + 'static {
    let count = len_as_i32(count);
    move |ui| {
        let text = ui.global::<UndoText>();
        match from {
            KeptList::Favorites => text.invoke_stations_removed_from_favorites(count, name.clone()),
            KeptList::Recent => text.invoke_stations_removed_from_recent(count, name.clone()),
        }
    }
}

/// A notice whose title says it all.
fn titled(title: impl Fn(&AppWindow) -> SharedString + 'static) -> Recipe {
    Box::new(move |ui: &AppWindow| RowText {
        title: title(ui),
        message: SharedString::default(),
        action_label: ui.global::<UndoText>().invoke_undo_label(),
    })
}
