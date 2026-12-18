//! Lyrics for the playing track, and the one door onto them.
//!
//! A sidecar, the lyrics tag, a store of past directory answers and the directory itself resolve
//! through [`for_track`], so each switch has one place to guard: the feature's in front of all
//! four, both lookup switches in front of the directory. **`is_enabled` and `online_lookup_enabled`
//! may not move**, each the one reader of its flag (`crates/tunebirch/tests/lyrics_switch.rs`).
//!
//! **The order is sidecar, tag, store, lookup, and a timed sheet cuts across it** wherever the
//! sidecar hasn't spoken (`docs/adr/0038-lyrics-display-reads-the-file.md`). The store sits on the
//! local side of the switch: turning the lookup off buys no traffic, not no lyrics.
//!
//! [`finder`] is the directory's other door: every candidate for a query a person edits, behind
//! the feature's and the lookup's switches, the one they pick written to the store a lookup writes.
//!
//! A timed sheet's nudge is kept per track in the database, by `nudge`, until `save` writes it into
//! the sheet's times.
//!
//! Reachable with lyrics off: `forget_all`, so a retag leaves no stale answer for the feature's
//! return, and the tag editor's `resident_text`, `best_tag_entry` and `reload_if_playing`.

mod embedded;
pub mod finder;
mod nudge;
mod online;
mod romanize;
mod save;
mod sheet;
mod sidecar;
mod store;
pub mod timing;

pub use embedded::best_tag_entry;
pub use nudge::{KeptNudge, SheetPrint, keep_nudge};
pub use save::{SaveOffer, save_to_file};
pub use store::LyricsKey;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::state::AppState;
use tunebirch_core::config::Paths;
use tunebirch_core::entities::lyrics::{Lyrics, LyricsOutcome, LyricsSource};
use tunebirch_core::entities::track::TrackSummary;
use tunebirch_core::error::AppError;
use tunebirch_engine::player::engine::state::is_playing_one_of;
use tunebirch_net::services::net::pacer::RequestPacer;

/// What this track has, from whichever source has it, ready to draw, in at most four blocking
/// hops: the local reads beside the kept nudge, a lookup's credit read and its record, then the
/// romanization.
pub async fn for_track(state: &AppState, track: &TrackSummary) -> Result<LyricsOutcome, AppError> {
    ensure_enabled(state)?;
    let (outcome, kept) = tokio::join!(resolve(state, track), nudge::kept(state, track.id));
    romanized(state, nudge::attach(outcome?, kept)).await
}

/// Whether lyrics run at all. Now Playing's reseed and close ask this too, so the view asking and
/// this door answering can't disagree.
pub fn is_enabled(state: &AppState) -> bool {
    state.lyrics_enabled.get()
}

/// A refusal rather than [`LyricsOutcome::Absent`]: the panel is unmounted while lyrics are off,
/// so a call still arriving is a stale edge worth a log line.
fn ensure_enabled(state: &AppState) -> Result<(), AppError> {
    if is_enabled(state) {
        return Ok(());
    }
    Err(AppError::settings_msg("Lyrics are switched off"))
}

/// The romanization drawn under each line, filled off the UI thread whatever the panel's toggle
/// says: the toggle is a display filter, and filling lazily would put the pass on the thread that
/// draws. Here rather than in each of [`resolve`]'s four arms.
async fn romanized(state: &AppState, outcome: LyricsOutcome) -> Result<LyricsOutcome, AppError> {
    let LyricsOutcome::Sheet(mut sheet) = outcome else {
        return Ok(outcome);
    };
    if sheet.lines.iter().all(|line| line.text.is_ascii()) {
        return Ok(LyricsOutcome::Sheet(sheet));
    }

    let sheet = state
        .runtime
        .spawn_blocking(move || {
            romanize::apply(&mut sheet.lines);
            sheet
        })
        .await
        .map_err(AppError::io_source)?;
    Ok(LyricsOutcome::Sheet(sheet))
}

/// Which of the four sources answers for this track.
async fn resolve(state: &AppState, track: &TrackSummary) -> Result<LyricsOutcome, AppError> {
    let Local { own, is_sidecar, stored } = local(state, LyricsKey::from(track)).await?;
    let own = match own {
        // A sidecar is the user's own, and a timed sheet is the best a lookup could answer with.
        Some(own) if is_sidecar || own.is_synced() => return Ok(LyricsOutcome::Sheet(own)),
        own => own,
    };
    // The directory has answered before, and asking again would fetch the same answer.
    if let Some(stored) = stored {
        return Ok(timed_first(stored, own));
    }
    let may_ask = online_lookup_enabled(state) && auto_lookup_enabled(state);
    if !may_ask {
        return Ok(own.map_or(LyricsOutcome::Absent, LyricsOutcome::Sheet));
    }

    let fetched = online::look_up(state, track).await?;
    Ok(timed_first(fetched, own))
}

/// The sheet this track already has, as raw text for the tag editor to write into the file.
/// **Local only**, so a dialog over a selection spends no request per track; raw, since
/// re-serializing a parsed sheet would drop its `[offset:]` tag and gloss separator.
pub async fn resident_text(state: &AppState, track: LyricsKey) -> Result<Option<String>, AppError> {
    Ok(local_text(state, track).await?.map(|local| local.text))
}

struct LocalText {
    text: String,
    home: TextHome,
}

enum TextHome {
    Sidecar(PathBuf),
    Tag,
    /// What the directory answered, kept under the data folder.
    Store,
}

impl TextHome {
    fn source(&self) -> LyricsSource {
        match self {
            Self::Sidecar(_) => LyricsSource::Sidecar,
            Self::Tag => LyricsSource::Tag,
            Self::Store => LyricsSource::Online,
        }
    }
}

