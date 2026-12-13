//! Direct Form 1 as `biquad` runs it, with the history it keeps within reach. A gain that steps
//! ahead of a recursive filter rings through the history the old gain left; scaled by the same
//! step, that history reads as if the new gain had always been there, and the filter's output only
//! steps.

use biquad::Coefficients;

#[derive(Clone, Copy)]
pub(crate) struct DirectForm1 {
    coeffs: Coefficients<f64>,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl DirectForm1 {
    pub(crate) const fn new(coeffs: Coefficients<f64>) -> Self {
        Self { coeffs, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }

    /// `biquad`'s sum in `biquad`'s order: a reordered sum rounds to other samples.
    #[inline]
    pub(crate) fn run(&mut self, input: f64) -> f64 {
        let c = &self.coeffs;
        let out = c.b0 * input + c.b1 * self.x1 + c.b2 * self.x2 - c.a1 * self.y1 - c.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = input;
        self.y2 = self.y1;
        self.y1 = out;
        out
    }

    pub(crate) fn update_coefficients(&mut self, coeffs: Coefficients<f64>) {
        self.coeffs = coeffs;
    }

    pub(crate) fn reset_state(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    /// As if every sample it has taken had carried `gain` as well.
    pub(crate) fn scale_state(&mut self, gain: f64) {
        self.x1 *= gain;
        self.x2 *= gain;
        self.y1 *= gain;
        self.y2 *= gain;
    }
}
