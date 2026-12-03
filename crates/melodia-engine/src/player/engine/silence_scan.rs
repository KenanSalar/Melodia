//! Where the playing track's music ends and the next one's starts, each scanned on a thread of its
//! own so the monitor can ask on every poll and never wait on a decode. One answer is kept per end,
//! for the track asked about last.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use melodia_audio::loudness::Stopped;
use melodia_audio::silence::{self, Floor};
use melodia_core::entities::track::{TrackAudio, TrackSummary};
use melodia_core::error::describe;
use melodia_playback::player::playback::crossfade::{MusicEnd, MusicStart};

pub struct SilenceScan {
    end: Cell,
    start: Cell,
}

impl Default for SilenceScan {
    fn default() -> Self {
        Self { end: Cell::new(Edge::End), start: Cell::new(Edge::Start) }
    }
}

impl SilenceScan {
    /// Where `track`'s music ends, `None` while its scan runs or where it ends in no silence.
    pub fn music_end(&self, track: &TrackSummary) -> Option<MusicEnd> {
        let end = self.end.ask(track)?;
        Some(MusicEnd { track_id: track.id, at_ms: ceil_millis(end) })
    }

    /// Where `track`'s music starts, `None` while its scan runs or where it starts in no silence.
    pub fn music_start(&self, track: &TrackSummary) -> Option<MusicStart> {
        let start = self.start.ask(track)?;
        Some(MusicStart { track_id: track.id, at_ms: floor_millis(start) })
    }
}

#[derive(Clone, Copy)]
enum Edge {
    End,
    Start,
}

impl Edge {
    fn find(
        self,
        audio: &TrackAudio,
        floor: Floor,
        stop: &AtomicBool,
    ) -> Result<Option<Duration>, Stopped> {
        let stopped = || stop.load(Ordering::Relaxed);
        match self {
            Self::End => silence::music_end(audio, floor, stopped),
            Self::Start => silence::music_start(audio, floor, stopped),
        }
    }

    fn log(self, audio: &TrackAudio, found: Option<Duration>, took: Duration) {
        match (self, found) {
            (Self::End, Some(end)) => {
                log::debug!("Silence scan of {audio}: the music ends at {end:?} ({took:?})");
            }
            (Self::End, None) => {
                log::debug!("Silence scan of {audio}: no silent tail ({took:?})");
            }
            (Self::Start, Some(start)) => {
                log::debug!("Silence scan of {audio}: the music starts at {start:?} ({took:?})");
            }
            (Self::Start, None) => {
                log::debug!("Silence scan of {audio}: no silent lead ({took:?})");
            }
        }
    }
}

/// One end's answer, for the track asked about last.
struct Cell {
    edge: Edge,
    slot: Arc<Mutex<Slot>>,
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
        found: Option<Duration>,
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

impl Cell {
    fn new(edge: Edge) -> Self {
        Self { edge, slot: Arc::default() }
    }

    /// `None` while `track`'s scan runs or where its edge is no silence. A track other than the
    /// last asked about starts a scan, stopping the one running.
    fn ask(&self, track: &TrackSummary) -> Option<Duration> {
        let mut slot = self.slot.lock();
        if slot.holds(track) {
            let Slot::Done { found, .. } = &*slot else {
                return None;
            };
            return *found;
        }

        if let Slot::Scanning { stop, .. } = &*slot {
            stop.store(true, Ordering::Relaxed);
        }
        let audio = track.audio();
        let stop = Arc::new(AtomicBool::new(false));
        let job = Job {
            edge: self.edge,
            audio: audio.clone(),
            floor: Floor::for_track(track.replaygain_track_gain),
            stop: Arc::clone(&stop),
        };
        *slot = match spawn(job, Arc::clone(&self.slot)) {
            Ok(()) => Slot::Scanning { audio, stop },
            // Settled, so the next poll doesn't try again.
            Err(e) => {
                log::warn!("Cannot start the silence scan: {}", describe(&e));
                Slot::Done { audio, found: None }
            }
        };
        None
    }
}

struct Job {
    edge: Edge,
    audio: TrackAudio,
    floor: Floor,
    stop: Arc<AtomicBool>,
}

impl Job {
    fn run(self, slot: &Mutex<Slot>) {
        let started = Instant::now();
        let Ok(found) = self.edge.find(&self.audio, self.floor, &self.stop) else {
            return;
        };
        let mut slot = slot.lock();
        if self.stop.load(Ordering::Relaxed) {
            return;
        }
        self.edge.log(&self.audio, found, started.elapsed());
        *slot = Slot::Done { audio: self.audio, found };
    }
}

fn spawn(job: Job, slot: Arc<Mutex<Slot>>) -> std::io::Result<()> {
    // A literal, which `crates/melodia/tests/packaging.rs`'s thread-name walk reads.
    let _detached = std::thread::Builder::new()
        .name("silence-scan".to_owned())
        .spawn(move || job.run(&slot))?;
    Ok(())
}

/// Rounded up, so a fade timed on it can't land short of the music.
fn ceil_millis(end: Duration) -> u64 {
    u64::try_from(end.as_nanos().div_ceil(1_000_000)).unwrap_or(u64::MAX)
}

/// Rounded down, so a start skipped to can't land past the music's first note.
fn floor_millis(start: Duration) -> u64 {
    u64::try_from(start.as_millis()).unwrap_or(u64::MAX)
}
