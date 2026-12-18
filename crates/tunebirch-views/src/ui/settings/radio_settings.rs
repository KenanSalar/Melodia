//! Wire the Radio switches to Rust.
//!
//! No credentials and no status watch, so what distinguishes this from
//! [`super::discord_settings`] is the master switch's teardown: turning the feature off has
//! to stop a station and forget where the page was, which [`crate::ui::radio::disable`]
//! owns.
//!
//! Every shadow is written **before** its persist, not after it, so a directory call racing
//! the disk write reads the new answer. `library::radio` refuses on the master shadow, which
//! is what makes "off" mean no traffic rather than a hidden sidebar row; the others are read
//! the same way, per page, per play and per title change.

use slint::ComponentHandle;

use crate::ui::settings_bind::shadow_toggle;
use tunebirch_app::library;
use tunebirch_app::state::AppState;
use tunebirch_ui::{AppWindow, Settings};

pub fn install_radio(ui: &AppWindow, state: &AppState) {
    let g = ui.global::<Settings>();
    g.set_radio_enabled(state.radio_enabled.get());
    g.set_radio_hide_segmented(state.radio_hide_segmented.get());
    g.set_radio_send_clicks(state.radio_send_clicks.get());
    g.set_radio_scrobble(state.radio_scrobble.get());

    {
        let s = state.clone();
        let weak = ui.as_weak();
        g.on_radio_enabled_changed(move |on| {
            s.radio_enabled.set(on);
            if !on && let Some(app) = weak.upgrade() {
                crate::ui::radio::disable(&app, &s);
            }
            s.persist_blocking("set_radio_enabled", move |paths| {
                library::settings::set_radio_enabled(paths, on)
            });
        });
    }

    {
        // No refetch: the filter takes effect at the next search or load-more, a re-run
        // discarding the user's paging. The chip lists go, `FacetIndex::prime` skipping a list it
        // holds, or the Format chip would offer the pre-flip set all session.
        let s = state.clone();
        let weak = ui.as_weak();
        g.on_radio_hide_segmented_changed(move |hide| {
            s.radio_hide_segmented.set(hide);
            if let Some(app) = weak.upgrade() {
                crate::ui::radio::forget_facets(&app);
            }
            s.persist_blocking("set_radio_hide_segmented", move |paths| {
                library::settings::set_radio_hide_segmented(paths, hide)
            });
        });
    }

    // Nothing to run between the shadow and the persist, so these take the helper.
    g.on_radio_send_clicks_changed(shadow_toggle(
        state,
        &state.radio_send_clicks,
        "set_radio_send_clicks",
        library::settings::set_radio_send_clicks,
    ));
    g.on_radio_scrobble_changed(shadow_toggle(
        state,
        &state.radio_scrobble,
        "set_radio_scrobble",
        library::settings::set_radio_scrobble,
    ));
}
