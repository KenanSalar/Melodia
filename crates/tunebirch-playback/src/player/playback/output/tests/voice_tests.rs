//! Tests for one voice: the counts the transport reads, the clock, and the two control ops that
//! have to land before they return.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::super::convert::Resampler;
use super::{PlayingSource, SOURCE_SLOTS, Voice, VoicePull, pair};
use crate::player::playback::crossfade::FadeShared;
use crate::player::playback::crossfeed::CrossfeedShared;
use crate::player::playback::equalizer::{DspControls, EqShared, EqSource};
use crate::player::playback::filters::shared::{FilterSetWriter, Levelling};
use crate::player::playback::replaygain::TrackReplayGain;
use crate::player::playback::tests::helpers::{TestSource, bits, fill_sine, shape};
use crate::player::playback::visualizer::{VisualizerShared, VisualizerTap};
use tunebirch_audio::player::source::audio::{Shape, SourceFormat};
use tunebirch_core::entities::crossfeed::CrossfeedSetting;
use tunebirch_core::entities::equalizer::TenBandCurve;
use tunebirch_core::entities::parametric::{FilterKind, FilterSet, ParametricFilter};

const RATE: u32 = 44_100;

/// One channel at `rate`, which is every device this suite stands up bar one.
fn mono(rate: u32) -> Shape {
    shape(1, rate)
}

fn silence(frames: u32, rate: u32) -> TestSource {
    TestSource::new(vec![0.0; usize::try_from(frames).unwrap_or(0)], 1, rate)
}

/// `seconds` of silence at `rate`, for the cases that assert on a clock rather than on samples.
fn seconds_of(seconds: u32, rate: u32) -> TestSource {
    silence(seconds.saturating_mul(rate), rate)
}

/// Pull `frames` from the voice on this thread, as the output callback would.
fn pump(pull: &mut VoicePull, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames];
    let reached = pull.render(&mut out);
    out.truncate(reached);
    out
}

/// A background thread standing in for the output callback, so a control op that blocks until it is
/// serviced has something to be serviced by. `crates/tunebirch/tests/crossfade.rs` runs the same
/// arrangement the other way round, pulling on the test thread and driving the control op off it.
struct Callback {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Callback {
    fn start(mut pull: VoicePull) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                pump(&mut pull, 256);
                thread::sleep(Duration::from_millis(1));
            }
        });
        Self { stop, handle: Some(handle) }
    }
}

impl Drop for Callback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// A voice must never read as empty between being fed and the callback noticing, because that is
/// exactly the window `is_crossfading` asks in — it reads the idle voice the instant after a
/// crossfade has started a source on it.
#[test]
fn append_is_counted_before_the_callback_has_seen_it() {
    let (voice, _pull) = pair(mono(RATE));

    assert!(voice.is_empty());
    voice.append(silence(64, RATE));
    assert_eq!(voice.len(), 1, "the count must not wait for the audio thread");
}

#[test]
fn a_source_that_runs_out_empties_the_voice() {
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(silence(64, RATE));

    pump(&mut pull, 256);
    assert!(voice.is_empty());
}

#[test]
fn a_staged_source_starts_when_the_one_ahead_of_it_ends() {
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(TestSource::new(vec![0.25; 4], 1, RATE));
    voice.append(TestSource::new(vec![0.75; 4], 1, RATE));
    assert_eq!(voice.len(), 2);

    let out = pump(&mut pull, 8);
    assert_eq!(out, vec![0.25, 0.25, 0.25, 0.25, 0.75, 0.75, 0.75, 0.75]);
    assert!(voice.is_empty());
}

/// The gapless successor is the reason the clock re-anchors on a transition rather than on a clear:
/// without it the second track's progress bar starts wherever the first one finished.
#[test]
fn the_clock_re_anchors_when_a_staged_source_takes_over() {
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(silence(1_000, RATE));
    voice.append(silence(1_000, RATE));

    pump(&mut pull, 1_200);
    let position = voice.position();
    assert!(
        position < Duration::from_millis(10),
        "the successor's clock started at {position:?} rather than at its own beginning"
    );
}

