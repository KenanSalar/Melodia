//! The equalizer as each device keeps it: the ten bands with their ranges and presets, and a
//! parametric curve, each read back through the checks the DSP applies, so a hand edit can't pin a
//! bad value.

use serde::{Deserialize, Deserializer, Serialize};

use super::parametric::{
    BandEdit, FREQUENCY_RANGE_HZ, FilterKind, FilterSet, GAIN_RANGE_DB, MAX_PARAMETRIC_FILTERS,
    ParametricFilter, Q_RANGE,
};
use crate::error::describe;

pub const NUM_BANDS: usize = 10;

/// ISO octave centres, in Hz.
pub const BAND_FREQS: [f32; NUM_BANDS] =
    [31.0, 62.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0];

/// Peaking-filter Q: wide enough that octave-spaced bands overlap, narrow enough not to ring.
pub const BAND_Q: f64 = 1.41;

pub const MIN_GAIN_DB: f32 = -12.0;
pub const MAX_GAIN_DB: f32 = 12.0;

/// Preamp (master input gain) range, in decibels. Asymmetric: generous cut for
/// headroom after boosting, a little boost for makeup gain. 0 dB is unity.
pub const MIN_PREAMP_DB: f32 = -12.0;
pub const MAX_PREAMP_DB: f32 = 6.0;

// `TenBandCurve::filters` builds its set past `try_from`, so the bands' ranges are checked here.
const _: () = {
    let mut band = 0;
    while band < NUM_BANDS {
        let centre_hz = BAND_FREQS[band] as f64;
        assert!(
            *FREQUENCY_RANGE_HZ.start() <= centre_hz && centre_hz <= *FREQUENCY_RANGE_HZ.end(),
            "every band centre must sit inside the parametric frequency range"
        );
        band += 1;
    }
    assert!(*Q_RANGE.start() <= BAND_Q && BAND_Q <= *Q_RANGE.end(), "the bands' Q is out of range");
    assert!(
        *GAIN_RANGE_DB.start() <= MIN_GAIN_DB as f64 && MAX_GAIN_DB as f64 <= *GAIN_RANGE_DB.end(),
        "a band's gain range must sit inside the parametric one"
    );
    assert!(NUM_BANDS <= MAX_PARAMETRIC_FILTERS, "the bands must fit one filter set");
};

/// `PRESETS` order is load-bearing: the preset dropdown lists the names as inline `@tr` literals
/// in this order and maps its index straight in.
pub struct EqPreset {
    pub name: &'static str,
    pub gains: [f32; NUM_BANDS],
}

/// Built-in presets; `Flat` (index 0) is the default.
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

/// The index of the UI's synthetic "Custom" entry.
pub const PRESET_COUNT: usize = PRESETS.len();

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

/// A parametric curve's new band: silent until its gain moves.
pub const NEW_BAND: ParametricFilter =
    ParametricFilter { kind: FilterKind::Peaking, freq_hz: 1_000.0, gain_db: 0.0, q: BAND_Q };

/// What a device keeps of the equalizer: both curves, and which of them plays. The switch isn't
/// here: one switch serves every device.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqSetting {
    pub mode: EqMode,
    pub ten_band: TenBandCurve,
    pub parametric: ParametricCurve,
}

impl From<TenBandCurve> for EqSetting {
    fn from(ten_band: TenBandCurve) -> Self {
        Self { ten_band, ..Self::default() }
    }
}

impl EqSetting {
    /// The playing mode's. Each mode keeps its own, so one set against the ten bands' boosts
    /// doesn't cut a parametric curve that already levels itself.
    pub fn preamp(&self) -> f32 {
        match self.mode {
            EqMode::TenBand => self.ten_band.preamp,
            EqMode::Parametric => self.parametric.preamp,
        }
    }

    pub fn set_preamp(&mut self, db: f32) {
        match self.mode {
            EqMode::TenBand => self.ten_band.set_preamp(db),
            EqMode::Parametric => self.parametric.set_preamp(db),
        }
    }

    /// Whether [`Self::reset`] would leave the playing curve as it is.
    pub fn is_flat(&self) -> bool {
        match self.mode {
            EqMode::TenBand => self.ten_band.is_flat(),
            EqMode::Parametric => self.parametric.is_flat(),
        }
    }

    /// Flattens the playing curve, leaving the other mode's.
    pub fn reset(&mut self) {
        match self.mode {
            EqMode::TenBand => self.ten_band = TenBandCurve::flat(),
            EqMode::Parametric => self.parametric = ParametricCurve::default(),
        }
    }

    /// Plays `filters` as the parametric curve, its preamp kept: a file's own preamp goes unread.
    pub fn import(&mut self, filters: FilterSet) {
        self.parametric.filters = filters;
        self.mode = EqMode::Parametric;
    }
}

/// Stored as a key, one this build doesn't know reading as the ten bands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EqMode {
    Parametric,
    #[default]
    #[serde(other)]
    TenBand,
}

/// A device's own filters in the order they were added, a band keeping its slot so an edit can
/// retune it in place.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParametricCurve {
    /// A set out of range loads as no bands, so a hand edit costs this curve alone rather than
    /// every device's.
    #[serde(deserialize_with = "set_or_none")]
    pub filters: FilterSet,
    /// Master gain in dB.
    #[serde(deserialize_with = "clamped_preamp")]
    pub preamp: f32,
}

impl ParametricCurve {
    pub fn is_flat(&self) -> bool {
        self.preamp == 0.0 && self.filters.filters().is_empty()
    }

    pub fn set_preamp(&mut self, db: f32) {
        self.preamp = clamp_preamp(db);
    }

    /// Appends [`NEW_BAND`]; a full set takes nothing.
    pub fn add_band(&mut self) {
        if self.filters.filters().len() < MAX_PARAMETRIC_FILTERS {
            self.edit(|bands| bands.push(NEW_BAND));
        }
    }

    /// A band past the last changes nothing.
    pub fn remove_band(&mut self, band: usize) {
        if band < self.filters.filters().len() {
            self.edit(|bands| {
                bands.remove(band);
            });
        }
    }

    /// A band past the last changes nothing.
    pub fn edit_band(&mut self, band: usize, edit: BandEdit) {
        self.edit(|bands| {
            if let Some(filter) = bands.get_mut(band) {
                *filter = filter.edited(edit);
            }
        });
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Vec<ParametricFilter>)) {
        let mut bands = self.filters.filters().to_vec();
        edit(&mut bands);
        self.filters = FilterSet::from_in_range(bands.into_boxed_slice());
    }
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

    /// The bands as the filter stage plays them, a peak at each centre. A flat band stays in the
    /// set, so a drag keeps its shape and retunes in place.
    pub fn filters(&self) -> FilterSet {
        let bands = BAND_FREQS.iter().zip(self.gains).map(|(&centre_hz, gain)| ParametricFilter {
            kind: FilterKind::Peaking,
            freq_hz: f64::from(centre_hz),
            gain_db: f64::from(clamp_gain(gain)),
            q: BAND_Q,
        });
        FilterSet::from_in_range(bands.collect())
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

fn set_or_none<'de, D: Deserializer<'de>>(deserializer: D) -> Result<FilterSet, D::Error> {
    let filters = Vec::<ParametricFilter>::deserialize(deserializer)?;
    Ok(FilterSet::try_from(filters).unwrap_or_else(|e| {
        log::warn!("A parametric curve in eq.json was refused: {}", describe(&e));
        FilterSet::default()
    }))
}

#[cfg(test)]
#[path = "tests/equalizer_tests.rs"]
mod tests;
