//! The welcome card's persisted revision.

use crate::services;
use crate::services::settings::ONBOARDING_VERSION;
use tunebirch_core::config::Paths;
use tunebirch_core::error::AppError;

/// Record that the card has been seen, at the revision this build ships. Every dismissal lands
/// here, X, backdrop, Escape and Skip alike: a card that returns because it was closed early is a
/// nag.
pub fn set_onboarding_seen(paths: &Paths) -> Result<(), AppError> {
    services::settings::mutate_settings(paths, |settings| {
        settings.onboarding.onboarding_version = ONBOARDING_VERSION;
    })
}

#[cfg(test)]
#[path = "tests/onboarding_tests.rs"]
mod tests;
