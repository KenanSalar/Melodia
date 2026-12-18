//! The backend half of boot: background tasks, the restored queue, and what a launch plays.

use std::sync::Arc;

use slint::ComponentHandle;

use tunebirch_app::state::{AppState, StartupChannels};
use tunebirch_app::{library, services, tasks};
use tunebirch_core::error::describe;
use tunebirch_core::utils;
use tunebirch_engine::player::engine::event_sink::EventSink;
use tunebirch_integrations::services::integrations;
use tunebirch_platform::services::platform;
use tunebirch_ui::AppWindow;
use tunebirch_views::ui;

/// Spawns every always-running background task and the OS media-control event receiver.
pub fn spawn_background_tasks(
    spawner: &tasks::TaskSpawner,
    state: &AppState,
    mut channels: StartupChannels,
) {
    tasks::playback_monitor::spawn(spawner, state);
    tasks::file_event_processor::spawn(spawner, state, channels.file_event_rx);
    tasks::queue_prune::spawn(spawner, state);
    tasks::equalizer_follow::spawn(spawner, state);
    // Before the restore, whose first window change it has to see.
    tasks::queue_window::spawn(spawner, state);
    tasks::loudness::spawn(spawner, state);
    tasks::retroactive_hash::spawn(spawner, state);
    tasks::search_text_backfill::spawn(spawner, state);
    tasks::artwork_restore::spawn(spawner, state);
    tasks::artwork_sweep::spawn(spawner, state);
    // The once-per-install passes, each gated on its own settings marker.
    tasks::artwork_renormalize::spawn(spawner, state);
    tasks::rating_import::spawn(spawner, state);
    tasks::m4a_rating_backfill::spawn(spawner, state);
    tasks::iff_tag_repair::spawn(spawner, state);
    tasks::tag_backfill::spawn(spawner, state);
    tasks::embedded_cue_probe::spawn(spawner, state);
    // Before any callback can set a rating.
    tasks::rating_writeback::spawn(spawner, state);
    tasks::heap_trim::spawn(spawner, state.sinks.view_model.subscribe());
    tasks::audio_health::spawn(spawner, state);
    tasks::device_volume::spawn(spawner, state);
    // Before any playback can fire an `UpdatePlayCount`.
    tasks::play_count_flusher::spawn(spawner, state, channels.play_count_flushes);
    tasks::scrobble::spawn(spawner, state);
    tasks::discord_presence::spawn(spawner, state);
    // Started here when already enabled, so the card connects while idle rather than on the
    // first track.
    state.discord.start_if_enabled();

    if let Some(rx) = channels.media_control_rx.take() {
        let sink: Arc<dyn EventSink> =
            Arc::new(ui::shell::event_sink::SlintEventSink { state: state.clone() });
        integrations::media_controls::spawn_event_receiver(
            &state.task_tracker,
            state.shutdown_token.clone(),
            rx,
            sink,
        );
        log::info!("Media controls event receiver started");
    }
}

/// Restore the persisted queue and the station over it from disk (best-effort; missing file is OK).
pub fn restore_persisted_playback(runtime: &tokio::runtime::Runtime, state: &AppState) {
    if let Err(e) = runtime.block_on(library::queue::restore_persisted_playback(state)) {
        log::warn!("Failed to restore persisted playback: {}", describe(&e));
    }
}

/// Holds the files opened from outside the library to their rule: after
/// [`restore_persisted_playback`], whose queue keeps what it holds, and before
/// [`open_startup_files`] can import one.
pub fn sweep_outside_files(runtime: &tokio::runtime::Runtime, state: &AppState) {
    if let Err(e) = runtime.block_on(library::outside::sweep(state)) {
        log::warn!("Failed to sweep the files opened from outside the library: {}", describe(&e));
    }
}

