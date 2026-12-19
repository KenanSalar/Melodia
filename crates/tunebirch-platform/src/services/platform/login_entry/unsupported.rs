//! No login entry: the switch is hidden, so only boot's refresh reads here, finding nothing on.

use std::path::Path;

use tunebirch_core::error::{AppError, AppResult};

pub(super) const SUPPORTED: bool = false;

pub(super) fn is_enabled() -> AppResult<bool> {
    Ok(false)
}

pub(super) fn enable(_: &Path) -> AppResult<()> {
    Err(AppError::io_other("there is no login entry on this platform"))
}

pub(super) fn rewrite(_: &Path) -> AppResult<()> {
    Ok(())
}

pub(super) fn disable() -> AppResult<()> {
    Ok(())
}
