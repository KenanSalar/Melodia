//! The artist-picture lookup's switch, on the Artists card and the welcome card alike. Through
//! [`shadow_toggle`], since a pass reads the shadow before every batch; turning it on starts a pass
//! at once rather than at the next scan, the shadow already saying yes before the file does.

use slint::ComponentHandle;

use crate::ui::settings_bind::shadow_toggle;
use tunebirch_app::library;
use tunebirch_app::state::AppState;
use tunebirch_ui::{AppWindow, Settings};

pub fn install(ui: &AppWindow, state: &AppState) {
    let settings = ui.global::<Settings>();
    settings.set_artist_images_online(state.artist_images_online.get());

    let persist = shadow_toggle(
        state,
        &state.artist_images_online,
        "set_artist_images_online",
        library::settings::set_artist_images_online,
    );
    let state = state.clone();
    settings.on_artist_images_online_changed(move |online| {
        persist(online);
        if online {
            library::artists::look_up_missing_images(&state);
        }
    });
}
