//! Where the music starts and ends, over stereo fixtures built of stretches at set levels. Each
//! stretch is a square wave of ±A, whose mean square is A², so its level reads straight against a
//! floor.

use std::time::Duration;

use tempfile::TempDir;

use super::{Floor, music_end, music_start};
use crate::loudness::Stopped;
use crate::player::source::tests::helpers::pcm_wav;
use tunebirch_core::entities::cue::{CueFrames, CueSpan};
use tunebirch_core::entities::track::TrackAudio;
use tunebirch_core::error::AppError;

/// Low enough that a 40 s fixture writes and decodes at once, and a whole number of frames a block.
const RATE: u32 = 8_000;

/// Far above every floor under test.
const MUSIC_DB: f64 = -20.0;

/// Under the absolute floor, so a stretch of it is silence that isn't zero.
const HISS_DB: f64 = -70.0;

/// Over the absolute floor by less than the 3 dB averaging one channel with a silent one takes off.
const NEAR_FLOOR_DB: f64 = -53.0;

#[derive(Clone, Copy)]
enum Channels {
    Both,
    Opposed,
    LeftAlone,
}

#[derive(Clone, Copy)]
struct Stretch {
    level_db: f64,
    ms: u64,
    channels: Channels,
}

fn music(ms: u64) -> Stretch {
    Stretch { level_db: MUSIC_DB, ms, channels: Channels::Both }
}

fn hiss(ms: u64) -> Stretch {
    at(HISS_DB, ms)
}

fn at(level_db: f64, ms: u64) -> Stretch {
    Stretch { level_db, ms, channels: Channels::Both }
}

fn fixture(dir: &TempDir, name: &str, stretches: &[Stretch]) -> Result<TrackAudio, AppError> {
    let mut samples = Vec::new();
    for stretch in stretches {
        let amplitude = sixteen_bit(10_f64.powf(stretch.level_db / 20.0));
        for frame in 0..stretch.ms * u64::from(RATE) / 1_000 {
            let sample = if frame % 2 == 0 { amplitude } else { -amplitude };
            let pair = match stretch.channels {
                Channels::Both => [sample, sample],
                Channels::Opposed => [sample, -sample],
                Channels::LeftAlone => [sample, 0],
            };
            samples.extend(pair);
        }
    }
    let path = dir.path().join(name);
    pcm_wav(&path, 2, RATE, &samples)?;
    Ok(TrackAudio { path: path.to_string_lossy().into_owned(), span: None })
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "every level under test sits inside full scale"
)]
fn sixteen_bit(amplitude: f64) -> i16 {
    (amplitude * f64::from(i16::MAX)).round() as i16
}

/// The cue span from `start` to `end`, in seconds.
fn span(start: u32, end: Option<u32>) -> Result<CueSpan, AppError> {
    let frames = |seconds: u32| CueFrames::try_from(75 * i64::from(seconds));
    frames(start)
        .and_then(|start| CueSpan::new(start, end.map(frames).transpose()?))
        .map_err(|e| AppError::player("the test's cue span", e))
}

fn untagged() -> Floor {
    Floor::for_track(None)
}

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

#[test]
fn a_tail_counts_as_silence_from_half_a_second() -> Result<(), AppError> {
    let dir = TempDir::new()?;
    let rows = [
        ("no tail", 3_000, 0, None),
        ("a step short of the minimum", 3_000, 499, None),
        ("the minimum", 3_000, 500, Some(ms(3_000))),
        ("a step past it", 3_000, 501, Some(ms(3_000))),
        ("music a millisecond into the next block", 3_001, 999, Some(ms(3_100))),
    ];
    for (what, music_ms, tail_ms, expected) in rows {
        let track = fixture(&dir, what, &[music(music_ms), hiss(tail_ms)])?;

        assert_eq!(music_end(&track, untagged(), || false), Ok(expected), "{what}");
    }
    Ok(())
}

#[test]
fn a_lead_counts_as_silence_from_half_a_second() -> Result<(), AppError> {
    let dir = TempDir::new()?;
    let rows = [
        ("no lead", 0, None),
        ("a step short of the minimum", 499, None),
        ("the minimum", 500, Some(ms(500))),
        ("a step past it, music starting a millisecond into the block", 501, Some(ms(500))),
    ];
    for (what, lead_ms, expected) in rows {
        let track = fixture(&dir, what, &[hiss(lead_ms), music(2_000)])?;

        assert_eq!(music_start(&track, untagged(), || false), Ok(expected), "{what}");
    }
    Ok(())
}

