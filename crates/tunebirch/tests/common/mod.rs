//! The device-free rig the mixer-driving binaries share: `audio_thread_allocations`,
//! `bit_perfect`, `crossfade`, `effect_fingerprints`, `sample_rate_conversion`, `stream_rate` and
//! the `playback_cost` example.
//!
//! `crates/tunebirch-playback/src/player/playback/tests/helpers.rs` holds the same `shape` for the
//! unit suites, behind a `#[cfg(test)]` no integration binary can reach. A binary declares
//! `mod common;`, and mounts each sibling file it uses with `#[path]`: an item it leaves unused is
//! a `dead_code` warning.

use std::num::NonZero;

use tunebirch_audio::player::source::audio::Shape;

/// A [`Shape`] from the plain integers a test spells.
///
/// The `NonZero` floors are unreachable, every caller passing a literal, and they are what keeps
/// the fixture free of an `unwrap` the tree does not allow anywhere, tests included.
pub fn shape(channels: u16, rate: u32) -> Shape {
    Shape {
        channels: NonZero::new(channels).unwrap_or(NonZero::<u16>::MIN),
        rate: NonZero::new(rate).unwrap_or(NonZero::<u32>::MIN),
    }
}
