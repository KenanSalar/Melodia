//! One source's filter set, held in two banks so a change of set crossfades them rather than
//! moving coefficients: two sets differ in count and shape, and a path between unrelated
//! coefficients passes through curves neither asked for. A mount whose sets only retune the same
//! filters swaps in place instead, Direct Form 1 keeping its delay line valid across the swap.

use std::mem;

use biquad::{Biquad, Coefficients, DirectForm1, Type};

use super::response::{FilterResponse, ResponseGrid};
use super::shared::{FilterSetShared, PublishedSet};
use crate::player::playback::dsp::{self, FrameRamp, PASSTHROUGH};
use melodia_audio::player::source::audio::SampleRate;
use melodia_core::entities::parametric::{FilterKind, MAX_PARAMETRIC_FILTERS, ParametricFilter};

/// The crossfade a swap takes, the incoming bank settling from rest as it fades in.
pub(crate) const SWAP_MS: u64 = 50;

/// A filter this close to flat sits out, so a near-flat curve stays close to free.
const IDLE_GAIN_DB: f64 = 0.05;

/// In f64: a low filter at a high rate puts its poles near z = 1, where f32 coefficients and state
/// stop holding the curve.
type Filters = [DirectForm1<f64>; MAX_PARAMETRIC_FILTERS];

/// How a mount takes a new set.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Retune {
    /// Every change crossfades.
    Crossfade,
    /// A set with the same kinds in the same slots moves each filter in place, so a drag doesn't
    /// fade; any other set crossfades.
    InPlaceWhenAlike,
}

pub(crate) struct FilterStage {
    current: Bank,
    outgoing: Bank,
    channels: Vec<ChannelFilters>,
    ramp: Option<FrameRamp>,
    swap_frames: u64,
    retune: Retune,
    /// `None` until the source's first read, which takes its set with no ramp.
    last_sequence: Option<u64>,
    /// A change the owner rebuilds its headroom and bypass for, taken by the next poll.
    reshaped: bool,
    sample_rate: f64,
}

impl FilterStage {
    pub(crate) fn new(channels: usize, rate: SampleRate, retune: Retune) -> Self {
        Self {
            current: Bank::EMPTY,
            outgoing: Bank::EMPTY,
            channels: (0..channels).map(|_| ChannelFilters::at_rest()).collect(),
            ramp: None,
            swap_frames: SWAP_MS * u64::from(rate.get()) / 1000,
            retune,
            last_sequence: None,
            reshaped: false,
            sample_rate: f64::from(rate.get()),
        }
    }

    /// At a frame boundary: whether the stage changed since the last poll, through a new set, a
    /// ramp's end or a seek.
    #[inline]
    pub(crate) fn poll(&mut self, shared: &FilterSetShared, grid: &ResponseGrid) -> bool {
        let settled = self.ramp.is_none() && !shared.moved_since(self.last_sequence);
        if settled {
            return mem::take(&mut self.reshaped);
        }
        self.poll_moving(shared, grid)
    }

    /// Out of line, so the sample loop inlines only the check above and not a new set's work and
    /// stack.
    #[inline(never)]
    fn poll_moving(&mut self, shared: &FilterSetShared, grid: &ResponseGrid) -> bool {
        match self.ramp {
            // A set arriving mid-ramp waits for this one to land.
            Some(ramp) if !ramp.done() => return false,
            Some(_) => self.end_ramp(),
            None => {}
        }
        if let Some((sequence, set)) = shared.read_if_changed(self.last_sequence) {
            let first_read = self.last_sequence.is_none();
            if first_read {
                self.design_current(&set, grid);
            } else if self.retune == Retune::InPlaceWhenAlike && self.current.is_shaped_like(&set) {
                self.retune_current(&set, grid);
            } else {
                self.swap_to(&set, grid);
            }
            self.last_sequence = Some(sequence);
            self.reshaped = true;
        }
        mem::take(&mut self.reshaped)
    }

