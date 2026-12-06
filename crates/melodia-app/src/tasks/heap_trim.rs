//! Two heap trims after startup: one once the boot's short-lived allocations have settled, which
//! the allocator keeps rather than returns, and one after the pool closes the connections the
//! boot opened. Then one each time playback goes idle, paused or stopped, once the pool has closed
//! what the song changes opened.
//!
//! **It must not become periodic.** The RSS climb over a long session is live memory
//! `malloc_trim` cannot return: egl-wayland2 1.0.2 never dispatches the queue it puts the window's
//! buffers on under explicit sync, so it grows by an event per frame drawn, in any view. Fixed
//! upstream in 6235dd8. An ad-hoc
//! [`trim`](melodia_platform::services::platform::allocator::trim) after a bulk free is still fine.

use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::tasks::TaskSpawner;
use melodia_engine::player::engine::state::PlayerViewModelLight;
use melodia_platform::services::platform::allocator::trim;
use melodia_store::database::IDLE_CONNECTIONS_CLOSED_WITHIN;

/// How long to let the startup churn settle before the first trim.
const AFTER_STARTUP: Duration = Duration::from_secs(10);

/// How long past the pool's closes a trim waits, each close coming within
/// [`IDLE_CONNECTIONS_CLOSED_WITHIN`] of a last call that may land after the wait starts.
const AFTER_POOL_CLOSES: Duration = Duration::from_secs(15);

const UNTIL_CONNECTIONS_REAPED: Duration =
    IDLE_CONNECTIONS_CLOSED_WITHIN.saturating_add(AFTER_POOL_CLOSES);

const TRIMS: [Duration; 2] = [AFTER_STARTUP, UNTIL_CONNECTIONS_REAPED];

pub fn spawn(spawner: &TaskSpawner, view_model: watch::Receiver<Option<PlayerViewModelLight>>) {
    let started = Instant::now();
    spawner.spawn_cancellable(move |shutdown| trim_after_startup(shutdown, started));
    spawner.spawn_cancellable(move |shutdown| trim_once_playback_idles(shutdown, view_model));
    log::info!(
        "Heap trims scheduled ({}s and {}s after startup)",
        TRIMS[0].as_secs(),
        TRIMS[1].as_secs()
    );
}

async fn trim_after_startup(shutdown: CancellationToken, started: Instant) {
    for after in TRIMS {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return,
            () = tokio::time::sleep_until(started + after) => trim(),
        }
    }
}

/// Trims [`UNTIL_CONNECTIONS_REAPED`] after playback pauses or stops, unless it resumes first.
/// Armed by the change rather than the status: a launch restores idle, and startup's second trim
/// already covers that moment.
async fn trim_once_playback_idles(
    shutdown: CancellationToken,
    mut view_model: watch::Receiver<Option<PlayerViewModelLight>>,
) {
    let mut idle = is_idle(view_model.borrow_and_update().as_ref());
    // A placeholder until the first pause, and a fired `Sleep` stays ready, so `armed` guards it.
    let trim_due = tokio::time::sleep(UNTIL_CONNECTIONS_REAPED);
    tokio::pin!(trim_due);
    let mut armed = false;

    loop {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return,
            changed = view_model.changed() => {
                if changed.is_err() {
                    return;
                }
                let now_idle = is_idle(view_model.borrow().as_ref());
                match (idle, now_idle) {
                    (false, true) => {
                        trim_due.as_mut().reset(Instant::now() + UNTIL_CONNECTIONS_REAPED);
                        armed = true;
                    }
                    (true, false) => armed = false,
                    (true, true) | (false, false) => {}
                }
                idle = now_idle;
            }
            () = &mut trim_due, if armed => {
                armed = false;
                trim();
                log::debug!("Heap trimmed after playback went idle");
            }
        }
    }
}

fn is_idle(view_model: Option<&PlayerViewModelLight>) -> bool {
    view_model.is_none_or(|vm| vm.status.is_idle())
}
