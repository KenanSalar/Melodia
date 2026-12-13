//! The equalizer. [`EqShared`] is the lock-free control state and [`EqSource`] reads it, its bands
//! a `FilterStage` that takes a drag's step in place, so a drag injects no transient.
//!
//! [`EqSource`] also carries four stages the EQ toggle doesn't gate, each polled on its own and
//! each arguing its place in its own module: the track's `ReplayGain` and the headphone correction
//! before the bands, the crossfeed after them, and the deck's crossfade ramp after the clamp. With
//! all five inert it is a bit-identical passthrough. All but the ramp keep their state in a
//! `DspChain`, which a gapless successor continues.

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::crossfade::{self, FadeShared};
use super::crossfeed::CrossfeedShared;
use super::dsp::{AtomicF32, Generation};
use super::dsp_chain::DspChain;
use super::filters::shared::{FilterSetShared, FilterSetWriter};
use super::replaygain::{ReplayGainShared, TrackReplayGain};
use melodia_audio::player::source::audio::{
    AudioSource, ChannelCount, Sample, SampleRate, SeekError, SourceFormat,
};
use melodia_core::entities::equalizer::clamp_preamp;

/// Lock-free equalizer state: the control layer writes, the audio thread reads. The switch and the
/// preamp bump the [`Generation`]; the bands are a set read under its own sequence count.
pub struct EqShared {
    enabled: AtomicBool,
    preamp: AtomicF32,
    bands: Arc<FilterSetShared>,
    generation: Generation,
}

impl EqShared {
    /// The preamp starts at unity (0 dB); seed it separately via [`set_preamp`](Self::set_preamp).
    #[must_use]
    pub fn new(enabled: bool, bands: Arc<FilterSetShared>) -> Arc<Self> {
        Arc::new(Self {
            enabled: AtomicBool::new(enabled),
            preamp: AtomicF32::new(0.0),
            bands,
            generation: Generation::new(),
        })
    }

    fn bump(&self) {
        self.generation.bump();
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
        self.bump();
    }

    pub fn set_preamp(&self, db: f32) {
        self.preamp.store(clamp_preamp(db));
        self.bump();
    }

    #[must_use]
    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn preamp(&self) -> f32 {
        self.preamp.load()
    }

    pub(crate) fn bands(&self) -> &FilterSetShared {
        &self.bands
    }

    #[must_use]
    fn generation(&self) -> u64 {
        self.generation.get()
    }
}

/// The engine-wide state every [`EqSource`] polls.
#[derive(Clone)]
pub struct DspControls {
    pub eq: Arc<EqShared>,
    pub rg: Arc<ReplayGainShared>,
    pub correction: Arc<FilterSetShared>,
    pub crossfeed: Arc<CrossfeedShared>,
}

/// Their writers dropped, the correction and the bands stay empty for these sources' lives.
impl Default for DspControls {
    fn default() -> Self {
        Self {
            eq: EqShared::new(false, FilterSetWriter::default().shared()),
            rg: ReplayGainShared::new(),
            correction: FilterSetWriter::default().shared(),
            crossfeed: CrossfeedShared::new(),
        }
    }
}

impl DspControls {
    pub(crate) fn generations(&self) -> ControlGenerations {
        ControlGenerations { eq: self.eq.generation(), rg: self.rg.generation() }
    }
}

/// The switch's and the preamp's count beside `ReplayGain`'s, so an RG-only change still rebuilds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ControlGenerations {
    eq: u64,
    rg: u64,
}

/// The EQ, `ReplayGain` and fade over one decoded track. The master state is shared, so a change
/// reaches the staged track too; the per-track gain is baked per source, a staged track having its
/// own tags.
#[expect(
    clippy::struct_excessive_bools,
    reason = "audio-thread hot state: each flag gates a distinct branch in `next()` and is read per sample; packing them into bitflags would add masking to the hot path"
)]
pub struct EqSource<S> {
    input: S,
    baked_rg: TrackReplayGain,
    /// The source's rather than the chain's, so a successor that takes the chain over still
    /// rebuilds on its first read, its own `ReplayGain` landing as a step.
    seen_generations: Option<ControlGenerations>,
    /// Shared with a gapless successor on this deck but never with the other deck, so a fade armed
    /// here moves only this voice.
    fade: Arc<FadeShared>,
    last_fade_generation: u64,
    /// A ramp armed before this source was built was armed for another, so its start is ignored: a
    /// gapless successor would otherwise replay a crossfade's fade-in from silence.
    fade_generation_at_build: u64,
    /// `false` is unity, keeping the bit-identical bypass available.
    fade_engaged: bool,
    fade_ramping: bool,
    fade_start: f32,
    fade_target: f32,
    /// Also where a ramp armed with no start begins.
    fade_gain: f32,
    /// In interleaved samples of this source.
    fade_pos: u64,
    fade_total: u64,
    /// Tracked by the bypass path, the active one buffering whole frames. The ramp steps once a
    /// frame so both channels share a gain, and the generation poll fires only at `0`, so a
    /// rebuild never hands the active path a mid-frame start.
    frame_phase: usize,
    frame_fade_gain: f32,
    fade_end_on_complete: bool,
    sample_rate_hz: u64,
    channels: u64,
    chain: DspChain,
    /// The active path's buffered frame, so the limiter acts per frame.
    frame: Vec<f32>,
    frame_len: usize,
    frame_pos: usize,
    bypass: bool,
}

