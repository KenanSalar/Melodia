//! The artist-picture lookup's switch.

use crate::services;
use tunebirch_core::config::Paths;
use tunebirch_core::error::AppError;

/// Persist whether an artist with no picture is looked up on Deezer.
pub fn set_artist_images_online(paths: &Paths, online: bool) -> Result<(), AppError> {
    services::settings::mutate_settings(paths, move |settings| {
        settings.library.artist_images_online = online;
    })
}
