//! The equalizer. [`EqShared`] is the lock-free control state and [`EqSource`] reads it, its bands
//! a `FilterStage` that takes a drag's step in place, so a drag injects no transient.
//!
//! [`EqSource`] also carries four stages the EQ toggle doesn't gate, each polled on its own and
//! each arguing its place in its own module: the track's `ReplayGain` and the headphone correction
//! before the bands, the crossfeed after them, and the deck's crossfade ramp after the clamp. With
//! all five inert it is a bit-identical passthrough.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::crossfade::{self, FadeShared};
use super::crossfeed::{CrossfeedShared, CrossfeedStage};
use super::dsp::{AtomicF32, Generation, db_to_linear};
use super::filters::response::ResponseGrid;
use super::filters::shared::{FilterSetShared, FilterSetWriter};
use super::filters::stage::{FilterStage, PlayingCurve, Retune};
use super::limiter::Limiter;
use super::replaygain::{self, ReplayGainShared, TrackReplayGain};
use melodia_audio::player::source::audio::{
    AudioSource, ChannelCount, Sample, SampleRate, SeekError, SourceFormat,
};
use melodia_core::entities::equalizer::clamp_preamp;

/// A preamp within this many dB of unity is treated as 0 dB (no gain stage), so
/// a flat EQ with no preamp can still take the bit-identical bypass path.
const PREAMP_EPSILON_DB: f32 = 0.01;

/// How long the output reads exactly zero before the filters' state is cleared.
const SILENCE_SETTLE_MS: u64 = 10;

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

#[expect(
    clippy::cast_possible_truncation,
    reason = "the cascade's output is an audio sample, far inside f32's range, and rounding it back to the sample width is the point"
)]
#[inline]
fn narrow_sample(sample: f64) -> f32 {
    sample as f32
}

/// The factor a gain moved by. One that was zero left no state to carry.
fn gain_step(before: f64, after: f64) -> f64 {
    if before > 0.0 { after / before } else { 1.0 }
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
    controls: DspControls,
    baked_rg: TrackReplayGain,
    /// RG polled apart, so an RG-only change still rebuilds.
    last_generation: u64,
    last_rg_generation: u64,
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
    /// Shared by both stages' responses and the headroom read over them.
    grid: ResponseGrid,
    correction: FilterStage,
    equalizer: FilterStage,
    /// The switch as the last rebuild read it, so the bands come back on from rest.
    eq_on: bool,
    crossfeed: CrossfeedStage,
    preamp_gain: f32,
    rg_gain: f32,
    limiter: Limiter,
    /// The frame in f64 before it narrows, a slot a channel, the crossfeed needing both at once.
    wide: Vec<f64>,
    /// The active path's buffered frame, so the limiter acts per frame.
    frame: Vec<f32>,
    frame_len: usize,
    frame_pos: usize,
    /// Frames in a row whose narrowed output was exactly zero, not merely quiet.
    silent_frames: u64,
    silence_settle_frames: u64,
    bypass: bool,
}