impl<S: AudioSource> EqSource<S> {
    pub fn new(
        input: S,
        controls: DspControls,
        baked_rg: TrackReplayGain,
        fade: Arc<FadeShared>,
    ) -> Self {
        let channels = input.channels();
        let rate = input.sample_rate();
        // One behind the live value, so a gapless successor's first `next()` picks up a ramp
        // already armed on its deck.
        let fade_generation_at_build = fade.generation();
        let last_fade_generation = fade_generation_at_build.wrapping_sub(1);
        Self {
            input,
            baked_rg,
            seen_generations: None,
            fade,
            last_fade_generation,
            fade_generation_at_build,
            fade_engaged: false,
            fade_ramping: false,
            fade_start: 1.0,
            fade_target: 1.0,
            fade_gain: 1.0,
            fade_pos: 0,
            fade_total: 0,
            frame_phase: 0,
            frame_fade_gain: 1.0,
            fade_end_on_complete: false,
            sample_rate_hz: u64::from(rate.get()),
            channels: u64::from(channels.get()),
            chain: DspChain::new(channels, rate, controls),
            frame: vec![0.0; usize::from(channels.get())],
            frame_len: 0,
            frame_pos: 0,
            bypass: true,
        }
    }

    fn apply_fade_cmd(&mut self, generation: u64) {
        let Some(cmd) = self.fade.snapshot() else {
            self.fade_engaged = false;
            self.fade_ramping = false;
            self.fade_gain = 1.0;
            return;
        };
        let start = if generation == self.fade_generation_at_build { None } else { cmd.start };
        // No start ramps from wherever the source sits, so an aborted crossfade takes no step.
        self.fade_start = start.unwrap_or(self.fade_gain);
        self.fade_target = cmd.target;
        self.fade_gain = self.fade_start;
        self.fade_pos = 0;
        // Here rather than in the controller, which doesn't know each deck's rate.
        self.fade_total =
            cmd.ramp_ms.saturating_mul(self.sample_rate_hz).saturating_mul(self.channels) / 1000;
        self.fade_end_on_complete = cmd.end_on_complete;
        self.fade_engaged = true;
        self.fade_ramping = true;
    }

    fn fade_ended(&self) -> bool {
        self.fade_engaged && !self.fade_ramping && self.fade_end_on_complete
    }

    /// A compare rather than a modulo, per sample on the default bypass path.
    #[inline]
    fn advance_frame_phase(&mut self) {
        self.frame_phase += 1;
        if self.frame_phase >= self.frame.len() {
            self.frame_phase = 0;
        }
    }

    /// Only while `fade_engaged`.
    fn step_fade(&mut self, samples: u64) -> f32 {
        if !self.fade_ramping {
            return self.fade_gain;
        }
        let g =
            crossfade::ramp_gain(self.fade_start, self.fade_target, self.fade_pos, self.fade_total);
        self.fade_gain = g;
        self.fade_pos = self.fade_pos.saturating_add(samples);
        if self.fade_pos >= self.fade_total {
            self.fade_gain = self.fade_target;
            self.fade_ramping = false;
            // Landing on unity frees the bypass; landing on silence keeps holding.
            if !self.fade_end_on_complete && crossfade::is_unity_target(self.fade_target) {
                self.fade_engaged = false;
            }
        }
        g
    }