/// Appending is not mounting: until the callback takes the source over there is nothing to report,
/// and a rate of zero is what the clock pair says before that.
#[test]
fn a_voice_reports_nothing_playing_until_a_source_mounts() {
    let (voice, mut pull) = pair(mono(RATE));
    assert_eq!(voice.playing(), None, "an empty voice");

    voice.append(silence(100, RATE));
    assert_eq!(voice.playing(), None, "appended, not yet serviced");

    pump(&mut pull, 10);
    assert_eq!(voice.playing().map(|playing| playing.shape), Some(mono(RATE)));
}

/// A gapless successor takes the voice over inside the callback, with no control op the engine
/// could hang a report on, so the voice has to answer for it. Rates, formats and processing all
/// differ between the two so that any one of them left behind shows.
#[test]
fn the_report_follows_a_staged_source_when_it_takes_over() {
    let (voice, mut pull) = pair(mono(RATE));
    let cd = SourceFormat { bits: 16, float: false, lossy: false };
    let hi_res = SourceFormat { bits: 24, float: false, lossy: false };
    voice.append(silence(100, RATE).with_format(cd));
    voice.append(silence(100, 96_000).with_format(hi_res).engaged());

    pump(&mut pull, 50);
    let first = Some(PlayingSource { shape: mono(RATE), format: cd, dsp_engaged: false });
    assert_eq!(voice.playing(), first, "the first track");

    pump(&mut pull, 60);
    let second = Some(PlayingSource { shape: mono(96_000), format: hi_res, dsp_engaged: true });
    assert_eq!(voice.playing(), second, "the successor");
}

/// Media time, whatever the speed. rodio counted output frames after its speed wrapper, so a
/// position had to be read on one timeline and reported on another; there is one timeline here.
#[test]
fn the_position_counts_media_frames_rather_than_output_frames() {
    for speed in [0.5, 1.0, 2.0] {
        let (voice, mut pull) = pair(mono(RATE));
        voice.append(seconds_of(1, RATE));
        voice.set_speed(speed);

        let output_frames: u32 = 4_410;
        pump(&mut pull, usize::try_from(output_frames).unwrap_or(0));

        let want = Duration::from_secs_f64(f64::from(output_frames) * speed / f64::from(RATE));
        // At the ear, which is off the converter's lookahead where it interpolates.
        let got = voice.heard(Duration::ZERO);
        assert!(
            got.abs_diff(want) < Duration::from_millis(2),
            "at speed {speed} the voice read {got:?}, expected about {want:?}"
        );
    }
}

/// The kernel pulls frames past the one it interpolates, and those are counted before anyone hears
/// them. At twice the speed its reach is 128 frames, about 2.9 ms, so an ear left on the pulled
/// count would read that far ahead; linear reads one frame ahead, too little to tell from rounding.
#[test]
fn the_ear_is_read_off_the_converters_lookahead() {
    let (voice, mut pull) = pair(mono(RATE));
    voice.set_resampler(Resampler::BandLimited);
    voice.set_speed(2.0);
    voice.append(seconds_of(1, RATE));
    pump(&mut pull, 4_410);

    let heard = voice.heard(Duration::ZERO);

    assert!(
        heard.abs_diff(Duration::from_millis(200)) < Duration::from_micros(500),
        "the ear read {heard:?}, ahead of the 8,820 frames it has interpolated"
    );
}

#[test]
fn a_paused_voice_neither_advances_its_clock_nor_contributes() {
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(TestSource::new(vec![0.5; 4_410], 1, RATE));

    pump(&mut pull, 441);
    let before = voice.position();
    assert!(before > Duration::ZERO);

    voice.pause();
    let out = pump(&mut pull, 441);

    assert_eq!(voice.position(), before, "a paused voice's clock moved");
    assert!(out.iter().all(|s| *s == 0.0), "a paused voice put samples in the block");
}

