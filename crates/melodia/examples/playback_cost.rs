//! What a build's playback costs: plays a folder's audio back to back, gapless, at one case's
//! settings, and prints one JSON line of what the process allocated and a digest of what it played.
//! `scripts/compare-playback.py` runs it for two builds and compares them.
//!
//! Each file decodes whole before it mounts. At the app's depth a pull faster than real time
//! empties a file's ring while its feeder naps, and the deck holds.

use std::alloc::System;
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use melodia_audio::player::source::audio::{AudioSource, Sample, Shape};
use melodia_audio::player::source::file_decode::FileDecoder;
use melodia_core::entities::device_map::DeviceMap;
use melodia_core::entities::equalizer::{BAND_Q, EqMode, EqSetting, ParametricCurve};
use melodia_core::entities::parametric::{
    FilterKind, FilterSet, MAX_PARAMETRIC_FILTERS, ParametricFilter,
};
use melodia_core::entities::track::TrackAudio;
use melodia_core::error::describe;
use melodia_core::utils::audio_ext::is_audio_extension;
use melodia_engine::player::engine::backend::{PlaybackCheck, PlaybackEngine, TrackStart};
use melodia_engine::player::engine::fixtures::{test_start, whole_file};
use melodia_playback::player::playback::output::mixer::MixerPull;
use stats_alloc::{INSTRUMENTED_SYSTEM, StatsAlloc};

#[path = "../tests/common/cases.rs"]
mod cases;
#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/device.rs"]
mod device;
#[path = "../tests/common/effects.rs"]
mod effects;

use cases::Case;
use device::MATCHING;
use effects::BAKED_GAIN;

#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

/// The path a default listener plays, which the fingerprints leave to `bit_perfect.rs`.
const EFFECTS_OFF: Case =
    Case { name: "every effect off", device: MATCHING, speed: 1.0, settings: |_| Ok(()) };

/// A parametric curve as long as a set holds, weighed against the ten bands. Measured here alone
/// until the fingerprints pin one.
const PARAMETRIC: Case =
    Case { name: "a parametric curve", device: MATCHING, speed: 1.0, settings: parametric };

const CASES: [&Case; 12] = [
    &EFFECTS_OFF,
    &cases::EQUALIZER,
    &PARAMETRIC,
    &cases::LIMITER,
    &cases::REPLAYGAIN,
    &cases::CORRECTION,
    &cases::CROSSFEED,
    &cases::BAND_LIMITED,
    &cases::LINEAR,
    &cases::FASTER_SPEED,
    &cases::SLOWER_SPEED,
    &cases::EVERY_EFFECT,
];

/// A host's period. The digest takes the last block's trailing silence, so it pins this too.
const BLOCK_FRAMES: usize = 1_024;

/// Over the longest file, so one whose length rounds short still decodes whole.
const DECODE_AHEAD_MARGIN: Duration = Duration::from_secs(1);

const USAGE: &str = "usage: playback_cost --list | playback_cost --case <name> <music folder>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // A failure to report the failure has nowhere left to go.
            let _ = writeln!(io::stderr().lock(), "playback_cost: {}", describe(&e));
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> io::Result<()> {
    match args {
        [flag] if flag == "--list" => list(),
        [flag, name, folder] if flag == "--case" => measure(case_named(name)?, Path::new(folder)),
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, USAGE)),
    }
}

fn list() -> io::Result<()> {
    let mut out = io::stdout().lock();
    for case in CASES {
        writeln!(out, "{}", case.name)?;
    }
    Ok(())
}

fn case_named(name: &str) -> io::Result<&'static Case> {
    CASES.into_iter().find(|case| case.name == name).ok_or_else(|| {
        let message = format!("no case named {name:?}, `--list` names them");
        io::Error::new(io::ErrorKind::InvalidInput, message)
    })
}

/// Peaks spread over the audible range, alternately up and down, so every slot runs.
fn parametric(engine: &PlaybackEngine) -> io::Result<()> {
    let bands = (0_i32..).take(MAX_PARAMETRIC_FILTERS).map(|step| ParametricFilter {
        kind: FilterKind::Peaking,
        freq_hz: 30.0 * 1.4_f64.powi(step),
        gain_db: if step % 2 == 0 { 3.0 } else { -2.0 },
        q: BAND_Q,
    });
    let filters = FilterSet::try_from(bands.collect::<Vec<_>>()).map_err(io::Error::other)?;
    let setting = EqSetting {
        mode: EqMode::Parametric,
        parametric: ParametricCurve { filters, preamp: 0.0 },
        ..EqSetting::default()
    };
    let mut curves = DeviceMap::default();
    curves.insert(None, setting);
    engine.set_eq_enabled(true);
    engine.set_eq_curves(curves);
    Ok(())
}

