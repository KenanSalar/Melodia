//! Tests for the file decoder.
//!
//! The fixtures pin the 0.6 feature list as much as the decoder: drop `aac`, `mkv`, `caf`, `aiff`,
//! `pcm` or `adpcm` from the manifest and the matching case goes red rather than the format quietly
//! scanning, listing, and then refusing to play.

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use tempfile::TempDir;

use super::{FileDecoder, probe_duration};
use crate::player::source::aac_trim;
use crate::player::source::audio::{AudioSource, SourceFormat};
use crate::player::source::tests::helpers::{asset, frame_indexed_wav, is_frame};
use tunebirch_core::entities::cue::{CueFrames, CueSpan};
use tunebirch_core::entities::track::TrackAudio;
use tunebirch_core::error::AppError;

/// The function exists for the containers lofty can't identify, so those are the cases worth
/// pinning: without this answer their rows reach the library reading 0:00.
#[test]
fn probe_duration_reads_the_containers_lofty_cannot() {
    for fixture in ["silence.mka", "silence.caf"] {
        let probed = probe_duration(&asset(fixture));
        assert_eq!(probed.map(|d| d.as_secs()), Some(1), "{fixture}");
    }
}

/// Two files that demux and then need a codec registered separately from their container:
/// AIFF-C's A-law, which the common chunk resolves and `symphonia-pcm` decodes, and the MS ADPCM
/// `symphonia-adpcm` exists for. Losing either leaves a file that scans, lists, and then refuses
/// to play, which nothing reading tags would notice.
#[test]
fn probe_duration_decodes_past_the_container_to_the_codec() {
    for fixture in ["silence.aifc", "silence-adpcm.wav"] {
        let probed = probe_duration(&asset(fixture));
        assert_eq!(probed.map(|d| d.as_secs()), Some(1), "{fixture}");
    }
}

#[test]
fn probe_duration_is_none_when_nothing_decodes() -> Result<(), AppError> {
    let tmp = tempfile::TempDir::new()?;
    let junk = tmp.path().join("not-audio.mka");
    std::fs::write(&junk, b"not valid audio")?;
    assert_eq!(probe_duration(&junk), None);
    Ok(())
}

/// Every extension the scanner offers has to reach a decoder, and a fixture that opens is the only
/// thing that says so.
///
/// Walked rather than listed, because a list cannot see the entry that is missing from it: an
/// extension added to `AUDIO_EXTENSIONS` with no fixture beside it fails here, rather than shipping
/// as a format the library offers and nothing plays. `aac` is why — raw ADTS is the case the whole
/// move to 0.6 was for, and it went untested under a hand-written list.
#[test]
fn every_scanned_extension_reaches_a_decoder() -> Result<(), AppError> {
    for extension in tunebirch_core::utils::audio_ext::AUDIO_EXTENSIONS {
        let decoder = FileDecoder::open(&asset(&format!("silence.{extension}")))?;
        assert!(decoder.sample_rate().get() > 0, "{extension}");
        assert!(decoder.channels().get() > 0, "{extension}");
    }
    Ok(())
}

/// The signal path grades a source on this answer, so each partition is pinned against a real
/// decoder: integer widths either side of what `f32` carries, and a lossy codec's float.
///
/// The 24-bit FLAC is the case the narrowing exists for. Symphonia hands it over in 32-bit
/// samples, and read at that width it would be reported as losing bits it does not have.
#[test]
fn a_decoder_reports_the_format_it_decoded_to() -> Result<(), AppError> {
    let cases = [
        ("silence.wav", SourceFormat { bits: 16, float: false, lossy: false }, true),
        ("silence.flac", SourceFormat { bits: 16, float: false, lossy: false }, true),
        ("silence-24bit.flac", SourceFormat { bits: 24, float: false, lossy: false }, true),
        ("silence-32bit.wav", SourceFormat { bits: 32, float: false, lossy: false }, false),
        ("silence.ogg", SourceFormat { lossy: true, ..SourceFormat::F32 }, true),
        ("silence.mp3", SourceFormat { lossy: true, ..SourceFormat::F32 }, true),
    ];
    for (fixture, expected, fits) in cases {
        let format = FileDecoder::open(&asset(fixture))?.format();
        assert_eq!(format, expected, "{fixture}");
        assert_eq!(format.fits_sample(), fits, "{fixture}");
    }
    Ok(())
}