/// Silence pulled as music through a stall would move the clock, and lyrics, the scrobble and the
/// resume point with it, past audio nobody heard.
#[test]
fn a_held_source_neither_advances_its_clock_nor_writes() {
    let ready = Arc::new(AtomicBool::new(true));
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(seconds_of(1, RATE).gated(Arc::clone(&ready)));
    pump(&mut pull, 441);
    let before = voice.position();

    ready.store(false, Ordering::Relaxed);
    let out = pump(&mut pull, 441);

    assert_eq!(voice.position(), before, "a held voice's clock moved");
    assert!(out.is_empty(), "a held voice wrote {} samples", out.len());
}

/// A hold costs time, not audio: a source left unpulled, rather than drained or handed over as if
/// it had run dry, carries on from where the stall caught it.
#[test]
fn a_held_source_resumes_on_the_sample_it_stopped_at() {
    let ready = Arc::new(AtomicBool::new(true));
    let (voice, mut pull) = pair(mono(RATE));
    let numbered = vec![0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0];
    voice.append(TestSource::new(numbered, 1, RATE).gated(Arc::clone(&ready)));
    pump(&mut pull, 4);
    ready.store(false, Ordering::Relaxed);
    pump(&mut pull, 4);
    ready.store(true, Ordering::Relaxed);

    let resumed = pump(&mut pull, 4);

    assert_eq!(bits(&resumed), bits(&[0.625, 0.75, 0.875, 1.0]));
}

/// The count is the monitor's only sight of a stall, so a ready source must leave it alone.
#[test]
fn each_step_a_source_is_held_is_counted() {
    let ready = Arc::new(AtomicBool::new(true));
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(seconds_of(1, RATE).gated(Arc::clone(&ready)));
    pump(&mut pull, 64);
    pump(&mut pull, 64);
    let while_ready = voice.held_steps();
    ready.store(false, Ordering::Relaxed);

    pump(&mut pull, 64);
    pump(&mut pull, 64);
    pump(&mut pull, 64);

    assert_eq!((while_ready, voice.held_steps()), (0, 3), "(two steps ready, three held)");
}

#[test]
fn volume_scales_what_reaches_the_block() {
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(TestSource::new(vec![0.5; 16], 1, RATE));
    voice.set_volume(0.5);

    let out = pump(&mut pull, 8);
    assert!(out.iter().all(|s| (*s - 0.25).abs() < 1e-6), "{out:?}");
}

/// `Decks::cut_to` clears both decks and then starts a source on one of them, so a clear that had
/// not landed by the time it returned would take the incoming source with it.
#[test]
fn clear_returns_only_once_the_callback_has_serviced_it() {
    let (voice, pull) = pair(mono(RATE));
    let _callback = Callback::start(pull);

    voice.append(seconds_of(1, RATE));
    voice.append(seconds_of(1, RATE));
    assert_eq!(voice.len(), 2);

    voice.clear();

    assert_eq!(voice.len(), 0, "clear returned while sources were still on the voice");
    assert_eq!(voice.position(), Duration::ZERO);
    assert!(voice.is_paused(), "clear pauses the voice");
}

#[test]
fn clearing_a_voice_with_nothing_on_it_does_not_wait_for_the_callback() {
    let (voice, _pull) = pair(mono(RATE));

    // No callback is running, so anything that waited would take the full service timeout.
    let started = std::time::Instant::now();
    voice.clear();
    assert!(started.elapsed() < Duration::from_millis(100));
}

/// A voice whose source ran out keeps reporting where that source ended, which is what the transport
/// wants until it advances. What it must not do is carry that reading into the next track: both
/// `Decks::cut_to` and `Decks::crossfade_to` clear before they append, and the clear is the only
/// thing standing between a drained voice and a position that reads as the previous track's end for
/// as long as it takes the callback to pick the append up.
#[test]
fn clearing_a_voice_that_drained_on_its_own_still_rewinds_the_clock() {
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(silence(64, RATE));

    pump(&mut pull, 256);
    assert!(voice.is_empty(), "the source never drained");
    assert!(voice.position() > Duration::ZERO, "a drained voice reports where its source ended");

    // Empty, so this takes the short circuit that never reaches the callback.
    voice.clear();

    assert_eq!(voice.position(), Duration::ZERO, "the clear left the drained source's position");
}