fn measure(case: &Case, folder: &Path) -> io::Result<()> {
    let tracks = tracks_in(folder)?;
    let lengths = tracks.iter().map(length_of).collect::<io::Result<Vec<_>>>()?;
    let longest = lengths.iter().copied().max().unwrap_or_default();

    // Starts no worker, the engine spawning only a faded pause's or stop's landing.
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    let _entered = runtime.enter();
    let mut rig = Rig::new(case, longest + DECODE_AHEAD_MARGIN)?;
    let mut output = Output::new(case.device.shape());
    rig.play(tracks, &mut output)?;
    let allocated = ALLOCATOR.stats();

    let report = Report {
        music: lengths.iter().sum(),
        allocations: allocated.allocations + allocated.reallocations,
        bytes_allocated: allocated.bytes_allocated,
        held_steps: rig.engine.held_steps().iter().sum(),
        digest: output.digest(),
    };
    writeln!(io::stdout().lock(), "{report}")
}

/// The folder's audio by name, so every run plays it in one order.
fn tracks_in(folder: &Path) -> io::Result<Vec<TrackAudio>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let audio = path.extension().and_then(OsStr::to_str).is_some_and(is_audio_extension);
        if audio && path.is_file() {
            paths.push(path);
        }
    }
    if paths.is_empty() {
        let message = format!("no audio in {}", folder.display());
        return Err(io::Error::new(io::ErrorKind::InvalidInput, message));
    }
    paths.sort();
    Ok(paths.iter().map(|path| whole_file(&path.to_string_lossy())).collect())
}

/// The decode-ahead is sized past the longest file, so one of unknown length can't play whole.
fn length_of(track: &TrackAudio) -> io::Result<Duration> {
    let decoder = FileDecoder::open_track(track).map_err(io::Error::other)?;
    decoder.total_duration().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, format!("{track} reports no length"))
    })
}

/// A case's engine, and the mixer half pulled in place of the card.
struct Rig {
    engine: Arc<PlaybackEngine>,
    mixer: MixerPull,
    speed: f64,
}

impl Rig {
    fn new(case: &Case, decode_ahead: Duration) -> io::Result<Self> {
        let (engine, mixer) = case.engine(decode_ahead)?;
        Ok(Self { engine, mixer, speed: case.speed })
    }

    /// Plays `tracks` gapless to the end, advancing them as the monitor's tick does.
    fn play(&mut self, tracks: Vec<TrackAudio>, output: &mut Output) -> io::Result<()> {
        let mut upcoming = tracks.into_iter();
        if let Some(first) = upcoming.next() {
            let track = TrackStart { speed: self.speed, ..test_start(first, BAKED_GAIN) };
            self.engine.play_media(&track).map_err(io::Error::other)?;
        }
        self.stage(upcoming.next().as_ref())?;
        loop {
            output.pull(&mut self.mixer);
            match self.engine.check_playback_state() {
                PlaybackCheck::Playing => {}
                PlaybackCheck::GaplessTransition => {
                    self.engine.claim_gapless_handover();
                    // Ahead of the stage, so two whole files are the most held at once.
                    self.engine.collect_spent();
                    self.stage(upcoming.next().as_ref())?;
                }
                PlaybackCheck::EndOfStream => return Ok(()),
            }
        }
    }

    /// A file the preload can't open is only logged, which would end the run short.
    fn stage(&self, next: Option<&TrackAudio>) -> io::Result<()> {
        let Some(track) = next else {
            return Ok(());
        };
        self.engine.preload_gapless(track, BAKED_GAIN);
        self.engine
            .is_gapless_preloaded()
            .ok_or_else(|| io::Error::other(format!("{track} would not stage")))
    }
}

/// What the mixer plays, digested a block at a time: a run's whole output is too long to hold.
struct Output {
    block: Vec<Sample>,
    bytes: Vec<u8>,
    hasher: blake3::Hasher,
}

impl Output {
    fn new(device: Shape) -> Self {
        let samples = BLOCK_FRAMES * usize::from(device.channels.get());
        Self {
            block: vec![0.0; samples],
            bytes: Vec::with_capacity(samples * size_of::<Sample>()),
            hasher: blake3::Hasher::new(),
        }
    }

    /// The fingerprints' bytes: each sample as a little-endian `f32`.
    fn pull(&mut self, mixer: &mut MixerPull) {
        mixer.fill(&mut self.block);
        self.bytes.clear();
        self.bytes.extend(self.block.iter().flat_map(|sample| sample.to_le_bytes()));
        self.hasher.update(&self.bytes);
    }

    fn digest(&self) -> blake3::Hash {
        self.hasher.finalize()
    }
}

/// One run, as the JSON line the comparison reads.
struct Report {
    music: Duration,
    /// Reallocations included.
    allocations: usize,
    bytes_allocated: usize,
    held_steps: u64,
    digest: blake3::Hash,
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            r#"{{"music_ms": {}, "allocations": {}, "bytes_allocated": {}, "held_steps": {}, "digest": "{}"}}"#,
            self.music.as_millis(),
            self.allocations,
            self.bytes_allocated,
            self.held_steps,
            self.digest.to_hex()
        )
    }
}
