//! The rating write-back switch.

use crate::services;
use tunebirch_core::config::Paths;
use tunebirch_core::error::AppError;

/// Persist whether a star set in the app is also written into the file's own tag.
pub fn set_write_ratings_to_tags(paths: &Paths, write: bool) -> Result<(), AppError> {
    services::settings::mutate_settings(paths, move |settings| {
        settings.library.write_ratings_to_tags = write;
    })
}
