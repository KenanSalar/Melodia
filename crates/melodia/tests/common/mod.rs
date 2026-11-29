//! The device-free rig the mixer-driving binaries share: `bit_perfect`, `crossfade`,
//! `sample_rate_conversion` and `stream_rate`.
//!
//! `crates/melodia-playback/src/player/playback/tests/helpers.rs` holds the same two answers for the
//! unit suites, behind a `#[cfg(test)]` no integration binary can reach. A binary declares
//! `mod common;`, and mounts each sibling file it uses with `#[path]`: an item it leaves unused is
//! a `dead_code` warning.

use std::num::NonZero;

use melodia_audio::player::source::audio::{Sample, Shape};
use melodia_playback::player::playback::output::mixer::MixerPull;

/// A [`Shape`] from the plain integers a test spells.
///
/// The `NonZero` floors are unreachable — every caller passes a literal — and they are what keeps
/// the fixture free of an `unwrap` the tree does not allow anywhere, tests included.
pub fn shape(channels: u16, rate: u32) -> Shape {
    Shape {
        channels: NonZero::new(channels).unwrap_or(NonZero::<u16>::MIN),
        rate: NonZero::new(rate).unwrap_or(NonZero::<u32>::MIN),
    }
}

/// Pull `samples` interleaved samples as the output callback would.
///
/// The mixer never ends — an idle voice contributes nothing rather than stopping the block — so a
/// short read is not something a caller has to handle.
pub fn pull(mixer: &mut MixerPull, samples: usize) -> Vec<Sample> {
    let mut block = vec![0.0; samples];
    mixer.fill(&mut block);
    block
}