/// A resume mounts onto a *cleared* deck, so it is an `append` rather than a `replace` — and it
/// carries the same already-positioned source, so it owes the same anchor.
///
/// Without one the deck reports zero for audio minutes deep, the next position tick writes that
/// back over the restored position, and the save on exit persists it: the resume point walks to
/// the top of the track over a couple of launches. The `replace` above was anchored when the seek
/// moved off the audio thread and this path was left behind it.
#[test]
fn an_append_anchors_the_clock_where_the_caller_asked() {
    let (voice, mut pull) = pair(mono(RATE));

    let resume = Duration::from_secs(2);
    voice.append_at(seconds_of(4, RATE), resume);
    pump(&mut pull, 64);

    let got = voice.position();
    assert!(
        got.abs_diff(resume) < Duration::from_millis(50),
        "the voice read {got:?} after resuming at {resume:?}"
    );
}

/// The anchor belongs to the mount, not to the queue behind it: a staged source is a gapless
/// successor, which begins at its own top whenever the one ahead of it drains.
#[test]
fn an_anchor_does_not_follow_a_source_that_only_staged() {
    let (voice, mut pull) = pair(mono(RATE));

    voice.append(silence(1_000, RATE));
    voice.append_at(seconds_of(4, RATE), Duration::from_secs(2));

    pump(&mut pull, 1_200);
    let position = voice.position();
    assert!(
        position < Duration::from_millis(10),
        "the staged successor started at {position:?} rather than at its own beginning"
    );
}

/// A seek is a `replace`, so the clock has to come from the caller's target rather than from the
/// frames the incoming source has handed over, which at the swap is none.
#[test]
fn a_replace_anchors_the_clock_where_the_caller_asked() {
    let (voice, mut pull) = pair(mono(RATE));

    voice.append(seconds_of(4, RATE));
    pump(&mut pull, 64);

    let seek = Duration::from_secs(2);
    voice.replace(seconds_of(4, RATE), seek, voice.handovers());
    pump(&mut pull, 64);

    let got = voice.position();
    assert!(
        got.abs_diff(seek) < Duration::from_millis(50),
        "the voice read {got:?} after seeking to {seek:?}"
    );
}

/// The counterpart to the in-place seek's "nothing playing is nowhere to go". A deck that drained
/// while the seek was reading the file must not have that file mounted on it: the monitor is about
/// to advance past the track, and a source arriving here would restart it under that.
#[test]
fn replacing_on_an_empty_voice_mounts_nothing() {
    let (voice, mut pull) = pair(mono(RATE));

    voice.replace(seconds_of(4, RATE), Duration::from_secs(1), voice.handovers());
    pump(&mut pull, 64);

    assert!(voice.is_empty(), "a replace mounted a source on a voice with nothing playing");
    assert_eq!(voice.position(), Duration::ZERO, "the clock moved for a source never mounted");
}

/// A seek can land on a source that has just handed over its last frame, the block boundary only
/// having to fall one frame short of the end. That source is drained but not finished, so the voice
/// still counts it and the swap has to take it rather than read the deck as empty and refuse.
#[test]
fn a_seek_keeps_a_source_that_had_just_reached_its_end() {
    const FRAMES: usize = 4_410;

    let (voice, mut pull) = pair(mono(RATE));
    voice.append(TestSource::new(vec![0.5; FRAMES], 1, RATE));

    // One short of the whole source, which leaves the converter holding its last frame with nothing
    // behind it: drained, but not yet finished.
    assert_eq!(pump(&mut pull, FRAMES - 1).len(), FRAMES - 1);
    assert_eq!(voice.len(), 1, "the source must still be on the voice to be seekable");

    voice.replace(TestSource::new(vec![0.5; FRAMES], 1, RATE), Duration::ZERO, voice.handovers());

    assert_eq!(
        pump(&mut pull, 64).len(),
        64,
        "the voice stopped at the pre-seek end of the source"
    );
    assert!(!voice.is_empty(), "the seek's own source was dropped");
}

