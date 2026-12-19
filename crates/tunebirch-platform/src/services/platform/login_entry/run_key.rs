//! A value under the user's `Run` key, which Explorer starts at login unless its twin under
//! `StartupApproved\Run` marks it off. Task Manager and Settings ▸ Apps ▸ Startup switch an entry
//! through that twin alone, leaving the `Run` value in place.

use std::path::Path;

use tunebirch_core::error::{AppError, AppResult};
use tunebirch_core::utils::exe::is_dev_build;

use crate::services::platform::launch::HIDDEN_FLAG;
use crate::services::platform::registry;

pub(super) const SUPPORTED: bool = true;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// The bit of the twin's first byte that is set while the entry is switched off. Undocumented:
/// `02` and `06` read on, and `01` (Settings) and `03`, each before a timestamp, off.
const SWITCHED_OFF: u8 = 1;

const VALUE_NAME: &str = tunebirch_core::brand::NAME;
const DEV_VALUE_NAME: &str = concat!(tunebirch_core::brand_name!(), " (development)");

#[expect(
    clippy::unnecessary_wraps,
    reason = "Every platform's entry answers to one signature, and the autostart file's read can fail."
)]
pub(super) fn is_enabled() -> AppResult<bool> {
    let name = value_name();
    let present = registry::read_user_string(RUN_KEY, name).is_some();
    Ok(present && approved(registry::read_user_binary(APPROVED_KEY, name).as_deref()))
}

/// Clears the twin too: a mark Task Manager or Settings left would keep the new entry off.
pub(super) fn enable(exe: &Path) -> AppResult<()> {
    rewrite(exe)?;
    registry::delete_user_value(APPROVED_KEY, value_name())
        .map_err(|e| AppError::io("clear the login entry's startup mark", e))
}

pub(super) fn rewrite(exe: &Path) -> AppResult<()> {
    let name = value_name();
    let command = format!("\"{}\" {HIDDEN_FLAG}", exe.display());
    if registry::read_user_string(RUN_KEY, name).is_some_and(|current| current == command) {
        return Ok(());
    }
    registry::set_user_string(RUN_KEY, name, &command)
        .map_err(|e| AppError::io("write the login entry", e))
}

pub(super) fn disable() -> AppResult<()> {
    let name = value_name();
    registry::delete_user_value(RUN_KEY, name)
        .map_err(|e| AppError::io("delete the login entry", e))?;
    registry::delete_user_value(APPROVED_KEY, name)
        .map_err(|e| AppError::io("clear the login entry's startup mark", e))
}

fn value_name() -> &'static str {
    if is_dev_build() { DEV_VALUE_NAME } else { VALUE_NAME }
}

/// An entry Explorer has no twin for was never switched, so it reads on.
fn approved(mark: Option<&[u8]>) -> bool {
    mark.and_then(<[u8]>::first).is_none_or(|&flags| flags & SWITCHED_OFF == 0)
}
