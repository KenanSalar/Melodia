//! The Slint models the view writes into, and the row mapper Favorite Artists fills its cards with.

use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::grids::{FavoriteArtistsGrid, FavoriteMostPlayed};
use crate::ui::card_grid;
use crate::ui::paged_rows::ScrollPoint;
use crate::ui::paged_rows::track_rows::{self, TrackRows};
use crate::ui::util::{clamp_i64_to_i32, opt_shared};
use tunebirch_app::state::AppState;
use tunebirch_core::entities::artist::FavoriteArtist;
use tunebirch_ui::{AppWindow, EntityStripRow as UiEntityStripRow, Favorites};

/// Where each of the page's three lists was last read, for the loads that seed them.
#[derive(Default)]
pub(super) struct Scrolls {
    pub songs: ScrollPoint,
    pub most_played: ScrollPoint,
    pub artists: ScrollPoint,
}

/// Binds the page's models once; every later write finds them by downcasting back.
pub(super) fn install_favorites_models(ui: &AppWindow, state: &AppState) -> Scrolls {
    let g = ui.global::<Favorites>();

    let most_played = card_grid::install::<FavoriteMostPlayed>(state, ui);
    let most_played_scroll = most_played.scroll_point();
    g.set_most_played_rows(ModelRc::from(most_played));

    let artists = card_grid::install::<FavoriteArtistsGrid>(state, ui);
    let artists_scroll = artists.scroll_point();
    g.set_artist_rows(ModelRc::from(artists));

    let tracks: Rc<TrackRows> = TrackRows::new(track_rows::fetcher(state));
    let songs = tracks.scroll_point();
    g.set_tracks(ModelRc::from(tracks));

    let sel: Rc<VecModel<i32>> = Rc::new(VecModel::default());
    g.set_selected_ids(ModelRc::from(sel));
    Scrolls { songs, most_played: most_played_scroll, artists: artists_scroll }
}

/// The Most Played grid's track ids, in card order.
pub fn most_played_ids(ui: &AppWindow) -> Vec<i64> {
    card_grid::shown_ids::<FavoriteMostPlayed>(ui)
}

/// Maps a `FavoriteArtist` to its card. `subtitle` is the translated count line, resolved on the
/// UI thread through `Favorites.artist-favorite-subtitle`, Rust having no `@tr`.
pub fn to_slint_fav_artist_row(a: &FavoriteArtist, subtitle: SharedString) -> UiEntityStripRow {
    UiEntityStripRow {
        id: clamp_i64_to_i32(a.id),
        title: SharedString::from(a.name.as_str()),
        subtitle,
        artwork_path: opt_shared(a.image_path.as_deref()),
        play_count: 0,
        is_favorite: false,
        pending: false,
    }
}
