//! Setting a device's correction: from a model on `AutoEq`'s list, or from a file or paste the user
//! reviews first.

use super::{autoeq_client, commit};
use crate::library::heard_device::DeviceTarget;
use crate::library::parametric::{self, Imported};
use crate::state::AppState;
use tunebirch_core::entities::correction::{AutoEqEntry, Correction, CorrectionOrigin};
use tunebirch_core::error::AppError;
use tunebirch_net::services::net::autoeq;

/// Fetches the model's profile and sets it. One with any line left unused is refused rather than
/// reviewed: `AutoEq`'s layout isn't a promise, and a moved one must not apply half a curve.
pub async fn apply_from_list(
    state: &AppState,
    target: DeviceTarget,
    entry: &AutoEqEntry,
) -> Result<(), AppError> {
    let text = autoeq::fetch_profile(autoeq_client(state)?, entry).await?;
    let profile = parametric::parse(&text)
        .map_err(|e| AppError::validation("AutoEq's profile was refused", e))?;
    if !profile.skipped.is_empty() {
        log::warn!("AutoEq profile for {:?} refused, unused: {:?}", entry.name, profile.skipped);
        return Err(AppError::validation_msg(concat!(
            "AutoEq's profile holds lines ",
            tunebirch_core::brand_name!(),
            " can't read"
        )));
    }
    let origin = CorrectionOrigin::AutoEq {
        model: entry.name.as_ref().into(),
        source: entry.source.as_ref().into(),
    };
    apply(state, target, Imported { origin, profile });
    Ok(())
}

/// Sets `imported`'s filters for `target`, the lines it couldn't use dropped.
pub fn apply(state: &AppState, target: DeviceTarget, imported: Imported) {
    let correction = Correction {
        origin: imported.origin,
        device_name: target.device_name,
        filters: imported.profile.filters,
    };
    commit(state, |corrections| corrections.insert(target.device, correction));
}