/// [`read_local_text`] on the blocking pool.
async fn local_text(state: &AppState, track: LyricsKey) -> Result<Option<LocalText>, AppError> {
    let paths = Arc::clone(&state.paths);

    state
        .runtime
        .spawn_blocking(move || read_local_text(&paths.lyrics_dir, &track))
        .await
        .map_err(AppError::io_source)?
}

/// [`read_local`]'s three homes as text, **in [`resolve`]'s order**, so the editor is offered the
/// sheet the panel shows. Blocking.
fn read_local_text(lyrics_dir: &Path, track: &LyricsKey) -> Result<Option<LocalText>, AppError> {
    let in_tag = |text| LocalText { text, home: TextHome::Tag };
    let in_store = |text| LocalText { text, home: TextHome::Store };

    if track.is_sheet_track() {
        return Ok(store::read_text(lyrics_dir, track).map(in_store));
    }
    if let Some(sidecar) = sidecar::read_text(track.path()) {
        return Ok(Some(LocalText { text: sidecar.text, home: TextHome::Sidecar(sidecar.file) }));
    }
    let own = embedded::read_text(track.path())?;

    if own.as_deref().is_some_and(|text| sheet::is_timed(text, LyricsSource::Tag)) {
        return Ok(own.map(in_tag));
    }
    let stored = store::read_text(lyrics_dir, track);
    if stored.as_deref().is_some_and(|text| sheet::is_timed(text, LyricsSource::Online)) {
        return Ok(stored.map(in_store));
    }
    Ok(own.map(in_tag).or(stored.map(in_store)))
}

/// What the local sources had: all three answers rather than the first, since a sidecar ends the
/// question where a plain lyrics tag only floors it.
struct Local {
    /// The sidecar where there is one, otherwise the lyrics tag.
    own: Option<Lyrics>,
    is_sidecar: bool,
    /// What the directory last said, where it has been asked.
    stored: Option<LyricsOutcome>,
}

/// The better of what the directory had and what the file carries: a timed sheet whatever wrote
/// it, then the file's own, so a directory calling the recording instrumental loses to a tag with
/// words in it.
fn timed_first(fetched: LyricsOutcome, own: Option<Lyrics>) -> LyricsOutcome {
    let Some(own) = own else {
        return fetched;
    };
    match &fetched {
        LyricsOutcome::Sheet(sheet) if sheet.is_synced() => fetched,
        _ => LyricsOutcome::Sheet(own),
    }
}

/// [`read_local`] on the blocking pool.
async fn local(state: &AppState, track: LyricsKey) -> Result<Local, AppError> {
    let paths = Arc::clone(&state.paths);

    state
        .runtime
        .spawn_blocking(move || read_local(&paths.lyrics_dir, &track))
        .await
        .map_err(AppError::io_source)?
}

/// The three sources that need no network, in the order a user's own file wins, a cue sheet's
/// track having the store alone (`LyricsKey::is_sheet_track`). Blocking.
fn read_local(lyrics_dir: &Path, track: &LyricsKey) -> Result<Local, AppError> {
    if track.is_sheet_track() {
        return Ok(Local { own: None, is_sidecar: false, stored: store::read(lyrics_dir, track) });
    }
    if let Some(lyrics) = sidecar::read(track.path()) {
        return Ok(Local { own: Some(lyrics), is_sidecar: true, stored: None });
    }
    let own = embedded::read(track.path())?;
    // Nothing stored could better a timed tag.
    let stored = match &own {
        Some(lyrics) if lyrics.is_synced() => None,
        _ => store::read(lyrics_dir, track),
    };
    Ok(Local { own, is_sidecar: false, stored })
}

/// Whether the directory may be asked at all, by [`resolve`] or the finder. `false` ends a lookup
/// in [`LyricsOutcome::Absent`] rather than a refusal, being the ordinary state of most libraries.
fn online_lookup_enabled(state: &AppState) -> bool {
    state.lyrics_online_enabled.get()
}

/// Whether [`resolve`] asks the directory unprompted. The finder doesn't read it: a search is
/// asked for.
fn auto_lookup_enabled(state: &AppState) -> bool {
    state.lyrics_auto_lookup.get()
}

/// Forget what the directory said about a retagged batch, in one hop, so the next lookup asks
/// again. Only the store: a sidecar and a lyrics tag are the user's own files. Every track is
/// attempted, one failure being no reason to leave the rest stale, and the first error comes back.
pub async fn forget_all(state: &AppState, tracks: Vec<LyricsKey>) -> Result<(), AppError> {
    let paths = Arc::clone(&state.paths);

    state
        .runtime
        .spawn_blocking(move || {
            let mut first_error = None;
            for track in &tracks {
                if let Err(e) = store::forget(&paths.lyrics_dir, track) {
                    first_error = first_error.or(Some(e));
                }
            }
            first_error.map_or(Ok(()), Err)
        })
        .await
        .map_err(AppError::io_source)?
}

/// Bumps [`AppState::playing_lyrics_changed`] for a change to these tracks' lyrics, if one plays.
pub(crate) fn reload_if_playing(state: &AppState, track_ids: &[i64]) {
    if is_playing_one_of(&state.player_state, track_ids) {
        state.playing_lyrics_changed.bump();
    }
}

/// A fresh directory pacer for `AppState` to hold, built here so the directory client is named
/// only behind this door.
#[must_use]
pub fn pacer() -> RequestPacer {
    tunebirch_net::services::net::lyrics_directory::pacer()
}

/// Hold the on-disk store to its bounds. Blocking; `tasks::lyrics_cache` owns the hop.
pub fn prune_store(paths: &Paths) -> Result<u32, AppError> {
    store::prune(&paths.lyrics_dir)
}

#[cfg(test)]
#[path = "tests/mod_tests.rs"]
mod tests;
