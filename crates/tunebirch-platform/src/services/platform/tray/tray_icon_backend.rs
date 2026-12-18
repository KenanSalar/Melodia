//! The Windows and macOS tray, over [`tray_icon`].
//!
//! `TrayIcon` and the `muda` items are `!Send`, living and dying on the UI thread, so they sit in
//! a `thread_local` behind free functions. `shutdown` has to run before `main`'s
//! `process::exit(0)`, which skips destructors and would leave a ghost icon in the notification
//! area.

use std::cell::RefCell;

use tokio::sync::mpsc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use tunebirch_core::brand;
use tunebirch_core::error::describe;

use super::{QUIT_LABEL, TrayAction, TraySnapshot};

// `muda` delivers every `MenuEvent` to one global handler, which routes by these.
const ID_PLAY_PAUSE: &str = "tray.playpause";
const ID_NEXT: &str = "tray.next";
const ID_PREV: &str = "tray.previous";
const ID_SHOW_HIDE: &str = "tray.showhide";
const ID_QUIT: &str = "tray.quit";

/// The four items are kept so `update` can relabel them and follow the transport.
struct TrayState {
    tray: TrayIcon,
    track_item: MenuItem,
    play_pause_item: MenuItem,
    next_item: MenuItem,
    prev_item: MenuItem,
}

thread_local! {
    static TRAY: RefCell<Option<TrayState>> = const { RefCell::new(None) };
}

/// On the UI thread once the event loop runs: macOS needs the `NSApplication` up, and on Windows
/// the icon's hidden window is pumped by winit's loop. `false` where the platform refused it.
pub fn init(action_tx: mpsc::Sender<TrayAction>) -> bool {
    let menu = Menu::new();
    let track_item = MenuItem::new(brand::NAME, false, None);
    let play_pause_item = MenuItem::with_id(ID_PLAY_PAUSE, "Play", true, None);
    // Disabled, matching `TraySnapshot::default()` until the first snapshot lands.
    let next_item = MenuItem::with_id(ID_NEXT, "Next", false, None);
    let prev_item = MenuItem::with_id(ID_PREV, "Previous", false, None);
    let show_hide_item = MenuItem::with_id(ID_SHOW_HIDE, "Show / Hide Window", true, None);
    let quit_item = MenuItem::with_id(ID_QUIT, QUIT_LABEL, true, None);
    let sep_a = PredefinedMenuItem::separator();
    let sep_b = PredefinedMenuItem::separator();

    if let Err(e) = menu.append_items(&[
        &track_item,
        &sep_a,
        &play_pause_item,
        &next_item,
        &prev_item,
        &sep_b,
        &show_hide_item,
        &quit_item,
    ]) {
        log::warn!("tray: failed to build menu: {}", describe(&e));
        return false;
    }

    let mut builder = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip(brand::NAME);
    if let Some(icon) = icon() {
        builder = builder.with_icon(icon);
    }

    let tray = match builder.build() {
        Ok(tray) => tray,
        Err(e) => {
            log::warn!("System tray unavailable: {}", describe(&e));
            return false;
        }
    };

    // Runs on whichever thread pumps the platform events, hence `try_send`.
    MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
        let action = match ev.id.as_ref() {
            ID_PLAY_PAUSE => TrayAction::PlayPause,
            ID_NEXT => TrayAction::Next,
            ID_PREV => TrayAction::Previous,
            ID_SHOW_HIDE => TrayAction::ShowHideWindow,
            ID_QUIT => TrayAction::Quit,
            _ => return,
        };
        if let Err(e) = action_tx.try_send(action) {
            log::warn!("tray: dropped {action:?} (channel full): {}", describe(&e));
        }
    }));

    TRAY.with_borrow_mut(|slot| {
        *slot = Some(TrayState { tray, track_item, play_pause_item, next_item, prev_item });
    });
    log::info!("System tray registered");
    true
}

fn icon() -> Option<Icon> {
    let (width, height, rgba) = super::decode_icon()?;
    match Icon::from_rgba(rgba, width, height) {
        Ok(icon) => Some(icon),
        Err(e) => {
            log::warn!("tray: embedded icon rejected: {}", describe(&e));
            None
        }
    }
}

/// UI thread only.
pub fn update(snapshot: &TraySnapshot) {
    TRAY.with_borrow(|slot| {
        let Some(state) = slot else { return };
        state.track_item.set_text(snapshot.menu_track_label());
        state.play_pause_item.set_text(snapshot.play_pause_label());
        state.next_item.set_enabled(snapshot.has_next);
        state.prev_item.set_enabled(snapshot.has_previous);
        if let Err(e) = state.tray.set_tooltip(Some(snapshot.tooltip())) {
            log::debug!("tray: set_tooltip failed: {}", describe(&e));
        }
    });
}

/// UI thread only, before `process::exit`. The menu handler stays installed: `muda`'s slot takes
/// one value per process, and with the menu gone nothing reaches it.
pub fn shutdown() {
    if TRAY.with_borrow_mut(std::option::Option::take).is_some() {
        log::info!("System tray removed");
    }
}
