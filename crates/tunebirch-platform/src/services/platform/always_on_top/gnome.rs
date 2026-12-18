//! GNOME backend for always-on-top, through the `window-calls` extension, GNOME Shell having no
//! interface of its own. `zbus::blocking` inside `spawn_blocking`, as in `kwin.rs`.

use tunebirch_core::brand;
use tunebirch_core::error::AppError;

use super::session_connection;

pub(super) const SHELL_SERVICE: &str = "org.gnome.Shell";
pub(super) const WINDOWS_PATH: &str = "/org/gnome/Shell/Extensions/Windows";
pub(super) const WINDOWS_INTERFACE: &str = "org.gnome.Shell.Extensions.Windows";

pub async fn set_always_on_top(pinned: bool) -> Result<(), AppError> {
    let pid = std::process::id();

    tokio::task::spawn_blocking(move || -> Result<(), AppError> {
        let conn = session_connection()?;

        let reply = conn
            .call_method(Some(SHELL_SERVICE), WINDOWS_PATH, Some(WINDOWS_INTERFACE), "List", &())
            .map_err(|e| AppError::window("Failed to list windows", e))?;

        let windows_json: String =
            reply.body().deserialize().map_err(|e| AppError::window("Invalid windows list", e))?;

        let windows: Vec<serde_json::Value> = serde_json::from_str(&windows_json)
            .map_err(|e| AppError::window("Failed to parse windows JSON", e))?;

        let pid_matches: Vec<&serde_json::Value> = windows
            .iter()
            .filter(|w| w.get("pid").and_then(serde_json::Value::as_u64) == Some(u64::from(pid)))
            .collect();

        // By `wm_class` where it can, so a transient dialog of ours isn't the one pinned.
        let window = pid_matches
            .iter()
            .find(|w| {
                w.get("wm_class")
                    .and_then(|c| c.as_str())
                    .is_some_and(|c| c.to_lowercase().contains(brand::SLUG))
            })
            .or(pid_matches.first())
            .ok_or_else(|| {
                AppError::window_msg(format!("Could not find {} window in GNOME", brand::NAME))
            })?;

        let window_id: u32 = window
            .get("id")
            .and_then(serde_json::Value::as_u64)
            .and_then(|id| u32::try_from(id).ok())
            .ok_or_else(|| {
                AppError::window_msg(format!("{} window has no valid id field", brand::NAME))
            })?;

        let method = if pinned { "MakeAbove" } else { "UnmakeAbove" };

        conn.call_method(
            Some(SHELL_SERVICE),
            WINDOWS_PATH,
            Some(WINDOWS_INTERFACE),
            method,
            &(window_id,),
        )
        .map_err(|e| AppError::window(format!("Failed to {method} window"), e))?;

        Ok(())
    })
    .await
    .map_err(|e| AppError::window("GNOME pin task panicked", e))?
}