    pub(crate) fn engaged(&self) -> bool {
        self.current.running() || self.ramp.is_some()
    }

    /// The set playing's responses in slot order, a slot sitting out reading flat.
    pub(crate) fn responses(&self) -> &[FilterResponse] {
        &self.current.responses[..self.current.len]
    }

    /// Each bank by its own curve's loudest point, `others` counted beside it. Through a fade each
    /// bank keeps its own level, so the mix never passes either curve's peak.
    pub(crate) fn update_headroom(&mut self, grid: &ResponseGrid, others: &[FilterResponse]) {
        self.current.update_headroom(grid, others);
        self.outgoing.update_headroom(grid, others);
    }

    /// One frame, a sample per channel, each bank at its headroom. Zipping the channels' state
    /// with the frame rather than indexing keeps the inner work free of bounds checks.
    #[inline]
    pub(crate) fn run(&mut self, frame: &mut [f64]) {
        if self.ramp.is_some() {
            self.run_crossfading(frame);
            return;
        }
        let headroom = self.current.headroom;
        for (channel, sample) in self.channels.iter_mut().zip(frame) {
            *sample = cascade(&mut channel.current, &self.current, *sample) * headroom;
        }
    }

    /// Out of line, as `poll_moving` is, so both mounts inline the steady loop above.
    #[inline(never)]
    fn run_crossfading(&mut self, frame: &mut [f64]) {
        let Some(ramp) = &mut self.ramp else { return };
        // Linear: both banks carry one signal, so an equal-power curve would bump the level.
        let incoming = ramp.step();
        let current_gain = incoming * self.current.headroom;
        let outgoing_gain = (1.0 - incoming) * self.outgoing.headroom;
        for (channel, sample) in self.channels.iter_mut().zip(frame) {
            let input = *sample;
            *sample = cascade(&mut channel.current, &self.current, input) * current_gain
                + cascade(&mut channel.outgoing, &self.outgoing, input) * outgoing_gain;
        }
    }

    /// A seek lands a ramp at once, the outgoing bank's state belonging to the audio left behind.
    pub(crate) fn reset(&mut self) {
        self.reset_state();
        if self.ramp.is_some() {
            self.end_ramp();
        }
    }

    /// Keeps a ramp in flight, so music returning mid-swap still crossfades.
    pub(crate) fn reset_state(&mut self) {
        for channel in &mut self.channels {
            for filter in channel.current.iter_mut().chain(&mut channel.outgoing) {
                filter.reset_state();
            }
        }
    }

    fn swap_to(&mut self, set: &PublishedSet, grid: &ResponseGrid) {
        mem::swap(&mut self.current, &mut self.outgoing);
        for channel in &mut self.channels {
            mem::swap(&mut channel.current, &mut channel.outgoing);
        }
        self.design_current(set, grid);
        // Two idle banks have nothing to fade, and a ramp would hold the bypass off.
        if self.current.running() || self.outgoing.running() {
            self.ramp = Some(FrameRamp::new(0.0, 1.0, self.swap_frames));
        }
    }

    /// Every filter starts from rest, so the outgoing curve's state can't ring into the new one.
    fn design_current(&mut self, set: &PublishedSet, grid: &ResponseGrid) {
        self.current.take(set, self.sample_rate, grid);
        let designs = &self.current.designs[..self.current.len];
        for channel in &mut self.channels {
            for (filter, design) in channel.current.iter_mut().zip(designs) {
                if let Some(coeffs) = design {
                    *filter = DirectForm1::new(*coeffs);
                }
            }
        }
    }

    /// A slot coming back on starts from rest, so the state it stopped with can't pop.
    fn retune_current(&mut self, set: &PublishedSet, grid: &ResponseGrid) {
        let was_running = self.current.designs.map(|design| design.is_some());
        self.current.take(set, self.sample_rate, grid);
        let designs = self.current.designs.iter().zip(was_running).take(self.current.len);
        for channel in &mut self.channels {
            for (filter, (design, was_running)) in channel.current.iter_mut().zip(designs.clone()) {
                let Some(coeffs) = design else { continue };
                if !was_running {
                    filter.reset_state();
                }
                filter.update_coefficients(*coeffs);
            }
        }
    }