/// `AudioSource::try_seek` saturates wherever a length is known, and the caller asks past the end
/// routinely: the position it seeks to comes off the tags, which overshoot the decoded length by a
/// few frames often enough. Unclamped the demuxer answers out of range or parks at the end, and a
/// deck draining reads to the monitor as the track finishing — the queue jumps, from a drag of the
/// slider to its own right edge.
///
/// Two assertions because the formats fail differently: some answer out of range, and the rest
/// return `Ok` having landed with nothing left to play. A WAV is the second kind, so the seek
/// succeeding is exactly what a length check alone would have believed.
#[test]
fn a_seek_past_the_end_saturates_rather_than_failing() -> Result<(), AppError> {
    for fixture in ["silence.wav", "silence.mp3", "silence.m4a", "silence.ogg", "silence.flac"] {
        let mut decoder = FileDecoder::open(&asset(fixture))?;
        let Some(length) = decoder.total_duration() else {
            return Err(AppError::player_msg(format!("{fixture} states no length to clamp to")));
        };

        let seeked = decoder.try_seek(length * 4);
        assert!(seeked.is_ok(), "{fixture}: a seek past the end must saturate: {seeked:?}");
        assert!(decoder.next().is_some(), "{fixture}: and must leave audio behind it");
    }
    Ok(())
}

/// A seek lands on a packet boundary, so the trim is what makes the position asked for the
/// position played. Without it the head of the packet replays, which is up to a packet of audio
/// the listener already heard.
#[test]
fn a_seek_lands_on_the_frame_it_asked_for() -> Result<(), AppError> {
    const SEEK_MS: u64 = 500;

    let mut decoder = FileDecoder::open(&asset("silence.wav"))?;
    let rate = u64::from(decoder.sample_rate().get());
    let channels = u64::from(decoder.channels().get());

    // Pull one sample so the first packet is the one being stepped past, then seek into the
    // middle of a packet rather than onto its edge.
    assert!(decoder.next().is_some());
    let seek = std::time::Duration::from_millis(SEEK_MS);
    decoder.try_seek(seek).map_err(|e| AppError::player("the seek", e))?;

    // What remains has to be the tail of the file from the target onwards, to within the frame
    // the trim rounds to.
    let remaining = u64::try_from(decoder.count()).unwrap_or(u64::MAX) / channels;
    let expected = rate - rate * SEEK_MS / 1000;
    let drift = remaining.abs_diff(expected);
    assert!(drift <= 1, "{remaining} frames left, expected about {expected}");
    Ok(())
}

/// The seek puts the puller back on the channel it was part way through, and nothing downstream
/// re-syncs, so getting this wrong swaps the stereo image for the rest of the track.
///
/// Driven by hand because the deck's converter cannot be the caller that reaches it — it takes
/// whole frames and seeks between them. `stereo-dc.wav` carries a different constant per channel,
/// which is the only way to tell which one a sample came from; every other fixture is mono, where
/// the fault is invisible.
#[test]
fn a_seek_resumes_on_the_channel_it_was_part_way_through() -> Result<(), AppError> {
    const LEFT: f32 = 0.5;
    const RIGHT: f32 = 0.25;

    let mut decoder = FileDecoder::open(&asset("stereo-dc.wav"))?;

    // One sample leaves the puller owed channel 1.
    let Some(first) = decoder.next() else {
        return Err(AppError::player_msg("the fixture decoded nothing"));
    };
    assert!((first - LEFT).abs() < 1e-3, "the fixture opened on {first}, not its left channel");
    decoder
        .try_seek(std::time::Duration::from_millis(500))
        .map_err(|e| AppError::player("the seek", e))?;

    let Some(resumed) = decoder.next() else {
        return Err(AppError::player_msg("the seek left nothing to play"));
    };
    assert!(
        (resumed - RIGHT).abs() < 1e-3,
        "resumed on {resumed}, which is the left channel where the right was due"
    );
    Ok(())
}

/// The frames a source hands over, and the length it reports for them.
fn decoded(fixture: &Path) -> Result<(u64, Option<Duration>), AppError> {
    let decoder = FileDecoder::open(fixture)?;
    let channels = u64::from(decoder.channels().get());
    let total = decoder.total_duration();
    let frames = u64::try_from(decoder.count()).unwrap_or(u64::MAX) / channels;
    Ok((frames, total))
}