/// The window the ticket is for: a staged gapless successor takes the deck over inside the
/// callback, so a seek that read the deck before its file was opened comes back naming a source
/// that has already ended. Mounting it would restart the track the deck just left.
#[test]
fn a_replace_prepared_against_a_source_that_has_since_ended_mounts_nothing() {
    const FRAMES: usize = 512;

    let (voice, mut pull) = pair(mono(RATE));
    voice.append(TestSource::new(vec![0.25; FRAMES], 1, RATE));
    voice.stage(TestSource::new(vec![0.75; FRAMES], 1, RATE));

    // Mount the first source and stage the second, then read what a seek would have seen before
    // going off to open its file.
    assert_eq!(pump(&mut pull, 64).len(), 64);
    let handovers = voice.handovers();

    // Drain the rest of the first source, which hands the deck to the staged one.
    assert_eq!(pump(&mut pull, FRAMES - 64).len(), FRAMES - 64);
    assert_eq!(voice.len(), 1, "the staged source should have taken over");

    voice.replace(TestSource::new(vec![0.25; FRAMES], 1, RATE), Duration::ZERO, handovers);

    let after = pump(&mut pull, 64);
    assert!(
        after.iter().all(|s| (*s - 0.75).abs() < 1e-6),
        "the stale seek mounted the track the deck had already left"
    );
    assert_eq!(voice.len(), 1, "the refused source was not accounted for");
}

/// The other direction, which is what the ticket must not cost: a successor merely *staged* has
/// not taken the deck, so the seek still lands. Stamping the ticket on arrival rather than on
/// takeover would break every seek behind a gapless stage and leave the test above passing.
#[test]
fn a_replace_lands_while_a_successor_is_only_staged() {
    const FRAMES: usize = 512;

    let (voice, mut pull) = pair(mono(RATE));
    voice.append(TestSource::new(vec![0.25; FRAMES], 1, RATE));
    voice.stage(TestSource::new(vec![0.75; FRAMES], 1, RATE));

    assert_eq!(pump(&mut pull, 64).len(), 64);
    let handovers = voice.handovers();

    voice.replace(TestSource::new(vec![0.5; FRAMES], 1, RATE), Duration::ZERO, handovers);

    let after = pump(&mut pull, 64);
    assert!(
        after.iter().all(|s| (*s - 0.5).abs() < 1e-6),
        "the seek was refused behind a source that had only been staged"
    );
    assert_eq!(voice.len(), 2, "the staged successor should still be waiting behind the seek");
}

/// A seek sent right after a track start reads the ticket before the callback has taken the track.
/// Counted as a handover, that mount refused the seek, and a click on the bar just after a skip was
/// lost.
#[test]
fn a_seek_sent_behind_a_track_start_lands_on_that_track() {
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(seconds_of(4, RATE));
    let handovers = voice.handovers();

    let seek = Duration::from_secs(2);
    voice.replace(seconds_of(4, RATE), seek, handovers);
    pump(&mut pull, 64);

    let got = voice.position();
    assert!(
        got.abs_diff(seek) < Duration::from_millis(50),
        "the seek behind the track start was refused: the voice read {got:?}"
    );
}

/// The monitor stages outside `exec_lock`, so its successor can land on a voice that has already run
/// dry. Mounted there it is still the deck moving past the state, and a seek prepared before it must
/// not restart the track that ended.
#[test]
fn a_successor_staged_onto_a_drained_voice_is_a_handover() {
    const FRAMES: usize = 512;

    let (voice, mut pull) = pair(mono(RATE));
    voice.append(TestSource::new(vec![0.25; FRAMES], 1, RATE));
    pump(&mut pull, FRAMES * 2);
    assert!(voice.is_empty(), "the first source never drained");
    let handovers = voice.handovers();

    voice.stage(TestSource::new(vec![0.75; FRAMES], 1, RATE));
    voice.replace(TestSource::new(vec![0.25; FRAMES], 1, RATE), Duration::ZERO, handovers);

    let after = pump(&mut pull, 64);
    assert!(
        after.iter().all(|s| (*s - 0.75).abs() < 1e-6),
        "the seek restarted the track the deck had already left"
    );
}

