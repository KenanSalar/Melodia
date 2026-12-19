//! SMTC on Windows and `MediaPlayer` on macOS, through souvlaki.

use std::sync::Arc;
use std::time::{Duration, Instant};

use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};
use tokio::sync::mpsc;

use tunebirch_core::config::Paths;
use tunebirch_core::error::describe;
use tunebirch_engine::player::engine::event_sink::{MediaControlsSync, PlayerEvent};
use tunebirch_engine::player::engine::state::{PlayerViewModel, amplitude_to_volume};
use tunebirch_engine::player::engine::types::PlaybackStatus;

use super::published::Published;
#[cfg(target_os = "windows")]
use super::smtc_display::SmtcDisplay;
use super::{cover_url, forward};

/// How often a playing position is handed over. Both panels advance their own clock between
/// updates, so this only has to keep the two from visibly diverging.
const TIMELINE_REFRESH: Duration = Duration::from_secs(5);

/// `panel` is `None` wherever the OS controls are unavailable, leaving the handle an inert no-op.
pub struct MediaControlsHandle {
    inner: std::sync::Mutex<MediaControlsInner>,
    /// Resolves the published artwork path for the panel's cover URL.
    paths: Arc<Paths>,
}

struct MediaControlsInner {
    panel: Option<Panel>,
    /// Kept for `attach_smtc`, which wires the late controls into the same channel.
    #[cfg(target_os = "windows")]
    event_tx: mpsc::Sender<PlayerEvent>,
    published: Published,
    last_timeline_push: Option<Instant>,
}

struct Panel {
    controls: MediaControls,
    #[cfg(target_os = "windows")]
    display: SmtcDisplay,
}

impl MediaControlsHandle {
    /// macOS creates the controls eagerly. On Windows souvlaki's SMTC backend panics without a
    /// non-null `HWND`, and no window exists at `AppState::init`, so the controls wait for
    /// `attach_smtc` once the event loop builds the Slint window.
    pub(super) fn new(tx: mpsc::Sender<PlayerEvent>, paths: Arc<Paths>) -> Self {
        #[cfg(not(target_os = "windows"))]
        let panel = {
            let controls = try_create_controls(None, tx);
            if controls.is_some() {
                log::info!("OS media controls initialized");
            }
            controls.map(|controls| Panel { controls })
        };

        #[cfg(target_os = "windows")]
        let panel: Option<Panel> = {
            log::info!("Windows SMTC init deferred until the OS window is shown");
            None
        };

        Self {
            inner: std::sync::Mutex::new(MediaControlsInner {
                panel,
                #[cfg(target_os = "windows")]
                event_tx: tx,
                published: Published::default(),
                last_timeline_push: None,
            }),
            paths,
        }
    }
}

fn try_create_controls(
    hwnd: Option<*mut std::ffi::c_void>,
    tx: mpsc::Sender<PlayerEvent>,
) -> Option<MediaControls> {
    match create_controls(hwnd, tx) {
        Ok(controls) => Some(controls),
        Err(e) => {
            log::warn!("Failed to initialize OS media controls: {}", describe(&e));
            None
        }
    }
}

#[cfg(target_os = "windows")]
impl MediaControlsHandle {
    /// `true` only when this call attached the controls, the caller's cue to re-sync: nothing
    /// reached the panel while the handle was inert.
    #[must_use]
    pub fn attach_smtc(&self, hwnd: *mut std::ffi::c_void) -> bool {
        let tx = {
            let guard = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.panel.is_some() {
                return false;
            }
            guard.event_tx.clone()
        };

        // Off the lock: COM and SMTC setup shouldn't hold up `sync()` from playback threads.
        let Some(panel) = try_attach_panel(hwnd, tx) else {
            return false;
        };

        let mut guard = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.panel.is_some() {
            // Lost a race with another `attach_smtc`.
            return false;
        }
        guard.panel = Some(panel);
        log::info!("Windows SMTC attached");
        true
    }
}

#[cfg(target_os = "windows")]
fn try_attach_panel(hwnd: *mut std::ffi::c_void, tx: mpsc::Sender<PlayerEvent>) -> Option<Panel> {
    // Ours first: souvlaki's drop detaches but leaves its position handler registered.
    let display = match SmtcDisplay::for_window(hwnd) {
        Ok(display) => display,
        Err(e) => {
            log::warn!("Failed to initialize OS media controls: {}", describe(&e));
            return None;
        }
    };
    let controls = try_create_controls(Some(hwnd), tx)?;
    Some(Panel { controls, display })
}

fn create_controls(
    hwnd: Option<*mut std::ffi::c_void>,
    tx: mpsc::Sender<PlayerEvent>,
) -> Result<MediaControls, souvlaki::Error> {
    let config = PlatformConfig {
        dbus_name: tunebirch_core::brand::SLUG,
        display_name: tunebirch_core::brand::NAME,
        hwnd,
    };

    let mut controls = MediaControls::new(config)?;

    controls.attach(move |event: MediaControlEvent| {
        if let Some(event) = translate_event(event) {
            forward(&tx, event);
        }
    })?;

    Ok(controls)
}