/// The point of the feature, counted rather than listened to.
///
/// The fixtures are a second of silence each and their edit lists state 1024 frames of priming
/// over 45 packets of 1024, so an untrimmed decode hands over 46080 frames and reads 1.023 s long.
/// A container's own answer is 44100, which is also what lofty reports for the same file, so the
/// number to check is the one the rest of the app already believes.
#[test]
fn an_aac_file_hands_over_what_its_container_says_it_holds() -> Result<(), AppError> {
    for fixture in ["silence.m4a", "silence.m4b", "silence-cover.m4a"] {
        let (frames, total) = decoded(&asset(fixture))?;
        assert_eq!(frames, 44_100, "{fixture}");
        assert_eq!(total, Some(Duration::from_secs(1)), "{fixture}");
    }
    Ok(())
}

/// Raw ADTS has nowhere to state a priming, so the one AAC case with no container answer must come
/// through untouched rather than be trimmed by whatever a neighbouring file said.
#[test]
fn a_raw_adts_stream_is_left_exactly_as_it_decodes() -> Result<(), AppError> {
    let (frames, _) = decoded(&asset("silence.aac"))?;
    assert_eq!(frames, 46_080);
    Ok(())
}

/// The box walk runs on every file opened, so a format it cannot read must decode to what it
/// always did. These two carry their own gapless answers — LAME headers, and nothing to trim —
/// and neither is this module's to touch.
#[test]
fn a_file_that_is_not_aac_decodes_to_what_it_always_did() -> Result<(), AppError> {
    for fixture in ["silence.mp3", "silence.flac", "silence.wav", "silence.ogg"] {
        let (frames, _) = decoded(&asset(fixture))?;
        assert_eq!(frames, 44_100, "{fixture}");
    }
    Ok(())
}

/// The half no fixture states, built here rather than committed: no encoder to hand writes
/// `iTunSMPB`, and the tag is the one iTunes, qaac and Apple Music put it in.
///
/// The numbers are deliberately not the edit list's, so this pins the precedence as well as the
/// parse: the same file states 1024 of priming over 44100 playable underneath, and the tag has to
/// win both.
#[test]
fn itunsmpb_is_read_off_the_file_and_beats_the_edit_list_under_it() -> Result<(), AppError> {
    // Priming 0x840 (2112), a remainder, and 0x9C40 (40000) samples of audio.
    const SMPB: &str = " 00000000 00000840 00000100 0000000000009C40 00000000 00000000 \
                        00000000 00000000 00000000 00000000 00000000 00000000";

    let tmp = tempfile::TempDir::new()?;
    let tagged = tmp.path().join("smpb.m4a");
    write_smpb(&tagged, SMPB)?;

    // The tag write rewrites `moov`, and a copy that came back without its edit list would leave
    // nothing here for the tag to have precedence over.
    let edits = aac_trim::edit_lists(&mut File::open(&tagged)?);
    let [edit] = edits.as_slice() else {
        return Err(AppError::player_msg("the tag write dropped the edit list"));
    };
    assert_eq!(edit.delay, 1024);

    let (frames, _) = decoded(&tagged)?;
    assert_eq!(frames, 40_000, "the tag's own sample count did not win");
    Ok(())
}

/// The count alone cannot see the priming: a tail cap of 44100 frames yields 44100 either way, and
/// the fixtures are silence, so nothing in their content says where the audio starts. An
/// `iTunSMPB` overstating the length removes the cap, leaving the source to run to its own end,
/// and what it hands over is then exactly the packets minus the priming.
///
/// It pins the overstatement too, which is a container's claim rather than a fact: 45 packets hold
/// 46080 frames however many the tag asks for.
#[test]
fn the_priming_is_dropped_even_when_nothing_bounds_the_tail() -> Result<(), AppError> {
    // Priming 0x840 (2112), against a count far past what the file holds.
    const OVERSTATED: &str = " 00000000 00000840 00000000 00000000000F4240";

    let tmp = tempfile::TempDir::new()?;
    let tagged = tmp.path().join("overstated.m4a");
    write_smpb(&tagged, OVERSTATED)?;

    let (frames, _) = decoded(&tagged)?;
    assert_eq!(frames, 46_080 - 2112, "the priming was not dropped");
    Ok(())
}

/// The tail is recounted against where the seek landed rather than carried over from the open, so
/// what is left is half of the *playable* second and not half of the 1.023 s the packets hold.
#[test]
fn a_seek_recounts_the_playable_tail_from_where_it_landed() -> Result<(), AppError> {
    const SEEK_MS: u64 = 500;

    let mut decoder = FileDecoder::open(&asset("silence.m4a"))?;
    let rate = u64::from(decoder.sample_rate().get());
    let frames = frames_left_after_seeking(&mut decoder, SEEK_MS)?;

    let expected = rate - rate * SEEK_MS / 1000;
    assert!(
        frames.abs_diff(expected) <= 1,
        "{frames} frames left after seeking to {SEEK_MS}ms, expected about {expected}"
    );
    Ok(())
}