/// A seek's swap re-anchors the clock only once the callback takes it, so until then the voice
/// reads where it was. A voice nothing was sent to has nothing outstanding.
#[test]
fn a_voice_is_unsettled_from_a_send_until_the_callback_takes_it() {
    let (voice, mut pull) = pair(mono(RATE));
    let fresh = voice.is_settled();
    voice.append(seconds_of(1, RATE));
    let sent = voice.is_settled();

    pump(&mut pull, 64);

    assert_eq!((fresh, sent, voice.is_settled()), (true, false, true), "(fresh, sent, taken)");
}

/// With every op already taken, the channel has room, so only the cap stands between one more
/// source and a staged queue reallocating on the callback.
#[test]
fn a_voice_holding_its_most_sources_refuses_the_next() {
    let (voice, mut pull) = pair(mono(RATE));
    for _ in 0..SOURCE_SLOTS {
        voice.append(seconds_of(1, RATE));
    }
    pump(&mut pull, 64);

    voice.append(seconds_of(1, RATE));
    pump(&mut pull, 64);

    assert_eq!(voice.len(), SOURCE_SLOTS);
}

/// Each seek retires the source it displaces, and only the next send collects it. One more seek
/// than the spent queue holds is where a send that skipped its drain trips `retire`'s assertion,
/// which in a release build is the callback freeing a source.
#[test]
fn a_run_of_seeks_never_leaves_the_callback_a_source_to_free() {
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(seconds_of(1, RATE));
    pump(&mut pull, 64);

    for _ in 0..=SOURCE_SLOTS {
        voice.replace(seconds_of(1, RATE), Duration::ZERO, voice.handovers());
        pump(&mut pull, 64);
    }

    assert_eq!(voice.len(), 1, "a seek left more than its own source on the voice");
}

/// The converter is built against the source's own shape, so a second source at a different rate
/// gets its own rather than inheriting whatever the first one negotiated. This is the fault
/// `crates/tunebirch/tests/stream_rate.rs` covers end to end, asked at the level it now lives at.
#[test]
fn a_second_source_is_converted_from_its_own_rate() {
    let device = mono(48_000);
    let (voice, mut pull) = pair(device);

    voice.append(TestSource::new(vec![0.5; 12], 1, 24_000));
    voice.append(TestSource::new(vec![0.25; 12], 1, 48_000));

    // The first is upsampled 2:1 and the second passes through, so together they are 24 + 12.
    let out = pump(&mut pull, 64);
    let voiced = out.iter().filter(|s| **s != 0.0).count();
    assert_eq!(voiced, 36, "each source must be converted from the rate it reports");
}

/// A gapless seam at another rate is converted as one stream: the successor takes the converter
/// over, window, fraction and weights. Restarting the kernel at the seam would leave half its width
/// of silence either side, a tick on every continuous album the device can't play at its own rate.
/// A whole-number step is a row of its own, being the one that keeps its weights frame to frame.
/// Linear carries only its one frame of lookahead across, and has to land as exactly.
#[test]
fn a_gapless_seam_at_another_rate_renders_exactly_like_the_unsplit_source() {
    const SEAM: usize = 1_001;
    let device = mono(48_000);
    for resampler in [Resampler::Linear, Resampler::BandLimited] {
        for (rate, rate_hz) in [(RATE, 44_100.0), (96_000, 96_000.0)] {
            let mut tone = vec![0.0; 4_410];
            fill_sine(&mut tone, 1_000.0, rate_hz, 0.5);
            let (unsplit, mut unsplit_pull) = pair(device);
            unsplit.set_resampler(resampler);
            unsplit.append(TestSource::new(tone.clone(), 1, rate));
            let (split, mut split_pull) = pair(device);
            split.set_resampler(resampler);
            split.append(TestSource::new(tone[..SEAM].to_vec(), 1, rate));
            split.append(TestSource::new(tone[SEAM..].to_vec(), 1, rate));

            let whole = pump(&mut unsplit_pull, 8_192);
            let seamed = pump(&mut split_pull, 8_192);

            assert_eq!(bits(&seamed), bits(&whole), "{resampler:?} from {rate} Hz");
        }
    }
}

/// Bass in the left ear alone, which the shelf and the band below boost and the crossfeed carries
/// across.
fn bass_on_the_left(frames: usize) -> Vec<f32> {
    let mut left = vec![0.0; frames];
    fill_sine(&mut left, 100.0, 44_100.0, 0.25);
    left.into_iter().flat_map(|sample| [sample, 0.0]).collect()
}

