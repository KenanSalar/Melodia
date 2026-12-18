//! What the view suites build their lists out of.
//!
//! `#[cfg(test)] pub(crate)`, as `tunebirch-app`'s `state::fixtures` is: nothing past this crate's
//! own tests reads it.

use std::path::PathBuf;
use std::sync::Arc;

use tunebirch_core::config::Paths;
use tunebirch_core::entities::album::AlbumStats;
use tunebirch_core::entities::track::TrackListRow;
use tunebirch_core::utils::needle::fold_needle;
use tunebirch_ui::TrackListRow as UiTrackListRow;

use crate::ui::paged_rows::{Keyset, ReadStamp};
use crate::ui::tracks::to_slint_track_list_row;
use crate::ui::util::StringPool;
use crate::ui::{row_match, track_sort};

/// Rooted nowhere: a fixture names its cover by absolute path, which resolves as it is.
pub(crate) fn unrooted_paths() -> Arc<Paths> {
    Arc::new(Paths::rooted_at(PathBuf::new()))
}

/// A track titled `title` with every other field empty, for a test to fill in the ones it reads.
pub(crate) fn track_row(id: i64, title: &str) -> TrackListRow {
    TrackListRow {
        id,
        title: title.to_owned(),
        artist: None,
        album_artist: None,
        album: None,
        genre: None,
        track_number: None,
        disc_number: None,
        year: None,
        duration_ms: 0,
        artwork_path: None,
        is_favorite: false,
        rating: 0,
        album_id: None,
        artist_id: None,
        genre_id: None,
        sort_key: None,
    }
}

/// An album whose year is the only field a test sets.
pub(crate) fn dated_album(year: Option<i32>) -> AlbumStats {
    AlbumStats {
        id: 1,
        name: "Kind of Blue".into(),
        sort_name: None,
        artist_id: 1,
        artist_name: "Miles Davis".into(),
        year,
        disc_count: None,
        is_compilation: false,
        musicbrainz_release_group_id: None,
        label: None,
        catalog_number: None,
        barcode: None,
        media: None,
        release_type: None,
        release_country: None,
        musicbrainz_id: None,
        artwork_path: None,
        track_count: 5,
        total_duration_ms: 2_733_000,
    }
}

/// Four tracks whose title order, 2 4 3 1, is neither their id order nor its reverse. `"ha"`
/// matches 2 and 3.
pub(crate) fn four_tracks() -> Vec<TrackListRow> {
    [(1, "delta"), (2, "alpha"), (3, "charlie"), (4, "bravo")]
        .into_iter()
        .map(|(id, title)| TrackListRow {
            sort_key: Some(title.to_owned()),
            ..track_row(id, title)
        })
        .collect()
}

/// What a Songs list shows of [`four_tracks`] under `needle`, by title in `dir`, every row seeded
/// so none is ever fetched.
pub(crate) fn track_keyset(needle: &str, dir: &str) -> Keyset<UiTrackListRow> {
    let tracks = four_tracks();
    let needle = fold_needle(needle);
    let shown: Vec<&TrackListRow> = track_sort::compute_track_order(&tracks, "title", dir)
        .into_iter()
        .map(|i| &tracks[i])
        .filter(|track| row_match::track_matches(track, &needle))
        .collect();
    let mut pool = StringPool::default();
    Keyset {
        ids: shown.iter().map(|track| track.id).collect(),
        seed: shown
            .iter()
            .map(|track| (track.id, to_slint_track_list_row(track, &mut pool)))
            .collect(),
        read: ReadStamp::now(),
    }
}