impl<S: AudioSource> EqSource<S> {
    pub fn new(
        input: S,
        controls: DspControls,
        baked_rg: TrackReplayGain,
        fade: Arc<FadeShared>,
    ) -> Self {
        let channels = usize::from(input.channels().get());
        let rate = input.sample_rate();
        let sample_rate_hz = u64::from(rate.get());
        #[expect(
            clippy::cast_precision_loss,
            reason = "audio sample rates are well below 2^24 Hz and convert to f32 exactly"
        )]
        let sample_rate = rate.get() as f32;
        let crossfeed = CrossfeedStage::new(input.channels(), rate, &controls.crossfeed);
        // Already per channel: dividing by the channel count runs the limiter that many times too
        // fast against the biquads.
        let frame_rate = sample_rate;
        // One behind the live values, so the first `next()` rebuilds and a gapless successor picks
        // up a ramp already armed on its deck.
        let last_generation = controls.eq.generation().wrapping_sub(1);
        let last_rg_generation = controls.rg.generation().wrapping_sub(1);
        let fade_generation_at_build = fade.generation();
        let last_fade_generation = fade_generation_at_build.wrapping_sub(1);
        Self {
            input,
            controls,
            baked_rg,
            last_generation,
            last_rg_generation,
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
            sample_rate_hz,
            channels: u64::try_from(channels).unwrap_or(1),
            grid: ResponseGrid::new(f64::from(rate.get())),
            correction: FilterStage::new(channels, rate, Retune::Crossfade),
            equalizer: FilterStage::new(channels, rate, Retune::GlideInPlace),
            eq_on: false,
            crossfeed,
            preamp_gain: 1.0,
            rg_gain: 1.0,
            limiter: Limiter::new(frame_rate),
            wide: vec![0.0; channels],
            frame: vec![0.0; channels],
            frame_len: 0,
            frame_pos: 0,
            silent_frames: 0,
            silence_settle_frames: SILENCE_SETTLE_MS * sample_rate_hz / 1000,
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
        if self.frame_phase >= self.wide.len() {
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

    /// `ReplayGain`, the correction and the crossfeed apply whether or not the EQ is on, so they
    /// join the bands in deciding whether this is a passthrough.
    fn rebuild(&mut self) {
        let ahead = self.gain_ahead();
        let into_bands = self.correction.level_gain();
        let rg_gain = if self.controls.rg.enabled() {
            replaygain::compute_linear_gain(self.baked_rg, self.controls.rg.controls())
        } else {
            1.0
        };
        self.rg_gain = rg_gain;
        let eq_engaged = self.rebuild_eq();
        // After the switch, whose bands the headroom counts.
        self.level();
        // A gain stepping ahead of a stage's filters would ring through the state the old one
        // left; carried into that state, it only steps their output.
        let ahead_step = gain_step(ahead, self.gain_ahead());
        self.correction.scale_state(ahead_step);
        let into_bands_step = gain_step(into_bands, self.correction.level_gain());
        self.equalizer.scale_state(ahead_step * into_bands_step);
        self.bypass = !eq_engaged
            && replaygain::is_unity_gain(rg_gain)
            && !self.correction.engaged()
            && !self.crossfeed.engaged();
    }

    /// The input gains, which `read_frame` applies ahead of every filter.
    fn gain_ahead(&self) -> f64 {
        f64::from(self.preamp_gain * self.rg_gain)
    }

    /// One stage carries the level for both: the one fading, so each of its banks keeps its own
    /// through the fade, and at rest the correction while it plays. Both compute the same level at
    /// a handover, which `rebuild` carries into the bands' state, so moving it is silent.
    fn level(&mut self) {
        if self.eq_on && (self.equalizer.fading() || !self.correction.engaged()) {
            self.equalizer.level(&self.grid, self.correction.curve());
            self.correction.unlevel();
        } else {
            let bands = if self.eq_on { self.equalizer.curve() } else { PlayingCurve::NONE };
            self.correction.level(&self.grid, bands);
            self.equalizer.unlevel();
        }
    }

    /// Returns whether a band or the preamp is engaged.
    fn rebuild_eq(&mut self) -> bool {
        let eq_on = self.controls.eq.enabled();
        // The state the bands stopped with belongs to audio they no longer follow.
        if eq_on && !self.eq_on {
            self.equalizer.reset_state();
        }
        self.eq_on = eq_on;
        if !eq_on {
            // Nothing runs the bands while the switch is off, so nothing would step a fade.
            self.equalizer.land();
            self.preamp_gain = 1.0;
            return false;
        }

        let preamp_db = self.controls.eq.preamp();
        self.preamp_gain = db_to_linear(preamp_db);
        let preamp_is_unity = preamp_db.abs() < PREAMP_EPSILON_DB;
        self.equalizer.engaged() || !preamp_is_unity
    }

    /// Only ever on a frame boundary, and not as an optimization: a rebuild can flip `bypass` off,
    /// and [`Self::next_active`] framing from mid-frame would let `fade_ended` end the source on a
    /// half frame, flipping that deck's mixer channel parity for good.
    #[inline]
    fn poll_generations(&mut self) {
        let generation = self.controls.eq.generation();
        let rg_generation = self.controls.rg.generation();
        // A set waits out the other stage's fade, so only one stage ever carries the level.
        let correction_reshaped =
            !self.equalizer.fading() && self.correction.poll(&self.controls.correction, &self.grid);
        let bands_reshaped =
            !self.correction.fading() && self.equalizer.poll(&self.controls.eq.bands, &self.grid);
        let crossfeed_flipped = self.crossfeed.poll(&self.controls.crossfeed);
        if correction_reshaped
            || bands_reshaped
            || crossfeed_flipped
            || generation != self.last_generation
            || rg_generation != self.last_rg_generation
        {
            self.rebuild();
            self.last_generation = generation;
            self.last_rg_generation = rg_generation;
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

        let frame_len = self.read_frame();
        self.frame_len = frame_len;
        if frame_len == 0 {
            return None;
        }
        let wide = &mut self.wide[..frame_len];
        self.correction.run(wide);
        if self.eq_on {
            self.equalizer.run(wide);
        }
        self.crossfeed.run(wide);

        let mut peak = 0.0_f32;
        for (slot, &wide) in self.frame.iter_mut().zip(&self.wide[..frame_len]) {
            *slot = narrow_sample(wide);
            peak = peak.max(slot.abs());
        }
        self.settle_on_silence(peak);
        let gain = self.limiter.process(peak);
        let fade_g = if self.fade_engaged {
            self.step_fade(u64::try_from(frame_len).unwrap_or(1))
        } else {
            1.0
        };
        for s in &mut self.frame[..self.frame_len] {
            // The clamp catches the feed-forward overshoot; the ramp after it bounds two decks'
            // sum at unity.
            *s = (*s * gain).clamp(-1.0, 1.0) * fade_g;
        }

        self.frame_pos = 1;
        Some(self.frame[0])
    }

    /// Up to a frame into `wide`, returning how many samples it took. Widened after the gains, so
    /// a path with no filter engaged round-trips exactly.
    #[inline]
    fn read_frame(&mut self) -> usize {
        let mut frame_len = 0;
        for slot in &mut self.wide {
            let Some(x) = self.input.next() else { break };
            *slot = f64::from(x * self.preamp_gain * self.rg_gain);
            frame_len += 1;
        }
        frame_len
    }

    /// The narrowed output reads zero long before the slowest filter's f64 state goes subnormal,
    /// so clearing every filter is inaudible and cuts the silence's subnormal arithmetic short.
    fn settle_on_silence(&mut self, peak: f32) {
        if peak > 0.0 {
            self.silent_frames = 0;
            return;
        }
        self.silent_frames = self.silent_frames.saturating_add(1);
        if self.silent_frames == self.silence_settle_frames {
            self.correction.reset_state();
            self.equalizer.reset_state();
            self.crossfeed.reset_state();
        }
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
        self.correction.reset();
        self.equalizer.reset();
        self.crossfeed.reset();
        self.limiter.reset();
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
}

#[cfg(test)]
#[path = "tests/equalizer_tests.rs"]
mod tests;