const BASS_SHELF: ParametricFilter =
    ParametricFilter { kind: FilterKind::LowShelf, freq_hz: 105.0, gain_db: 12.0, q: 0.7 };

/// 125 Hz, the band nearest the tone.
const BASS_BAND: usize = 2;

fn correcting() -> Result<DspControls, Box<dyn std::error::Error>> {
    let mut correction = FilterSetWriter::default();
    correction.publish(&FilterSet::try_from(vec![BASS_SHELF])?, Levelling::Automatic);
    Ok(DspControls { correction: correction.shared(), ..DspControls::default() })
}

fn equalizing() -> DspControls {
    let mut boosted = TenBandCurve::flat();
    boosted.set_band(BASS_BAND, 12.0);
    let mut bands = FilterSetWriter::default();
    bands.publish(&boosted.filters(), Levelling::Preamp);
    DspControls { eq: EqShared::new(true, bands.shared()), ..DspControls::default() }
}

fn crossfeeding() -> DspControls {
    let crossfeed = CrossfeedShared::new();
    crossfeed.set(CrossfeedSetting { enabled: true, ..CrossfeedSetting::default() });
    DspControls { crossfeed, ..DspControls::default() }
}

/// What the tracks one deck plays share.
struct Deck {
    fade: Arc<FadeShared>,
    viz: Arc<VisualizerShared>,
}

impl Deck {
    fn new() -> Self {
        Self { fade: FadeShared::idle(), viz: VisualizerShared::new(false) }
    }

    /// A track as the engine builds it, the visualizer's tap over the effects.
    fn track(
        &self,
        samples: Vec<f32>,
        controls: &DspControls,
    ) -> VisualizerTap<EqSource<TestSource>> {
        let effects = EqSource::new(
            TestSource::new(samples, 2, RATE),
            controls.clone(),
            TrackReplayGain::default(),
            Arc::clone(&self.fade),
        );
        VisualizerTap::new(effects, &self.viz, 0)
    }
}

/// The effects carry across a gapless seam as the converter does: restarted from rest, a boost
/// thumps at the seam. Each wrapper between the voice and the effects has to hand their state on,
/// so the sources are the ones the engine builds.
#[test]
fn a_gapless_seam_through_the_effects_renders_exactly_like_the_unsplit_source()
-> Result<(), Box<dyn std::error::Error>> {
    /// On a frame boundary, as a track ends.
    const SEAM: usize = 2 * 1_001;
    let device = shape(2, RATE);
    let music = bass_on_the_left(4_410);
    let cases = [
        ("the correction", correcting()?),
        ("the bands", equalizing()),
        ("the crossfeed", crossfeeding()),
    ];
    for (what, controls) in cases {
        let (unsplit, mut unsplit_pull) = pair(device);
        unsplit.append(Deck::new().track(music.clone(), &controls));
        let (split, mut split_pull) = pair(device);
        let deck = Deck::new();
        split.append(deck.track(music[..SEAM].to_vec(), &controls));
        split.append(deck.track(music[SEAM..].to_vec(), &controls));

        let whole = pump(&mut unsplit_pull, 16_384);
        let seamed = pump(&mut split_pull, 16_384);

        assert_eq!(bits(&seamed), bits(&whole), "{what}");
    }
    Ok(())
}

/// A pick reaches the source already playing, from the next block, with nothing re-mounted. A tone
/// at the source's Nyquist shows which converter ran: at a step of two, linear hands over every
/// other sample at full level, where the kernel stops it.
#[test]
fn a_resampler_pick_reaches_the_source_already_playing() {
    /// Output frames after the pick left out of the reading.
    const SETTLE: usize = 256;
    let (voice, mut pull) = pair(mono(48_000));
    voice.append(TestSource::new([0.5, -0.5].repeat(12_000), 1, 96_000));
    let before = pump(&mut pull, 4_000);
    assert_eq!(bits(&before), bits(&[0.5; 4_000]), "linear, before the pick");

    voice.set_resampler(Resampler::BandLimited);
    let after = pump(&mut pull, 4_000);

    let loudest = after[SETTLE..].iter().fold(0.0_f32, |loudest, s| loudest.max(s.abs()));
    assert!(loudest < 1e-3, "the tone came through at {loudest} after a band-limited pick");
}