/// A seek is expressed on the trimmed timeline while the demuxer still counts from the priming, so
/// the head has to be added back on the way in. Without it every seek into a trimmed file lands
/// early by the priming, which is inaudible on one track and cumulative across a queue.
///
/// Read through an overstated `iTunSMPB` because the test above cannot see this: its tail cap is a
/// function of the position asked for, so it holds the count at the same number wherever the
/// demuxer actually put the reader. With the cap past the end of the file, what is left to decode
/// is the answer.
#[test]
fn a_seek_into_a_trimmed_file_steps_over_the_priming() -> Result<(), AppError> {
    // Priming 0x840 (2112), against a count far past what the file holds.
    const OVERSTATED: &str = " 00000000 00000840 00000000 00000000000F4240";
    const SEEK_MS: u64 = 500;

    let tmp = tempfile::TempDir::new()?;
    let tagged = tmp.path().join("seek.m4a");
    write_smpb(&tagged, OVERSTATED)?;

    let mut decoder = FileDecoder::open(&tagged)?;
    let rate = u64::from(decoder.sample_rate().get());
    let frames = frames_left_after_seeking(&mut decoder, SEEK_MS)?;

    // The 45 packets the file holds, less half a second and the priming ahead of it.
    let expected = 46_080 - (rate * SEEK_MS / 1000 + 2112);
    assert!(
        frames.abs_diff(expected) <= 1,
        "{frames} frames left after seeking to {SEEK_MS}ms, expected about {expected}"
    );
    Ok(())
}

/// Frames the source still hands over once it has been seeked to `seek_ms`.
fn frames_left_after_seeking(decoder: &mut FileDecoder, seek_ms: u64) -> Result<u64, AppError> {
    let channels = u64::from(decoder.channels().get());
    decoder
        .try_seek(Duration::from_millis(seek_ms))
        .map_err(|e| AppError::player("the seek", e))?;
    Ok(u64::try_from(decoder.by_ref().count()).unwrap_or(u64::MAX) / channels)
}

/// A copy of the AAC fixture carrying `value` as its `iTunSMPB`.
///
/// Written rather than committed because no encoder to hand produces one: ffmpeg writes an edit
/// list instead, and the tag is what iTunes, qaac and Apple Music put the same numbers in.
fn write_smpb(path: &Path, value: &str) -> Result<(), AppError> {
    use lofty::config::WriteOptions;
    use lofty::mp4::{Atom, AtomData, AtomIdent, Ilst};
    use lofty::prelude::TagExt;

    std::fs::copy(asset("silence.m4a"), path)?;

    let mut ilst = Ilst::new();
    ilst.insert(Atom::new(
        AtomIdent::Freeform { mean: "com.apple.iTunes".into(), name: "iTunSMPB".into() },
        AtomData::UTF8(value.to_owned()),
    ));
    ilst.save_to_path(path, WriteOptions::default())
        .map_err(|e| AppError::player("could not write iTunSMPB", e))
}

/// 30,000 frames at 48 kHz, 46.875 cue frames: every index fits a 16-bit sample.
const INDEXED_FRAMES: i16 = 30_000;

/// A cue track of a frame-indexed image from `start` to `end`, in cue frames of 640 samples.
fn indexed_track(tmp: &TempDir, start: u32, end: Option<u32>) -> Result<TrackAudio, AppError> {
    let path = tmp.path().join("image.wav");
    frame_indexed_wav(&path, INDEXED_FRAMES)?;
    let frames = |count: u32| CueFrames::try_from(i64::from(count));
    let span = frames(start)
        .and_then(|start| CueSpan::new(start, end.map(frames).transpose()?))
        .map_err(|e| AppError::player("the test's cue span", e))?;
    Ok(TrackAudio { path: path.to_string_lossy().into_owned(), span: Some(span) })
}

fn played(audio: &TrackAudio) -> Result<Vec<f32>, AppError> {
    Ok(FileDecoder::open_track(audio)?.collect())
}

/// The sheet's boundaries land on samples 9,600 and 19,200, and the last sample played is the one
/// before the end.
#[test]
fn a_cue_track_plays_from_its_first_sample_to_its_last() -> Result<(), AppError> {
    let tmp = TempDir::new()?;

    let samples = played(&indexed_track(&tmp, 15, Some(30))?)?;

    let shape = (samples.len(), is_frame(samples.first(), 9_600), is_frame(samples.last(), 19_199));
    assert_eq!(shape, (9_600, true, true), "{:?}..{:?}", samples.first(), samples.last());
    Ok(())
}

