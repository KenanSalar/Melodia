//! The claim the signal path panel makes when it reads Bit-perfect: with nothing the user chose
//! in the way, the bytes an exclusive backend writes are the file's own samples.
//!
//! Driven through the real engine on a device-free mixer, from decoder through `EqSource`, the
//! deck and the sum, then through the `BlockEncoder` both exclusive writers encode with. The
//! fixtures are written here rather than committed: noise, so every bit of a sample is exercised,
//! with the format's integer extremes placed at the start.

use std::path::Path;
use std::sync::Arc;

use melodia_audio::player::source::decode_ahead;
use melodia_engine::player::engine::backend::PlaybackEngine;
use melodia_engine::player::engine::fixtures::whole_file;
use melodia_playback::player::playback::decks::DECK_COUNT;
use melodia_playback::player::playback::output::encode::{BlockEncoder, DeviceFormat};
use melodia_playback::player::playback::output::mixer::{self, MixerPull};
use melodia_playback::player::playback::replaygain::TrackReplayGain;

mod common;
#[path = "common/land.rs"]
mod land;
#[path = "common/pull.rs"]
mod pull;
#[path = "common/wav.rs"]
mod wav;

use land::land;
use wav::write_wav;

const CHANNELS: u16 = 2;
const FRAMES: usize = 8_192;

/// A writer's block, the default period at 48 kHz. Its size only decides which samples share a
/// block, and a bit-perfect stream has none for the dither to move.
const WRITER_BLOCK_FRAMES: usize = 960;

/// One fixture: a WAV of `bits`-wide noise, and the device format that should carry it back out.
struct Case {
    rate: u32,
    bits: u8,
    format: DeviceFormat,
}

const S16: Case = Case { rate: 44_100, bits: 16, format: DeviceFormat::S16 };
const S24: Case = Case { rate: 96_000, bits: 24, format: DeviceFormat::S24Packed };

/// `FRAMES` frames of noise from a fixed seed, the two extremes of a `bits`-wide integer first.
fn noise(bits: u8) -> Vec<i32> {
    let max = (1_i32 << (bits - 1)) - 1;
    let span = 1_i64 << bits;
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut samples = vec![max, -max - 1];
    while samples.len() < FRAMES * usize::from(CHANNELS) {
        state =
            state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let drawn = i64::try_from(state >> 33).unwrap_or(0) % span - span / 2;
        samples.push(i32::try_from(drawn).unwrap_or(0));
    }
    samples
}

/// `samples` as the little-endian bytes of a `bits`-wide PCM stream.
fn pcm(samples: &[i32], bits: u8) -> Vec<u8> {
    let width = usize::from(bits / 8);
    samples.iter().flat_map(|s| s.to_le_bytes()[..width].to_vec()).collect()
}

/// Starts `path` on a fresh engine and returns everything the mixer produced, as `format` bytes.
fn play_through(path: &Path, case: &Case, eq_on: bool) -> std::io::Result<Vec<u8>> {
    let (mixer, mut pull) = mixer::pair(DECK_COUNT, common::shape(CHANNELS, case.rate));
    let engine =
        PlaybackEngine::new(&mixer, tokio::runtime::Handle::current(), decode_ahead::DEPTH)
            .map(Arc::new)
            .map_err(std::io::Error::other)?;
    if eq_on {
        engine.set_eq_enabled(true);
        engine.set_eq_band(3, 6.0);
    }

    let starting = Arc::clone(&engine);
    let audio = whole_file(&path.to_string_lossy());
    land(
        || pull.service(),
        move || starting.play_media(&audio, 1.0, 1.0, None, TrackReplayGain::default()),
    )?
    .map_err(std::io::Error::other)?;
    let mut out = drain(&mut pull);

    let block_samples = WRITER_BLOCK_FRAMES * usize::from(CHANNELS);
    let mut encoder = BlockEncoder::new(case.format, block_samples);
    let mut bytes = Vec::new();
    for block in out.chunks_mut(block_samples) {
        bytes.extend_from_slice(encoder.encode(block));
    }
    Ok(bytes)
}

/// The track and a block of the silence after it.
fn drain(mix: &mut MixerPull) -> Vec<f32> {
    pull::pull(mix, (FRAMES + 4_096) * usize::from(CHANNELS))
}

/// Where `expected` starts inside `output`, if it appears there whole.
fn find(output: &[u8], expected: &[u8]) -> Option<usize> {
    output.windows(expected.len()).position(|window| window == expected)
}

fn round_trip(case: &Case, eq_on: bool) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(format!("noise-{}.wav", case.bits));
    let expected = pcm(&noise(case.bits), case.bits);
    write_wav(&path, common::shape(CHANNELS, case.rate), case.bits, &expected)?;
    Ok((play_through(&path, case, eq_on)?, expected))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_16_bit_file_reaches_the_device_bit_for_bit() -> std::io::Result<()> {
    let (output, expected) = tokio::task::block_in_place(|| round_trip(&S16, false))?;

    assert!(find(&output, &expected).is_some(), "the file's PCM is not in the output whole");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_24_bit_file_reaches_the_device_bit_for_bit() -> std::io::Result<()> {
    let (output, expected) = tokio::task::block_in_place(|| round_trip(&S24, false))?;

    assert!(find(&output, &expected).is_some(), "the file's PCM is not in the output whole");
    Ok(())
}

/// The check has to be able to fail: an EQ band that is doing something changes the samples.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_active_equalizer_is_not_bit_perfect() -> std::io::Result<()> {
    let (output, expected) = tokio::task::block_in_place(|| round_trip(&S16, true))?;

    assert!(find(&output, &expected).is_none(), "an active EQ left the samples untouched");
    Ok(())
}
