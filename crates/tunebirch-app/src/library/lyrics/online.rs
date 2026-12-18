//! The lyrics directory, and the only thing in this feature that opens a socket.

use std::sync::Arc;

use super::sheet;
use super::store::{self, Fetched, LyricsKey};
use crate::state::AppState;
use tunebirch_core::entities::artist::ArtistCredit;
use tunebirch_core::entities::lyrics::{LyricsAnswer, LyricsOutcome, LyricsSource};
use tunebirch_core::entities::track::TrackSummary;
use tunebirch_core::error::{AppError, describe};
use tunebirch_core::utils::text::filled;
use tunebirch_net::services::net::lyrics_directory as directory;
use tunebirch_store::database::{DbPool, queries};

/// Looks a sheet up for a track that carries none of its own, and records what came back. Skipped
/// where it could only miss, the directory naming a recording by artist, title and duration.
pub(super) async fn look_up(
    state: &AppState,
    track: &TrackSummary,
) -> Result<LyricsOutcome, AppError> {
    let Some(artist) = filled(track.artist.as_deref()) else {
        return Ok(LyricsOutcome::Absent);
    };
    if track.duration_ms <= 0 {
        return Ok(LyricsOutcome::Absent);
    }

    let answer = match directory::fetch(
        state.http_client(),
        &state.lyrics_pacer,
        &track.title,
        &credit_for(&state.db, track.id, artist).await,
        filled(track.album.as_deref()).unwrap_or_default(),
        track.duration_ms,
    )
    .await
    {
        Ok(answer) => answer,
        // A refusal or an outage is no answer at all: nothing is stored, and the panel is told we
        // couldn't ask.
        Err(e) => {
            log::debug!("lyrics: {}", describe(&e));
            return Ok(LyricsOutcome::Unavailable);
        }
    };

    let answer = record(state, LyricsKey::from(track), answer).await?;

    // Off what was stored, so the panel shows what the next replay will read back.
    Ok(match answer.as_ref().map_or(Fetched::Nothing, Fetched::of) {
        Fetched::Sheet(text) => sheet::parse(text, LyricsSource::Online)
            .map_or(LyricsOutcome::Absent, LyricsOutcome::Sheet),
        Fetched::Instrumental => LyricsOutcome::Instrumental,
        Fetched::Nothing => LyricsOutcome::Absent,
    })
}

/// Records the directory's answer, the nothing included, or the next replay pays the request again.
async fn record(
    state: &AppState,
    track: LyricsKey,
    answer: Option<LyricsAnswer>,
) -> Result<Option<LyricsAnswer>, AppError> {
    let paths = Arc::clone(&state.paths);

    state
        .runtime
        .spawn_blocking(move || {
            let fetched = answer.as_ref().map_or(Fetched::Nothing, Fetched::of);
            if let Err(e) = store::write(&paths.lyrics_dir, &track, fetched) {
                // Costs a request next time, never the sheet in hand.
                log::debug!("lyrics: not stored: {}", describe(&e));
            }
            answer
        })
        .await
        .map_err(AppError::io_source)
}

/// The credit behind the printed artist line, taken only where it renders back to `printed`:
/// anything else is stale, `tasks::tag_backfill` not having reached that row's files yet. The
/// fallback costs the lookup precision rather than its answer.
pub(super) async fn credit_for(db: &DbPool, track_id: i64, printed: &str) -> ArtistCredit {
    match queries::track::get_track_credit(db, track_id).await {
        Ok(credit) if credit.line() == Some(printed) => credit,
        Ok(_) => ArtistCredit::from_name(printed),
        Err(e) => {
            log::debug!("lyrics: credit unread: {}", describe(&e));
            ArtistCredit::from_name(printed)
        }
    }
}

#[cfg(test)]
#[path = "tests/online_tests.rs"]
mod tests;
