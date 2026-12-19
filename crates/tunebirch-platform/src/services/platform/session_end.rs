//! The main window's subclass, which sees what winit's window procedure doesn't surface: the
//! `WM_QUERYENDSESSION` and `WM_ENDSESSION` a logoff, a shutdown or an installer's Restart Manager
//! sends each top-level window, a hidden one included.

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    WM_ENDSESSION, WM_NCDESTROY, WM_QUERYENDSESSION,
};

const SUBCLASS_ID: usize = 1;

/// Here rather than in the subclass's reference data, a `usize` a fn pointer leaves only by `unsafe`.
static ON_SESSION_END: OnceLock<fn()> = OnceLock::new();

/// Subclasses `window`, which has to belong to the calling thread, to run `on_session_end` once the
/// session is ending. That lands ahead of the `WM_CLOSE` Restart Manager follows up with, which only
/// hides a copy with Close to Tray on.
pub fn install(window: HWND, on_session_end: fn()) {
    if ON_SESSION_END.set(on_session_end).is_err() || !subclass(window) {
        log::warn!("session end: the main window's subclass wasn't installed");
    }
}

#[allow(
    unsafe_code,
    reason = "FFI to SetWindowSubclass. The window is a handle the API validates, and the procedure is a 'static fn of the SUBCLASSPROC signature."
)]
fn subclass(window: HWND) -> bool {
    // SAFETY: `window` is a handle, which the API checks rather than dereferences, and every path
    // reaching it comes through `ui::window_chrome::win32_hwnd` on the thread that owns the window.
    // `on_message` lives for the whole process, and the reference data is unused.
    unsafe { SetWindowSubclass(window, Some(on_message), SUBCLASS_ID, 0) != 0 }
}

extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass_id: usize,
    _reference_data: usize,
) -> LRESULT {
    match message {
        WM_QUERYENDSESSION => log_message("WM_QUERYENDSESSION", wparam, lparam),
        WM_ENDSESSION => {
            log_message("WM_ENDSESSION", wparam, lparam);
            let session_ends = wparam != 0;
            if session_ends && let Some(on_session_end) = ON_SESSION_END.get() {
                on_session_end();
            }
        }
        // Microsoft's subclassing contract: a subclass is removed before its window is destroyed.
        WM_NCDESTROY => remove_subclass(window),
        _ => {}
    }
    forward(window, message, wparam, lparam)
}

fn log_message(name: &str, wparam: WPARAM, lparam: LPARAM) {
    log::info!("session end: {name}, wParam {wparam:#x}, lParam {lparam:#x}");
}

#[allow(
    unsafe_code,
    reason = "FFI to RemoveWindowSubclass, with the window, procedure and id `subclass` installed."
)]
fn remove_subclass(window: HWND) {
    // SAFETY: called from `on_message`, so on the window's own thread, naming the procedure and id
    // `subclass` installed on it.
    unsafe { RemoveWindowSubclass(window, Some(on_message), SUBCLASS_ID) };
}

#[allow(
    unsafe_code,
    reason = "FFI to DefSubclassProc, from inside the subclass procedure with the arguments it was given."
)]
fn forward(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: called only from `on_message`, passing on the message it is handling unchanged, which
    // is the one context the API is defined for.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}