/// Each row's floor is the lower of −55 dBFS and 42 dB under −18 LUFS less the track's gain.
#[test]
fn a_tail_is_silence_only_under_the_lower_of_the_two_floors() -> Result<(), AppError> {
    let dir = TempDir::new()?;
    let rows = [
        ("untagged, under the absolute floor", None, -60.0, Some(ms(3_000))),
        ("untagged, over it", None, -50.0, None),
        ("a quiet track, over its own floor of -75", Some(15.0), -65.0, None),
        ("a quiet track, under it", Some(15.0), -80.0, Some(ms(3_000))),
        ("a loud track, between its own -50 and the absolute floor", Some(-10.0), -52.0, None),
    ];
    for (what, track_gain_db, tail_db, expected) in rows {
        let track = fixture(&dir, what, &[music(3_000), at(tail_db, 1_000)])?;

        let end = music_end(&track, Floor::for_track(track_gain_db), || false);

        assert_eq!(end, Ok(expected), "{what}");
    }
    Ok(())
}

/// The end found sits on the file's clock, past where the scan started.
#[test]
fn a_tail_is_found_only_inside_the_scanned_span() -> Result<(), AppError> {
    let dir = TempDir::new()?;
    let rows =
        [("a block short of the span", 29_900, Some(ms(10_000))), ("filling it", 30_000, None)];
    for (what, tail_ms, expected) in rows {
        let track = fixture(&dir, what, &[music(10_000), hiss(tail_ms)])?;

        assert_eq!(music_end(&track, untagged(), || false), Ok(expected), "{what}");
    }
    Ok(())
}

#[test]
fn a_lead_is_found_only_inside_the_scanned_span() -> Result<(), AppError> {
    let dir = TempDir::new()?;
    let rows =
        [("a block short of the span", 29_900, Some(ms(29_900))), ("filling it", 30_000, None)];
    for (what, lead_ms, expected) in rows {
        let track = fixture(&dir, what, &[hiss(lead_ms), music(1_000)])?;

        assert_eq!(music_start(&track, untagged(), || false), Ok(expected), "{what}");
    }
    Ok(())
}

#[test]
fn music_on_any_channel_is_music() -> Result<(), AppError> {
    let dir = TempDir::new()?;
    let rows =
        [("in opposite phase", Channels::Opposed), ("on the left alone", Channels::LeftAlone)];
    for (what, channels) in rows {
        let stretch = Stretch { level_db: NEAR_FLOOR_DB, ms: 1_000, channels };
        let track = fixture(&dir, what, &[music(3_000), stretch, hiss(1_000)])?;

        assert_eq!(music_end(&track, untagged(), || false), Ok(Some(ms(4_000))), "{what}");
    }
    Ok(())
}

#[test]
fn a_file_that_wont_open_has_no_edge_to_find() -> Result<(), AppError> {
    let dir = TempDir::new()?;
    let unreadable = dir.path().join("unreadable.wav");
    std::fs::write(&unreadable, b"not audio")?;
    let rows = [("there but unreadable", unreadable), ("gone", dir.path().join("gone.wav"))];
    for (what, path) in rows {
        let track = TrackAudio { path: path.to_string_lossy().into_owned(), span: None };

        let edges =
            (music_start(&track, untagged(), || false), music_end(&track, untagged(), || false));

        assert_eq!(edges, (Ok(None), Ok(None)), "{what}");
    }
    Ok(())
}

#[test]
fn a_stopped_scan_answers_stopped() -> Result<(), AppError> {
    let dir = TempDir::new()?;
    let track = fixture(&dir, "framed.wav", &[hiss(1_000), music(2_000), hiss(1_000)])?;

    let edges = (music_start(&track, untagged(), || true), music_end(&track, untagged(), || true));

    assert_eq!(edges, (Err(Stopped), Err(Stopped)));
    Ok(())
}

#[test]
fn a_cue_track_is_scanned_over_its_span_on_its_own_clock() -> Result<(), AppError> {
    let dir = TempDir::new()?;
    let image = fixture(
        &dir,
        "image.wav",
        &[music(3_000), hiss(1_000), hiss(2_000), music(1_000), hiss(1_000)],
    )?;
    let first = TrackAudio { span: Some(span(0, Some(4))?), ..image.clone() };
    let second = TrackAudio { span: Some(span(4, None)?), ..image };

    let edges = [
        music_end(&first, untagged(), || false),
        music_start(&second, untagged(), || false),
        music_end(&second, untagged(), || false),
    ];

    assert_eq!(edges, [Ok(Some(ms(3_000))), Ok(Some(ms(2_000))), Ok(Some(ms(3_000)))]);
    Ok(())
}