/// Plays a restored source when "Resume on Startup" is on, here so the first frame paints
/// `Playing`. A station re-opens through the same call and paints `Connecting…` instead.
pub fn maybe_resume_on_startup(
    state: &AppState,
    startup_settings: Option<&services::settings::SettingsData>,
) {
    let resume_enabled = startup_settings.is_some_and(|s| s.playback.resume_on_startup);
    if !resume_enabled {
        return;
    }
    // The guard drops before `player_play`, which re-enters this lock.
    let has_source = {
        let s = tunebirch_engine::player::engine::state::lock_state(&state.player_state);
        s.source.is_some()
    };
    if has_source && let Err(e) = library::playback::player_play(&state.playback_ctx()) {
        log::warn!("resume_on_startup: player_play failed: {}", describe(&e));
    }
}

/// Plays the files this launch was handed, after [`restore_persisted_playback`] so they win over
/// what the last session left. Synchronous, so the first frame paints what was opened.
pub fn open_startup_files(
    runtime: &tokio::runtime::Runtime,
    state: &AppState,
    files: &[std::path::PathBuf],
) {
    let paths: Vec<String> = files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    // Too early to toast: the bridge installs with the UI and drops what arrives before it.
    if let Err(e) = runtime.block_on(library::queue::open_files(state, paths)) {
        log::warn!("Failed to open the files given on the command line: {}", describe(&e));
    }
}

/// Starts accepting forwarded launches, including those queued since the boot's claim.
pub fn serve_file_opens(
    state: &AppState,
    app: &AppWindow,
    listener: platform::single_instance::Listener,
) {
    let state = state.clone();
    let weak = app.as_weak();

    platform::single_instance::serve(listener, move |paths| {
        // Raised either way: an empty forward is a launch to get at the window.
        let _ = weak.upgrade_in_event_loop(|ui| ui::shell::tray_bridge::raise_window(&ui));

        if paths.is_empty() {
            return;
        }
        let state = state.clone();
        state.runtime.clone().spawn(async move {
            if let Err(e) = library::queue::open_files(&state, paths).await {
                log::warn!("Failed to open forwarded files: {}", describe(&e));
                utils::toast::notify(utils::toast::ToastKind::OperationFailed, describe(&e));
            }
        });
    });
}

/// What a shell reports for a process Ctrl+C ended: 128 plus SIGINT's number.
const INTERRUPTED_EXIT_CODE: i32 = 130;

/// Quits on a console's Ctrl+C as the tray's Quit does, so `main` saves state on the way out
/// instead of the OS ending the process at once. A second press before the tasks are cancelled
/// ends a shutdown that hangs, tokio keeping SIGINT on unix once it has listened.
pub fn quit_on_console_interrupt(spawner: &tasks::TaskSpawner) {
    spawner.spawn_cancellable(|shutdown| async move {
        shutdown.run_until_cancelled(answer_console_interrupts()).await;
    });
}

async fn answer_console_interrupts() {
    if let Err(e) = tokio::signal::ctrl_c().await {
        log::warn!("Ctrl+C listener: {}", describe(&e));
        return;
    }
    log::info!("Ctrl+C received; quitting");
    if let Err(e) = slint::quit_event_loop() {
        log::warn!("Ctrl+C: quit_event_loop: {}", describe(&e));
    }
    match tokio::signal::ctrl_c().await {
        Ok(()) => {
            // No log flush or temp cleanup: both touch the disk, which may be what hangs.
            log::warn!("Second Ctrl+C; exiting before the shutdown finished");
            std::process::exit(INTERRUPTED_EXIT_CODE);
        }
        Err(e) => log::warn!("Ctrl+C listener: {}", describe(&e)),
    }
}

/// Restarts folder watching and runs the launch reconcile, tracked so shutdown awaits its writes.
pub fn spawn_resume_watching(spawner: &tasks::TaskSpawner, state: &AppState) {
    let state_for_init = state.clone();
    spawner.spawn(async move {
        if let Err(e) = tasks::resume_watching::run(&state_for_init).await {
            log::warn!("Resuming folder watching failed: {}", describe(&e));
        }
    });
}