fn translate_event(event: MediaControlEvent) -> Option<PlayerEvent> {
    match event {
        MediaControlEvent::Play => Some(PlayerEvent::Play),
        MediaControlEvent::Pause => Some(PlayerEvent::Pause),
        MediaControlEvent::Toggle => Some(PlayerEvent::PlayPause),
        MediaControlEvent::Next => Some(PlayerEvent::Next),
        MediaControlEvent::Previous => Some(PlayerEvent::Previous),
        MediaControlEvent::Stop => Some(PlayerEvent::Stop),
        MediaControlEvent::SetPosition(MediaPosition(pos)) => {
            Some(PlayerEvent::SeekTo(u64::try_from(pos.as_millis()).unwrap_or(u64::MAX)))
        }
        MediaControlEvent::SetVolume(vol) => Some(PlayerEvent::SetVolume(amplitude_to_volume(vol))),
        MediaControlEvent::SetShuffle(on) => Some(PlayerEvent::SetShuffle(on)),
        // Relative seeks need the current position, which no `PlayerEvent` resolves.
        MediaControlEvent::Seek(_) | MediaControlEvent::SeekBy(_, _) => {
            log::debug!("Relative seek media event ignored (needs library API support)");
            None
        }
        MediaControlEvent::Raise | MediaControlEvent::Quit => {
            // Window control needs a Slint handle this layer deliberately doesn't hold.
            log::debug!("Window control media event ignored");
            None
        }
        MediaControlEvent::OpenUri(uri) => {
            log::debug!("Media controls OpenUri requested (ignored): {uri}");
            None
        }
        // `#[non_exhaustive]`: a variant a later souvlaki adds goes unanswered until mapped above.
        other => {
            log::debug!("Unmapped media control event ignored: {other:?}");
            None
        }
    }
}

impl MediaControlsSync for MediaControlsHandle {
    fn sync(&self, vm: &PlayerViewModel) {
        let mut guard = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let inner = &mut *guard;

        let changes = inner.published.changes(vm);
        let Some(panel) = inner.panel.as_mut() else {
            return;
        };

        if changes.metadata {
            let source = vm.source();
            if let Some(source) = source.as_ref() {
                let artwork_url =
                    source.artwork_path.map(|stored| cover_url(&self.paths.artwork_file(stored)));
                panel.publish(&MediaMetadata {
                    title: Some(source.title),
                    artist: panel_text(source.secondary),
                    album: panel_text(source.album),
                    duration: source.duration_ms.map(Duration::from_millis),
                    cover_url: artwork_url.as_deref(),
                });
            } else if let Err(e) = panel.set_metadata(&idle_metadata()) {
                log::debug!("Failed to clear media metadata: {}", describe(&e));
            }
        }

        if changes.status || changes.metadata || changes.position {
            let progress = Some(MediaPosition(Duration::from_millis(vm.position_ms)));
            let playback = match vm.status {
                PlaybackStatus::Playing => MediaPlayback::Playing { progress },
                PlaybackStatus::Paused => MediaPlayback::Paused { progress },
                PlaybackStatus::Stopped | PlaybackStatus::Loading => MediaPlayback::Stopped,
            };
            if let Err(e) = panel.controls.set_playback(playback) {
                log::debug!("Failed to set media playback status: {}", describe(&e));
            }
            inner.last_timeline_push = Some(Instant::now());
        }

        // Published back once the player took it: the panel's own request changes nothing.
        #[cfg(target_os = "macos")]
        if changes.shuffle
            && let Err(e) = panel.controls.set_shuffle(Some(vm.shuffle_enabled))
        {
            log::debug!("Failed to set media shuffle state: {}", describe(&e));
        }

        inner.published.record(vm, changes);
    }

    fn update_position(&self, position_ms: u64) {
        let mut guard = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let inner = &mut *guard;
        let Some(panel) = inner.panel.as_mut() else {
            return;
        };
        if inner.last_timeline_push.is_some_and(|at| at.elapsed() < TIMELINE_REFRESH) {
            return;
        }
        let progress = Some(MediaPosition(Duration::from_millis(position_ms)));
        if let Err(e) = panel.controls.set_playback(MediaPlayback::Playing { progress }) {
            log::debug!("Failed to update media position: {}", describe(&e));
        }
        inner.last_timeline_push = Some(Instant::now());
    }
}

impl Panel {
    /// souvlaki opens the cover before it commits any field, so one it can't open would hold the
    /// panel on the previous track.
    fn publish(&mut self, metadata: &MediaMetadata<'_>) {
        let Err(e) = self.set_metadata(metadata) else {
            return;
        };
        if metadata.cover_url.is_none() {
            log::debug!("Failed to set media metadata: {}", describe(&e));
            return;
        }
        match self.set_metadata(&MediaMetadata { cover_url: None, ..*metadata }) {
            Ok(()) => {
                log::warn!("Media panel refused the cover, published without it: {}", describe(&e));
            }
            Err(retry_error) => {
                log::debug!("Failed to set media metadata: {}", describe(&retry_error));
            }
        }
    }

    /// souvlaki leaves the thumbnail alone for an update naming no cover, and Windows keeps it, so
    /// there such an update goes over a cleared panel.
    fn set_metadata(&mut self, metadata: &MediaMetadata<'_>) -> Result<(), souvlaki::Error> {
        #[cfg(target_os = "windows")]
        if metadata.cover_url.is_none()
            && let Err(e) = self.display.clear()
        {
            log::debug!("Failed to blank the media panel: {}", describe(&e));
        }
        self.controls.set_metadata(metadata.clone())
    }
}

/// SMTC keeps any field an update leaves out, so a station would show the last track's artist;
/// macOS builds each update afresh.
fn panel_text(text: Option<&str>) -> Option<&str> {
    if cfg!(target_os = "windows") { Some(text.unwrap_or_default()) } else { text }
}

/// Windows' card fills an empty title row with the app's exe path, so there nothing playing is
/// titled with the app's name.
fn idle_metadata() -> MediaMetadata<'static> {
    MediaMetadata {
        title: cfg!(target_os = "windows").then_some(tunebirch_core::brand::NAME),
        ..MediaMetadata::default()
    }
}

#[cfg(test)]
#[path = "tests/souvlaki_backend_tests.rs"]
mod tests;
