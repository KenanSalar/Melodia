//! The ten-band equalizer as each device keeps it: the bands, their ranges, the presets, and the
//! curve read back through the same clamps the DSP applies, so a hand edit can't pin a bad value.

use serde::{Deserialize, Deserializer, Serialize};

pub const NUM_BANDS: usize = 10;

/// ISO octave centre frequencies (Hz) for the ten bands, low → high.
pub const BAND_FREQS: [f32; NUM_BANDS] =
    [31.0, 62.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0];

/// Quality factor for the peaking filters. ~1.4 gives musically sensible
/// overlap for octave-spaced bands without ringing.
pub const BAND_Q: f64 = 1.41;

/// Per-band gain range, in decibels.
pub const MIN_GAIN_DB: f32 = -12.0;
pub const MAX_GAIN_DB: f32 = 12.0;

/// Preamp (master input gain) range, in decibels. Asymmetric: generous cut for
/// headroom after boosting, a little boost for makeup gain. 0 dB is unity.
pub const MIN_PREAMP_DB: f32 = -12.0;
pub const MAX_PREAMP_DB: f32 = 6.0;

/// `PRESETS` order is load-bearing: the preset dropdown lists the names as inline `@tr` literals
/// in this order and maps its index straight in.
pub struct EqPreset {
    pub name: &'static str,
    pub gains: [f32; NUM_BANDS],
}

/// Built-in presets. `Flat` (index 0) is the neutral default; the UI appends a
/// synthetic "Custom" entry after these for hand-tuned curves.
pub const PRESETS: [EqPreset; 9] = [
    EqPreset { name: "Flat", gains: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] },
    EqPreset { name: "Rock", gains: [4.0, 3.0, 2.0, 0.0, -1.0, -1.0, 1.0, 3.0, 4.0, 4.0] },
    EqPreset { name: "Pop", gains: [-1.0, 0.0, 1.0, 2.0, 3.0, 3.0, 2.0, 1.0, 0.0, -1.0] },
    EqPreset { name: "Jazz", gains: [3.0, 2.0, 1.0, 2.0, -1.0, -1.0, 0.0, 1.0, 2.0, 3.0] },
    EqPreset { name: "Classical", gains: [4.0, 3.0, 2.0, 1.0, -1.0, -1.0, 0.0, 2.0, 3.0, 4.0] },
    EqPreset { name: "Bass Boost", gains: [6.0, 5.0, 4.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0] },
    EqPreset { name: "Treble Boost", gains: [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0] },
    EqPreset { name: "Vocal", gains: [-2.0, -1.0, 0.0, 2.0, 4.0, 4.0, 3.0, 1.0, 0.0, -1.0] },
    EqPreset { name: "Electronic", gains: [5.0, 4.0, 1.0, 0.0, -2.0, 1.0, 0.0, 1.0, 3.0, 5.0] },
];

/// Number of built-in presets, and so the index of the UI's synthetic "Custom"
/// dropdown entry.
pub const PRESET_COUNT: usize = PRESETS.len();

/// Default preset name persisted on first launch.
pub const DEFAULT_PRESET: &str = "Flat";

/// Sentinel persisted for a hand-tuned curve. Deliberately absent from
/// [`PRESETS`], so [`preset_index`] returns `None` and the UI falls through to
/// the synthetic slot at [`PRESET_COUNT`].
pub const CUSTOM_PRESET: &str = "Custom";

#[must_use]
pub fn clamp_gain(db: f32) -> f32 {
    if db.is_nan() { 0.0 } else { db.clamp(MIN_GAIN_DB, MAX_GAIN_DB) }
}

#[must_use]
pub fn clamp_preamp(db: f32) -> f32 {
    if db.is_nan() { 0.0 } else { db.clamp(MIN_PREAMP_DB, MAX_PREAMP_DB) }
}

/// Coerces a hand-edited or wrong-length list: pads with 0, drops extras, clamps.
#[must_use]
pub fn normalize_gains(gains: &[f32]) -> [f32; NUM_BANDS] {
    std::array::from_fn(|i| clamp_gain(gains.get(i).copied().unwrap_or(0.0)))
}

#[must_use]
pub fn preset_index(name: &str) -> Option<usize> {
    PRESETS.iter().position(|p| p.name == name)
}

/// What a device keeps of the equalizer. The switch isn't here: one switch serves every device.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqSetting {
    pub ten_band: TenBandCurve,
}

/// Everything the dropdown, the bands and the preamp say at once. The preset is stored by name,
/// and one that isn't built in shows as Custom.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TenBandCurve {
    /// dB, low to high.
    #[serde(deserialize_with = "normalized_gains")]
    pub gains: [f32; NUM_BANDS],
    pub preset: String,
    /// Master gain in dB.
    #[serde(deserialize_with = "clamped_preamp")]
    pub preamp: f32,
}

impl Default for TenBandCurve {
    fn default() -> Self {
        Self::flat()
    }
}

impl TenBandCurve {
    pub fn flat() -> Self {
        Self { gains: [0.0; NUM_BANDS], preset: DEFAULT_PRESET.to_owned(), preamp: 0.0 }
    }

    /// Whatever the dropdown reads: bands dragged back to zero show Custom and sound flat.
    pub fn is_flat(&self) -> bool {
        self.preamp == 0.0 && self.gains.iter().all(|&db| db == 0.0)
    }

    /// A moved band makes the curve Custom. A band past the last changes nothing.
    pub fn set_band(&mut self, band: usize, db: f32) {
        let Some(gain) = self.gains.get_mut(band) else { return };
        *gain = clamp_gain(db);
        CUSTOM_PRESET.clone_into(&mut self.preset);
    }

    pub fn set_preamp(&mut self, db: f32) {
        self.preamp = clamp_preamp(db);
    }

    /// Takes the preset's bands and name, keeping the preamp.
    pub fn pick(&mut self, preset: &EqPreset) {
        self.gains = preset.gains;
        preset.name.clone_into(&mut self.preset);
    }
}

fn normalized_gains<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<[f32; NUM_BANDS], D::Error> {
    Vec::<f32>::deserialize(deserializer).map(|gains| normalize_gains(&gains))
}

fn clamped_preamp<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    f32::deserialize(deserializer).map(clamp_preamp)
}

#[cfg(test)]
#[path = "tests/equalizer_tests.rs"]
mod tests;
