//! The mixer's output, pulled into a block allocated per call.

use tunebirch_audio::player::source::audio::Sample;
use tunebirch_playback::player::playback::output::mixer::MixerPull;

/// Pull `samples` interleaved samples as the output callback would.
///
/// The mixer never ends, an idle voice contributing nothing rather than stopping the block, so a
/// short read is not something a caller has to handle.
pub fn pull(mixer: &mut MixerPull, samples: usize) -> Vec<Sample> {
    let mut block = vec![0.0; samples];
    mixer.fill(&mut block);
    block
}
