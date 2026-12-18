//! `KWin` backend for always-on-top. `KWin` has no D-Bus method for `keepAbove`, so both
//! directions are scripts: [`set_always_on_top`] runs a one-shot that flips our window's flag, and
//! [`watch_keep_above`] leaves one running that reports every change to it back. `zbus::blocking`
//! inside `spawn_blocking`, per the zbus footgun.

use std::path::Path;

use tokio::sync::watch;
use zbus::interface;
use zbus::object_server::Interface;
use zbus::zvariant::ObjectPath;

use super::session_connection;
use tunebirch_core::error::AppError;

pub(super) const KWIN_SERVICE: &str = "org.kde.KWin";
const SCRIPTING_PATH: ObjectPath<'static> = ObjectPath::from_static_str_unchecked("/Scripting");
const SCRIPTING_INTERFACE: &str = "org.kde.kwin.Scripting";
const SCRIPT_INTERFACE: &str = "org.kde.kwin.Script";
const PIN_PLUGIN: &str = concat!(tunebirch_core::brand_slug!(), "_pin");

/// Where the watcher script calls back, on the connection that loaded it. Spelled out rather than
/// built from `brand`, as the interface name has to be: zbus checks that one at macro expansion.
const REPORT_PATH: &str = "/io/github/kenansalar/Tunebirch/KeepAbove";
const REPORT_METHOD: &str = "Changed";

pub async fn set_always_on_top(data_dir: &Path, pinned: bool) -> Result<(), AppError> {
    let pid = std::process::id();
    let script_path = data_dir.join("kwin_pin.js");

    tokio::task::spawn_blocking(move || -> Result<(), AppError> {
        let script_content = format!(
            r"var clients = workspace.stackingOrder;
for (var i = 0; i < clients.length; i++) {{
    var w = clients[i];
    if (w.pid === {pid}) {{
        w.keepAbove = {pinned};
    }}
}}",
        );

        std::fs::write(&script_path, &script_content)
            .map_err(|e| AppError::window("Failed to write KWin script", e))?;

        let conn = session_connection()?;
        let script_obj_path = load_and_run(&conn, &script_path, PIN_PLUGIN)?;

        // `KWin` reads the file on a worker thread after `run` returns, and a stop deletes the
        // script, so this leans on a one-line read beating the next two round trips.
        let _ = conn.call_method(
            Some(KWIN_SERVICE),
            &script_obj_path,
            Some(SCRIPT_INTERFACE),
            "stop",
            &(),
        );
        unload(&conn, PIN_PLUGIN);

        let _ = std::fs::remove_file(&script_path);

        Ok(())
    })
    .await
    .map_err(|e| AppError::window("KWin pin task panicked", e))?
}

/// Nothing else tells a client when `KWin`'s own keep-above titlebar button moves the pin.
pub async fn watch_keep_above(
    data_dir: &Path,
    reports: watch::Sender<bool>,
) -> Result<(), AppError> {
    let script_path = data_dir.join("kwin_keep_above.js");
    let plugin = keep_above_plugin(data_dir);

    tokio::task::spawn_blocking(move || -> Result<(), AppError> {
        let conn = session_connection()?;
        let bus_name = conn
            .unique_name()
            .ok_or_else(|| AppError::window_msg("D-Bus connection has no unique name"))?
            .to_string();

        conn.object_server()
            .at(REPORT_PATH, KeepAboveReports { reports })
            .map_err(|e| AppError::window("Failed to serve keep-above reports", e))?;

        // The file stays, `KWin` reading it after `run` returns and this script never stopping.
        std::fs::write(&script_path, keep_above_script(std::process::id(), &bus_name))
            .map_err(|e| AppError::window("Failed to write KWin script", e))?;

        load_and_run(&conn, &script_path, &plugin).map(drop)
    })
    .await
    .map_err(|e| AppError::window("KWin keep-above watch task panicked", e))?
}

struct KeepAboveReports {
    reports: watch::Sender<bool>,
}

// `spawn = false` because zbus otherwise hands each call its own task, and two quick toggles can
// then land in the wrong order and leave the button on the state `KWin` left behind.
#[interface(name = "io.github.kenansalar.Tunebirch.KeepAbove", spawn = false)]
impl KeepAboveReports {
    /// Spelled out rather than derived, [`REPORT_METHOD`] being the script's copy.
    #[zbus(name = "Changed")]
    fn changed(&self, keep_above: bool) {
        self.reports.send_replace(keep_above);
    }
}

/// `windowAdded` is Plasma 6's name for Plasma 5's `clientAdded`. Tracking new windows matters
/// beyond startup: a hide to the tray unmaps ours, and showing it again adds a fresh one.
fn keep_above_script(pid: u32, bus_name: &str) -> String {
    let interface = KeepAboveReports::name();
    format!(
        r#"function track(window) {{
    if (window.pid !== {pid}) {{
        return;
    }}
    window.keepAboveChanged.connect(function () {{
        callDBus("{bus_name}", "{REPORT_PATH}", "{interface}", "{REPORT_METHOD}", window.keepAbove);
    }});
}}
var windows = workspace.stackingOrder;
for (var i = 0; i < windows.length; i++) {{
    track(windows[i]);
}}
(workspace.windowAdded || workspace.clientAdded).connect(track);"#
    )
}

/// Named per data root, so a relaunch replaces the script its previous run left loaded while a
/// second instance on another root keeps its own.
fn keep_above_plugin(data_dir: &Path) -> String {
    let digest = blake3::hash(data_dir.as_os_str().as_encoded_bytes());
    format!("{}_keep_above_{}", tunebirch_core::brand::SLUG, &digest.to_hex()[..16])
}

/// Replaces a script already loaded under `plugin`.
fn load_and_run(
    conn: &zbus::blocking::Connection,
    script_path: &Path,
    plugin: &str,
) -> Result<ObjectPath<'static>, AppError> {
    unload(conn, plugin);

    let script_path_str = script_path.to_string_lossy().into_owned();
    let reply = conn
        .call_method(
            Some(KWIN_SERVICE),
            &SCRIPTING_PATH,
            Some(SCRIPTING_INTERFACE),
            "loadScript",
            &(&script_path_str, plugin),
        )
        .map_err(|e| AppError::window("Failed to load KWin script", e))?;

    let script_id: i32 = reply
        .body()
        .deserialize()
        .map_err(|e| AppError::window("Invalid script ID from KWin", e))?;

    let script_obj_path = ObjectPath::try_from(format!("/Scripting/Script{script_id}"))
        .map_err(|e| AppError::window("Invalid script path", e))?;

    conn.call_method(Some(KWIN_SERVICE), &script_obj_path, Some(SCRIPT_INTERFACE), "run", &())
        .map_err(|e| AppError::window("Failed to run KWin script", e))?;

    Ok(script_obj_path)
}

fn unload(conn: &zbus::blocking::Connection, plugin: &str) {
    let _ = conn.call_method(
        Some(KWIN_SERVICE),
        &SCRIPTING_PATH,
        Some(SCRIPTING_INTERFACE),
        "unloadScript",
        &(plugin,),
    );
}

#[cfg(test)]
#[path = "tests/kwin_tests.rs"]
mod tests;