#[test]
fn the_last_cue_track_plays_to_the_end_of_its_file() -> Result<(), AppError> {
    let tmp = TempDir::new()?;

    let samples = played(&indexed_track(&tmp, 15, None)?)?;

    let shape = (samples.len(), is_frame(samples.first(), 9_600), is_frame(samples.last(), 29_999));
    assert_eq!(shape, (20_400, true, true), "{:?}..{:?}", samples.first(), samples.last());
    Ok(())
}

#[test]
fn a_cue_track_states_its_own_length() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let rows = [(Some(30), 200), (None, 425)];
    for (end, millis) in rows {
        let decoder = FileDecoder::open_track(&indexed_track(&tmp, 15, end)?)?;
        assert_eq!(decoder.total_duration(), Some(Duration::from_millis(millis)), "to {end:?}");
    }
    Ok(())
}

#[test]
fn a_seek_counts_from_the_cue_track_s_first_sample() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let mut decoder = FileDecoder::open_track(&indexed_track(&tmp, 15, Some(30))?)?;

    decoder.try_seek(Duration::from_millis(50)).map_err(|e| AppError::player("seek", e))?;

    assert!(is_frame(decoder.next().as_ref(), 12_000));
    Ok(())
}

#[test]
fn a_seek_past_a_cue_track_s_end_stops_short_of_it() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let mut decoder = FileDecoder::open_track(&indexed_track(&tmp, 15, Some(30))?)?;

    decoder.try_seek(Duration::from_secs(10)).map_err(|e| AppError::player("seek", e))?;

    let rest: Vec<f32> = decoder.collect();
    assert_eq!((rest.len(), is_frame(rest.first(), 14_400)), (4_800, true));
    Ok(())
}

#[test]
fn a_decoder_has_played_its_span_out_only_on_a_counted_end() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let rows = [(Some(30), true), (None, false)];
    for (end, played_out) in rows {
        let mut decoder = FileDecoder::open_track(&indexed_track(&tmp, 15, end)?)?;
        decoder.by_ref().for_each(drop);
        assert_eq!(decoder.played_span_out(), played_out, "to {end:?}");
    }
    Ok(())
}

/// The window a container's trailing padding is held back in.
///
/// A count is what [`super::super::Trim::playable`] ends on, and a padding cannot use one: a
/// container states its own length far more coarsely than a frame, so ending on a count would
/// leave part of the padding in. Delaying every sample by exactly the padding's width instead
/// means whatever is still inside when the decoder runs out is what gets dropped.
mod tail_window {
    use super::super::TailWindow;
    use tunebirch_core::error::AppError;

    /// A window of the stated width, or an error rather than a skipped body: a constructor that
    /// regressed to answering `None` would leave the two tests below passing on nothing.
    fn window_of(width: u64) -> Result<TailWindow, AppError> {
        TailWindow::new(width)
            .ok_or_else(|| AppError::player_msg(format!("no window {width} samples wide")))
    }

    /// `None` rather than an empty window, which is what makes an armed [`super::super::End::Held`]
    /// carrying nothing unrepresentable rather than merely unused.
    #[test]
    fn a_window_of_no_width_is_no_window() {
        assert!(TailWindow::new(0).is_none());
        assert!(TailWindow::new(1).is_some());
    }

    /// Nothing comes out until the window is full, and from then on each push hands back the sample
    /// that arrived exactly `width` pushes before it.
    #[test]
    fn a_window_hands_back_the_sample_that_arrived_a_width_ago() -> Result<(), AppError> {
        let mut window = window_of(3)?;

        let handed: Vec<Option<f32>> =
            [1.0, 2.0, 3.0, 4.0, 5.0, 6.0].into_iter().map(|s| window.push(s)).collect();

        assert_eq!(handed, vec![None, None, None, Some(1.0), Some(2.0), Some(3.0)]);
        Ok(())
    }

    /// The whole point: once the decoder stops, exactly `width` samples are still inside and are
    /// never handed over, whatever the container said its own length was.
    #[test]
    fn a_window_holds_exactly_its_width_back_when_the_decoder_runs_out() -> Result<(), AppError> {
        let mut window = window_of(4)?;

        let handed = (0u8..10).map(f32::from).filter_map(|s| window.push(s)).count();

        assert_eq!(handed, 6, "four of the ten samples are the padding and must stay inside");
        Ok(())
    }
}
