//! OS media controls: MPRIS on Linux, SMTC on Windows, `MediaPlayer` on macOS.
//!
//! `cfg`-split behind this façade. Linux serves MPRIS itself rather than through souvlaki, whose
//! `Position` is whatever it was last pushed: keeping that current means pushing on a timer, and
//! every push re-announces `PlaybackStatus`, which a phone bridge forwards to each paired phone
//! as a packet.

use std::path::Path;
use std::sync::Arc;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use tunebirch_core::config::Paths;
use tunebirch_core::error::describe;
use tunebirch_engine::player::engine::event_sink::{EventSink, PlayerEvent};

#[cfg(target_os = "linux")]
mod mpris_backend;
mod published;
#[cfg(target_os = "windows")]
mod smtc_display;
#[cfg(any(target_os = "windows", target_os = "macos"))]
mod souvlaki_backend;

#[cfg(target_os = "linux")]
pub use mpris_backend::MediaControlsHandle;
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub use souvlaki_backend::MediaControlsHandle;

/// Commands waiting between the OS callback and the player. Bounded, so a stalled consumer costs
/// key presses rather than memory.
const EVENT_CHANNEL_CAPACITY: usize = 32;

/// A handle that could not reach the OS is an inert no-op rather than an error: a headless
/// session or a missing bus leaves playback exactly as usable.
pub fn init_media_controls(
    paths: Arc<Paths>,
) -> (Arc<MediaControlsHandle>, mpsc::Receiver<PlayerEvent>) {
    let (tx, rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
    (Arc::new(MediaControlsHandle::new(tx, paths)), rx)
}

/// The channel keeps the OS callback thread off the `PlayerState` and handle locks, which it
/// could otherwise deadlock on.
pub fn spawn_event_receiver(
    tracker: &TaskTracker,
    shutdown_token: CancellationToken,
    mut rx: mpsc::Receiver<PlayerEvent>,
    sink: Arc<dyn EventSink>,
) {
    tracker.spawn(async move {
        loop {
            tokio::select! {
                biased;
                () = shutdown_token.cancelled() => break,
                maybe_event = rx.recv() => match maybe_event {
                    Some(event) => sink.handle(event),
                    None => break,
                },
            }
        }
        log::info!("Media control event receiver stopped");
    });
}

/// Hand a command to the player without blocking the OS thread it arrived on.
fn forward(tx: &mpsc::Sender<PlayerEvent>, event: PlayerEvent) {
    if let Err(e) = tx.try_send(event) {
        log::warn!("Dropped media control event due to full channel: {}", describe(&e));
    }
}

fn cover_url(file: &Path) -> String {
    format!("file://{}", file.display())
}