    /// Only ever on a frame boundary, and not as an optimization: a rebuild can flip `bypass` off,
    /// and [`Self::next_active`] framing from mid-frame would let `fade_ended` end the source on a
    /// half frame, flipping that deck's mixer channel parity for good.
    #[inline]
    fn poll_generations(&mut self) {
        let generations = Some(self.chain.generations());
        let reshaped = self.chain.poll_stages();
        if reshaped || generations != self.seen_generations {
            self.bypass = self.chain.rebuild(self.baked_rg);
            self.seen_generations = generations;
        }
        let fade_generation = self.fade.generation();
        if fade_generation != self.last_fade_generation {
            self.apply_fade_cmd(fade_generation);
            self.last_fade_generation = fade_generation;
        }
    }

    /// Bit-identical, the phase still advancing so the poll and the ramp know where a frame begins.
    #[inline]
    fn next_bypass(&mut self) -> Option<Sample> {
        let s = self.input.next()?;
        self.advance_frame_phase();
        Some(s)
    }

    /// Still clamps before the ramp, raw decoder output exceeding full scale and the mixer summing
    /// unclamped. The ramp steps once a frame, or the stereo image shears.
    #[inline]
    fn next_bypass_faded(&mut self) -> Option<Sample> {
        if self.frame_phase == 0 {
            // Draining the deck is what `is_crossfading()` watches for.
            if self.fade_ended() {
                return None;
            }
            self.frame_fade_gain = self.step_fade(self.channels);
        }
        let s = self.input.next()?;
        self.advance_frame_phase();
        Some(s.clamp(-1.0, 1.0) * self.frame_fade_gain)
    }

    /// One whole frame through the filters, then the coupled limiter and the ramp across it; the
    /// rest drains through [`Iterator::next`]'s fast path.
    #[inline]
    fn next_active(&mut self) -> Option<Sample> {
        if self.fade_ended() {
            return None;
        }

        let frame_len = self.chain.read_frame(&mut self.input);
        self.frame_len = frame_len;
        if frame_len == 0 {
            return None;
        }
        let fade_g = if self.fade_engaged {
            self.step_fade(u64::try_from(frame_len).unwrap_or(1))
        } else {
            1.0
        };
        self.chain.run(&mut self.frame[..frame_len], fade_g);

        self.frame_pos = 1;
        Some(self.frame[0])
    }
}

impl<S: AudioSource> Iterator for EqSource<S> {
    type Item = Sample;

    fn next(&mut self) -> Option<Sample> {
        if self.frame_pos < self.frame_len {
            let s = self.frame[self.frame_pos];
            self.frame_pos += 1;
            return Some(s);
        }

        if self.frame_phase == 0 {
            self.poll_generations();
        }

        match (self.bypass, self.fade_engaged) {
            (true, false) => self.next_bypass(),
            (true, true) => self.next_bypass_faded(),
            (false, _) => self.next_active(),
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.input.size_hint()
    }
}

impl<S: AudioSource> AudioSource for EqSource<S> {
    #[inline]
    fn channels(&self) -> ChannelCount {
        self.input.channels()
    }

    #[inline]
    fn sample_rate(&self) -> SampleRate {
        self.input.sample_rate()
    }

    fn format(&self) -> SourceFormat {
        self.input.format()
    }

    /// The bypass flag rather than the settings, so an EQ with nothing to do reads as untouched;
    /// the fade is the transport's to report.
    fn dsp_engaged(&self) -> bool {
        !self.bypass || self.input.dsp_engaged()
    }

    #[inline]
    fn total_duration(&self) -> Option<Duration> {
        self.input.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.input.try_seek(pos)?;
        // Clears the filter and limiter state so the destination doesn't pop, and leaves the fade
        // fields alone, so a ramp in flight carries across rather than restarting from silence.
        self.chain.reset();
        // The rest of the frame in hand drains and `frame_phase` stays: dropping owed samples
        // leaves every later frame a channel out of step.
        Ok(())
    }

    fn is_ready(&self) -> bool {
        self.input.is_ready()
    }

    fn release_claims(&mut self) {
        self.input.release_claims();
    }

    fn carried_state(&mut self) -> Option<&mut dyn Any> {
        Some(&mut self.chain)
    }

    /// A chain is sized for its shape, so one of another shape is left where it is.
    fn take_over(&mut self, predecessor: &mut dyn AudioSource) {
        if predecessor.shape() != self.shape() {
            return;
        }
        let carried =
            predecessor.carried_state().and_then(|state| state.downcast_mut::<DspChain>());
        if let Some(chain) = carried {
            self.chain.take_over(chain);
        }
    }
}

#[cfg(test)]
#[path = "tests/equalizer_tests.rs"]
mod tests;
