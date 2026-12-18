//! One source's effects state, from the gains ahead of the filters to the limiter. Kept out of
//! `EqSource` and non-generic, so a gapless successor of the same shape takes its predecessor's
//! over and the seam filters as one stream rather than restarting a boost from rest.

use std::mem;

use super::crossfeed::CrossfeedStage;
use super::dsp::db_to_linear;
use super::equalizer::{ControlGenerations, DspControls};
use super::filters::response::ResponseGrid;
use super::filters::stage::{FilterStage, PlayingCurve, Retune};
use super::limiter::Limiter;
use super::replaygain::{self, TrackReplayGain};
use tunebirch_audio::player::source::audio::{ChannelCount, Sample, SampleRate};

/// A preamp within this many dB of unity is treated as 0 dB (no gain stage), so
/// a flat EQ with no preamp can still take the bit-identical bypass path.
const PREAMP_EPSILON_DB: f32 = 0.01;

/// How long the output reads exactly zero before the filters' state is cleared.
const SILENCE_SETTLE_MS: u64 = 10;

pub(crate) struct DspChain {
    controls: DspControls,
    /// Shared by both stages' responses and the headroom read over them.
    grid: ResponseGrid,
    correction: FilterStage,
    equalizer: FilterStage,
    /// The switch as the last rebuild read it, so the bands come back on from rest.
    eq_on: bool,
    crossfeed: CrossfeedStage,
    preamp_gain: f32,
    rg_gain: f32,
    /// Whether the chain hands its input on untouched. `ReplayGain`, the correction and the
    /// crossfeed apply with the EQ off, so they join the bands in deciding it.
    passthrough: bool,
    limiter: Limiter,
    /// The frame in f64 before it narrows, a slot a channel, the crossfeed needing both at once.
    wide: Vec<f64>,
    /// Frames in a row whose narrowed output was exactly zero, not merely quiet.
    silent_frames: u64,
    silence_settle_frames: u64,
}

impl DspChain {
    pub(crate) fn new(channels: ChannelCount, rate: SampleRate, controls: DspControls) -> Self {
        let width = usize::from(channels.get());
        // Already per channel: dividing by the channel count runs the limiter that many times too
        // fast against the biquads.
        #[expect(
            clippy::cast_precision_loss,
            reason = "audio sample rates are well below 2^24 Hz and convert to f32 exactly"
        )]
        let frame_rate = rate.get() as f32;
        Self {
            grid: ResponseGrid::new(f64::from(rate.get())),
            correction: FilterStage::new(width, rate, Retune::Crossfade),
            equalizer: FilterStage::new(width, rate, Retune::GlideInPlace),
            eq_on: false,
            crossfeed: CrossfeedStage::new(channels, rate, &controls.crossfeed),
            preamp_gain: 1.0,
            rg_gain: 1.0,
            passthrough: true,
            limiter: Limiter::new(frame_rate),
            wide: vec![0.0; width],
            silent_frames: 0,
            silence_settle_frames: SILENCE_SETTLE_MS * u64::from(rate.get()) / 1000,
            controls,
        }
    }

    /// Continues from `predecessor`, handing it this chain at rest to retire, so the seam neither
    /// allocates nor frees.
    pub(crate) fn take_over(&mut self, predecessor: &mut Self) {
        mem::swap(self, predecessor);
    }

    pub(crate) fn generations(&self) -> ControlGenerations {
        self.controls.generations()
    }

    /// At a frame boundary: whether a stage reshaped since the last poll.
    #[inline]
    pub(crate) fn poll_stages(&mut self) -> bool {
        // A set waits out the other stage's fade, so only one stage ever carries the level.
        let correction_reshaped =
            !self.equalizer.fading() && self.correction.poll(&self.controls.correction, &self.grid);
        let bands_reshaped =
            !self.correction.fading() && self.equalizer.poll(self.controls.eq.bands(), &self.grid);
        let crossfeed_flipped = self.crossfeed.poll(&self.controls.crossfeed);
        correction_reshaped || bands_reshaped || crossfeed_flipped
    }

    pub(crate) fn rebuild(&mut self, track: TrackReplayGain) {
        let ahead = self.gain_ahead();
        let into_bands = self.correction.level_gain();
        let into_crossfeed = self.level_into_crossfeed();
        let rg_gain = if self.controls.rg.enabled() {
            replaygain::compute_linear_gain(track, self.controls.rg.controls())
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
        let into_crossfeed_step = gain_step(into_crossfeed, self.level_into_crossfeed());
        self.crossfeed.scale_state(ahead_step * into_crossfeed_step);
        self.passthrough = !eq_engaged
            && replaygain::is_unity_gain(rg_gain)
            && !self.correction.engaged()
            && !self.crossfeed.engaged();
    }

    #[inline]
    pub(crate) fn passthrough(&self) -> bool {
        self.passthrough
    }

    /// The input gains, which `read_frame` applies ahead of every filter.
    fn gain_ahead(&self) -> f64 {
        f64::from(self.preamp_gain * self.rg_gain)
    }

    /// The levels between the gains ahead and the crossfeed, the bands' only while they run.
    fn level_into_crossfeed(&self) -> f64 {
        let bands = if self.eq_on { self.equalizer.level_gain() } else { 1.0 };
        self.correction.level_gain() * bands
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

    /// Up to a frame into `wide`, returning how many samples it took. Widened after the gains, so
    /// a path with no filter engaged round-trips exactly.
    #[inline]
    pub(crate) fn read_frame(&mut self, input: &mut impl Iterator<Item = Sample>) -> usize {
        let mut frame_len = 0;
        for slot in &mut self.wide {
            let Some(x) = input.next() else { break };
            *slot = f64::from(x * self.preamp_gain * self.rg_gain);
            frame_len += 1;
        }
        frame_len
    }

    /// The frame `read_frame` took through the filters into `out`, then the coupled limiter and
    /// `fade_gain` across it.
    #[inline]
    pub(crate) fn run(&mut self, out: &mut [f32], fade_gain: f32) {
        let wide = &mut self.wide[..out.len()];
        self.correction.run(wide);
        if self.eq_on {
            self.equalizer.run(wide);
        }
        self.crossfeed.run(wide);

        let mut peak = 0.0_f32;
        for (slot, &sample) in out.iter_mut().zip(wide.iter()) {
            *slot = narrow_sample(sample);
            peak = peak.max(slot.abs());
        }
        self.settle_on_silence(peak);
        let gain = self.limiter.process(peak);
        for s in out {
            // The clamp catches the feed-forward overshoot; the ramp after it bounds two decks'
            // sum at unity.
            *s = (*s * gain).clamp(-1.0, 1.0) * fade_gain;
        }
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

    pub(crate) fn reset(&mut self) {
        self.correction.reset();
        self.equalizer.reset();
        self.crossfeed.reset();
        self.limiter.reset();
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
