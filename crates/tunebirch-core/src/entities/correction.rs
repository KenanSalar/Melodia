//! A device's headphone correction as it is kept, named by where it came from.

use serde::{Deserialize, Serialize};

use super::parametric::{FilterSet, set_or_none};

/// One device's correction.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Correction {
    pub origin: CorrectionOrigin,
    /// The name the device was listed under when this was set, to name it by while it's unplugged.
    /// `None` for System default.
    pub device_name: Option<String>,
    #[serde(deserialize_with = "set_or_none")]
    pub filters: FilterSet,
}

/// Where a correction came from, which names it too: a paste has no name of its own.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CorrectionOrigin {
    /// `source` is whose measurement it is.
    AutoEq {
        model: String,
        source: String,
    },
    File {
        name: String,
    },
    Paste,
}

/// One model on `AutoEq`'s list of recommended profiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoEqEntry {
    pub name: Box<str>,
    /// Whose measurement it is.
    pub source: Box<str>,
    /// Decoded segments under the list's folder, joined by `/`; the last names the model's files.
    pub path: Box<str>,
}
