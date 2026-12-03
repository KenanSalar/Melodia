//! Where the playing track's music ends, scanned on a thread of its own so the monitor can ask on
//! every poll and never wait on a decode. One answer is kept, for the track asked about last.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use melodia_audio::silence::{self, Floor};
use melodia_core::entities::track::{TrackAudio, TrackSummary};
use melodia_core::error::describe;

/// Where a track's music ends, and the track it was asked for: the ask runs ahead of the state
/// lock, so a decision made after a start can tell it describes another track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusicEnd {
    pub track_id: i64,
    pub at_ms: u64,
}

#[derive(Default)]
pub struct SilenceScan {
    end: Arc<Mutex<Slot>>,
}

#[derive(Default)]
enum Slot {
    #[default]
    Idle,
    /// The ask replacing a job sets its `stop` under this lock, so a job finding it clear there is
    /// still the one asked for.
    Scanning {
        audio: TrackAudio,
        stop: Arc<AtomicBool>,
    },
    Done {
        audio: TrackAudio,
        music_end: Option<Duration>,
    },
}

impl Slot {
    /// Compared in place: `TrackSummary::audio` clones the path, and the monitor asks every poll.
    fn holds(&self, track: &TrackSummary) -> bool {
        match self {
            Self::Idle => false,
            Self::Scanning { audio, .. } | Self::Done { audio, .. } => {
                audio.path == track.file_path && audio.span == track.span
            }
        }
    }
}

impl SilenceScan {
    /// Where `track`'s music ends, `None` while its scan runs or where it ends in no silence. A
    /// track other than the last asked about starts a scan, stopping the one running.
    pub fn music_end(&self, track: &TrackSummary) -> Option<MusicEnd> {
        let mut slot = self.end.lock();
        if slot.holds(track) {
            let Slot::Done { music_end, .. } = &*slot else {
                return None;
            };
            return music_end.map(|end| MusicEnd { track_id: track.id, at_ms: ceil_millis(end) });
        }

        if let Slot::Scanning { stop, .. } = &*slot {
            stop.store(true, Ordering::Relaxed);
        }
        let audio = track.audio();
        let floor = Floor::for_track(track.replaygain_track_gain);
        let stop = Arc::new(AtomicBool::new(false));
        *slot = match spawn_scan(Arc::clone(&self.end), audio.clone(), floor, Arc::clone(&stop)) {
            Ok(()) => Slot::Scanning { audio, stop },
            // Settled, so the next poll doesn't try again.
            Err(e) => {
                log::warn!("Cannot start the silence scan: {}", describe(&e));
                Slot::Done { audio, music_end: None }
            }
        };
        None
    }
}

fn spawn_scan(
    slot: Arc<Mutex<Slot>>,
    audio: TrackAudio,
    floor: Floor,
    stop: Arc<AtomicBool>,
) -> std::io::Result<()> {
    // A literal, which `crates/melodia/tests/packaging.rs`'s thread-name walk reads.
    let _detached = std::thread::Builder::new()
        .name("silence-scan".to_owned())
        .spawn(move || scan(&slot, audio, floor, &stop))?;
    Ok(())
}

fn scan(slot: &Mutex<Slot>, audio: TrackAudio, floor: Floor, stop: &AtomicBool) {
    let started = Instant::now();
    let Ok(music_end) = silence::music_end(&audio, floor, || stop.load(Ordering::Relaxed)) else {
        return;
    };
    let mut slot = slot.lock();
    if stop.load(Ordering::Relaxed) {
        return;
    }
    let took = started.elapsed();
    match music_end {
        Some(end) => log::debug!("Silence scan of {audio}: the music ends at {end:?} ({took:?})"),
        None => log::debug!("Silence scan of {audio}: no silent tail ({took:?})"),
    }
    *slot = Slot::Done { audio, music_end };
}

/// Rounded up, so a fade timed on it can't land short of the music.
fn ceil_millis(end: Duration) -> u64 {
    u64::try_from(end.as_nanos().div_ceil(1_000_000)).unwrap_or(u64::MAX)
}