    fn end_ramp(&mut self) {
        self.ramp = None;
        self.outgoing.len = 0;
        self.reshaped = true;
    }
}

/// What every channel's filters share. Each filter of the set keeps its slot, so a retune moves
/// it under its own state.
struct Bank {
    kinds: [FilterKind; MAX_PARAMETRIC_FILTERS],
    /// `None` for a slot sitting out: near flat, or at or past Nyquist.
    designs: [Option<Coefficients<f64>>; MAX_PARAMETRIC_FILTERS],
    responses: [FilterResponse; MAX_PARAMETRIC_FILTERS],
    len: usize,
    /// Every slot runs, as a correction's usually does, so the cascade needn't ask each.
    dense: bool,
    headroom: f64,
}

impl Bank {
    const EMPTY: Self = Self {
        kinds: [FilterKind::Peaking; MAX_PARAMETRIC_FILTERS],
        designs: [None; MAX_PARAMETRIC_FILTERS],
        responses: [FilterResponse::FLAT; MAX_PARAMETRIC_FILTERS],
        len: 0,
        dense: true,
        headroom: 1.0,
    };

    fn take(&mut self, set: &PublishedSet, sample_rate: f64, grid: &ResponseGrid) {
        self.len = set.filters().len();
        for (slot, filter) in set.filters().iter().enumerate() {
            let design = design(filter, sample_rate);
            self.kinds[slot] = filter.kind;
            self.responses[slot] = design
                .map_or(FilterResponse::FLAT, |coeffs| grid.response(&coeffs, filter.freq_hz));
            self.designs[slot] = design;
        }
        self.dense = self.designs[..self.len].iter().all(Option::is_some);
    }

    fn running(&self) -> bool {
        self.designs[..self.len].iter().any(Option::is_some)
    }

    /// Nothing is added with nothing running, so a path with the other stage alone keeps its level.
    fn update_headroom(&mut self, grid: &ResponseGrid, others: &[FilterResponse]) {
        self.headroom =
            if self.running() { grid.headroom(&self.responses[..self.len], others) } else { 1.0 };
    }

    fn is_shaped_like(&self, set: &PublishedSet) -> bool {
        let filters = set.filters();
        filters.len() == self.len
            && filters.iter().zip(&self.kinds).all(|(filter, &kind)| filter.kind == kind)
    }
}

struct ChannelFilters {
    current: Filters,
    outgoing: Filters,
}

impl ChannelFilters {
    fn at_rest() -> Self {
        let rest: Filters = [DirectForm1::new(PASSTHROUGH); MAX_PARAMETRIC_FILTERS];
        Self { current: rest, outgoing: rest }
    }
}

/// With no slot running the input passes bit for bit.
#[inline]
fn cascade(filters: &mut Filters, bank: &Bank, input: f64) -> f64 {
    if bank.dense {
        return filters.iter_mut().take(bank.len).fold(input, |sample, filter| filter.run(sample));
    }
    filters.iter_mut().zip(&bank.designs).take(bank.len).fold(input, |sample, (filter, design)| {
        if design.is_some() { filter.run(sample) } else { sample }
    })
}

fn design(filter: &ParametricFilter, sample_rate: f64) -> Option<Coefficients<f64>> {
    if filter.gain_db.abs() < IDLE_GAIN_DB {
        return None;
    }
    let shape = match filter.kind {
        FilterKind::Peaking => Type::PeakingEQ(filter.gain_db),
        FilterKind::LowShelf => Type::LowShelf(filter.gain_db),
        FilterKind::HighShelf => Type::HighShelf(filter.gain_db),
    };
    dsp::design(shape, sample_rate, filter.freq_hz, filter.q)
}

#[cfg(test)]
#[path = "tests/stage_tests.rs"]
mod tests;
