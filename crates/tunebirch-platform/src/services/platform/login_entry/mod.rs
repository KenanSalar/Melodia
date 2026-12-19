//! The entry that starts Tunebirch at login, hidden in the tray. The entry is the setting: nothing
//! in `settings.json` mirrors it, so one another tool switched off reads off here too.
//!
//! A development build keeps an entry of its own, as it keeps a data folder of its own, so its
//! switch can't take over the installed app's.

// One entry per platform, each answering to the same names: `SUPPORTED`, `is_enabled`, `enable`,
// `rewrite` and `disable`.
cfg_select! {
    target_os = "linux" => {
        mod xdg;
        use self::xdg as os;
    }
    target_os = "windows" => {
        mod run_key;
        use self::run_key as os;
    }
    _ => {
        mod unsupported;
        use self::unsupported as os;
    }
}

use tunebirch_core::error::AppResult;

use super::install_kind::install_target;

/// Whether this platform has a login entry at all, for a control to hide by.
pub const SUPPORTED: bool = os::SUPPORTED;

/// Whether Tunebirch's own entry exists with nothing switching it off.
pub fn is_enabled() -> AppResult<bool> {
    os::is_enabled()
}

/// Writes the entry for the running binary, clearing whatever switched it off.
pub fn enable() -> AppResult<()> {
    os::enable(&install_target()?)
}

/// Deletes the entry, one already absent counting as deleted.
pub fn disable() -> AppResult<()> {
    os::disable()
}

/// Points an entry that is on at the running binary, so a moved `AppImage` or install folder keeps
/// starting at login. One switched off is left as it is.
pub fn refresh() -> AppResult<()> {
    if !os::is_enabled()? {
        return Ok(());
    }
    os::rewrite(&install_target()?)
}