/// A source's own `sample_rate` is what the clock divides by, so it has to follow the source rather
/// than the device — otherwise a 24 kHz station reads back at half its elapsed time.
#[test]
fn the_clock_follows_the_source_rate_not_the_device_rate() {
    let (voice, mut pull) = pair(mono(48_000));
    voice.append(silence(24_000, 24_000));

    pump(&mut pull, 48_000);
    let got = voice.position();
    assert!(
        got.abs_diff(Duration::from_secs(1)) < Duration::from_millis(10),
        "a one-second 24 kHz source read back as {got:?}"
    );
}

/// What the device still holds when the ear is read, in the device's own time.
const LEAD: Duration = Duration::from_millis(100);

/// Past its anchor, the ear is the device's lead behind what the voice has pulled.
#[test]
fn the_ear_trails_the_pulled_clock_by_the_lead() {
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(seconds_of(4, RATE));
    pump(&mut pull, 44_100);

    let heard = voice.heard(LEAD);

    assert!(heard.abs_diff(Duration::from_millis(900)) < Duration::from_millis(1), "{heard:?}");
}

/// A resumed track is still pouring its first blocks into the device, which is playing out the
/// silence before it. The ear reads the point it started at until the clock is a lead past it.
#[test]
fn the_ear_never_reads_before_where_the_voice_started() {
    let (voice, mut pull) = pair(mono(RATE));
    let resume = Duration::from_secs(2);
    voice.append_at(seconds_of(4, RATE), resume);
    pump(&mut pull, 441);

    let heard = voice.heard(LEAD);

    assert!(heard.abs_diff(resume) < Duration::from_millis(1), "{heard:?}");
}

/// The lead is device time, and at another speed the device plays media faster or slower than
/// that, so the ear trails by the lead scaled into the source's time.
#[test]
fn the_lead_is_scaled_into_the_sources_time_by_the_speed() {
    let rows = [
        (0.5, Duration::from_millis(450)),
        (1.0, Duration::from_millis(900)),
        (2.0, Duration::from_millis(1_800)),
    ];
    for (speed, expected) in rows {
        let (voice, mut pull) = pair(mono(RATE));
        voice.append(seconds_of(4, RATE));
        voice.set_speed(speed);
        pump(&mut pull, 44_100);

        let heard = voice.heard(LEAD);

        assert!(
            heard.abs_diff(expected) < Duration::from_millis(2),
            "at speed {speed} the ear read {heard:?}"
        );
    }
}

/// Through a pause the device played out everything it held, so the ear caught up with the clock.
/// A resume starts the lead over from there rather than jumping the ear back by it.
#[test]
fn a_resume_re_anchors_the_ear_where_the_pause_left_the_clock() {
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(seconds_of(4, RATE));
    pump(&mut pull, 44_100);
    voice.pause();

    voice.play();
    let heard = voice.heard(LEAD);

    assert!(heard.abs_diff(Duration::from_secs(1)) < Duration::from_millis(1), "{heard:?}");
}

/// A `play` over a voice that never paused is not a resume: the device still holds its lead, so the
/// ear stays that far behind.
#[test]
fn a_play_over_a_voice_already_playing_keeps_its_anchor() {
    let (voice, mut pull) = pair(mono(RATE));
    voice.append(seconds_of(4, RATE));
    pump(&mut pull, 44_100);

    voice.play();
    let heard = voice.heard(LEAD);

    assert!(heard.abs_diff(Duration::from_millis(900)) < Duration::from_millis(1), "{heard:?}");
}

/// Both halves cross a thread boundary at boot — the pull into the output callback, the voice into
/// whichever task drives the transport — so losing `Send` on either is a compile error here rather
/// than at the one call site that moves them.
const _: fn() = || {
    fn check<T: Send>() {}
    check::<Voice>();
    check::<VoicePull>();
};
