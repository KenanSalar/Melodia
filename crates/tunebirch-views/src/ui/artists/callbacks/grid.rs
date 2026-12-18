//! `Artists.*` grid callbacks, wired as `albums/callbacks/grid.rs` argues.

use std::sync::Arc;

use slint::{ComponentHandle, SharedString};

use crate::ui::artists::grid::ArtistsGrid;
use crate::ui::artists::{self as artists_ui_mod, ArtistsUi};
use crate::ui::callbacks::macros::spawn_logged;
use crate::ui::callbacks::{next_sort, persist_view_sort, persisted_sort};
use crate::ui::card_grid;
use crate::ui::track_list_view::view_id;
use tunebirch_app::library;
use tunebirch_app::services::view_state::ViewStateData;
use tunebirch_app::state::AppState;
use tunebirch_core::error::describe;
use tunebirch_ui::{AppWindow, ArtistDetail, Artists};

pub(super) fn wire(
    ui: &AppWindow,
    state: &AppState,
    view_state: Option<&ViewStateData>,
    artists_ui: &Arc<ArtistsUi>,
) {
    let artists = ui.global::<Artists>();
    let weak = ui.as_weak();

    if let Some(sort) = persisted_sort(view_state, view_id::ARTISTS) {
        artists.set_sort_field(SharedString::from(sort.field.as_str()));
        artists.set_sort_dir(SharedString::from(sort.dir.as_str()));
    }

    artists
        .on_request_cover(|path, _generation| crate::ui::grid_prewarm::grid_cover(path.as_str()));

    {
        let weak = weak.clone();
        artists.on_columns_changed(move |cols| {
            let Some(ui) = weak.upgrade() else { return };
            card_grid::set_columns::<ArtistsGrid>(&ui, cols);
        });
    }

    {
        let s = state.clone();
        let au = artists_ui.clone();
        let weak = weak.clone();
        artists.on_apply_filter(move |_text| {
            let Some(ui) = weak.upgrade() else { return };
            if au.section_active() {
                card_grid::requery::<ArtistsGrid>(&ui, &s, &au);
            }
        });
    }

    {
        let s = state.clone();
        let au = artists_ui.clone();
        let weak = weak.clone();
        artists.on_request_sort(move |field| {
            let Some(ui) = weak.upgrade() else { return };
            let g = ui.global::<Artists>();
            let (new_field, new_dir) =
                next_sort(g.get_sort_field().as_str(), g.get_sort_dir().as_str(), &field);
            g.set_sort_field(SharedString::from(new_field.as_str()));
            g.set_sort_dir(SharedString::from(new_dir.as_str()));
            if au.section_active() {
                card_grid::requery::<ArtistsGrid>(&ui, &s, &au);
            }
            persist_view_sort(&s, view_id::ARTISTS, new_field, new_dir);
        });
    }

    {
        let s = state.clone();
        let au = artists_ui.clone();
        let weak = weak.clone();
        artists.on_open_artist(move |artist_id| {
            let id = i64::from(artist_id);

            if let Some(ui) = weak.upgrade() {
                ui.global::<ArtistDetail>().set_origin_nav_index(-1);
            }

            let s_fetch = s.clone();
            let au_fetch = au.clone();
            let weak_fetch = weak.clone();
            spawn_logged!(
                s_fetch,
                "artists::open_artist",
                artists_ui_mod::open_artist(
                    &s_fetch,
                    &au_fetch,
                    weak_fetch,
                    id,
                    tunebirch_ui::NavEnterFrom::Right
                )
            );

            s.runtime.spawn_blocking(crate::ui::grid_prewarm::hand_back_covers);

            let s_disk = s.clone();
            s.runtime.spawn_blocking(move || {
                if let Err(e) = library::settings::set_last_detail_id(
                    &s_disk.paths,
                    crate::ui::track_list_view::view_id::ARTIST_DETAIL,
                    Some(id),
                ) {
                    log::warn!("artists::open_artist persist: {}", describe(&e));
                }
            });
        });
    }
}
