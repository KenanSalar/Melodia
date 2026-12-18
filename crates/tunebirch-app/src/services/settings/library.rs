//! The flag struct behind Settings ▸ Library.

use serde::{Deserialize, Serialize};

/// Three switches ship on because off is the surprising state. Unwatched folders go stale in a way
/// a user can't diagnose, the toggle surviving for a huge library's inotify budget; a star kept
/// only in the database is lost to a rebuild and invisible to other players; and an Artists grid
/// with no pictures is the first thing most people would notice missing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "nine independent settings.json keys, six of them one-shot markers; any grouping would be a container invented for the lint rather than one describing something"
)]
pub struct LibraryFlags {
    pub folder_watching_enabled: bool,
    /// Whether the artwork store has been brought inside its size bounds. The writer bounds new
    /// files only, `scanner::file_is_current` skipping unchanged ones, so the pass over the rest
    /// is one-shot and marked here, the store having no cheap way to say it was swept. A change to
    /// `store_image`'s bounds takes a new key, so every store is swept under it once.
    pub artwork_store_bounded: bool,
    /// Whether a star set here is written into the file's tag too. A switch, since it makes a
    /// click rewrite the file.
    pub write_ratings_to_tags: bool,
    /// Whether an artist with no picture is looked up on Deezer. A switch, since the artist's name
    /// leaves the machine.
    pub artist_images_online: bool,
    /// Whether the files' own ratings have been read in once, `file_is_current` skipping an
    /// unchanged file. Marked, since an unrated row can't be told from one the user cleared.
    pub ratings_imported_from_tags: bool,
    /// Whether the files' tags have been re-read since the ingest widened: the migrations seeded
    /// only what the database knew, and `file_is_current` never re-reads on its own.
    pub tags_backfilled: bool,
    /// Whether the FLACs read before the scan looked for a cue sheet inside a file have been
    /// probed for one, `file_is_current` never reading an unchanged file again.
    pub embedded_cues_probed: bool,
    /// Whether every rated M4A's file has been brought to its row's stars. Marked, since only
    /// reading each file could tell.
    pub m4a_ratings_backfilled: bool,
    /// Whether every WAV and AIFF a tag write broke the ID3 chunk of has been mended. Marked, since
    /// only reading each file's chunks could tell.
    pub iff_tags_repaired: bool,
}

impl Default for LibraryFlags {
    fn default() -> Self {
        Self {
            folder_watching_enabled: true,
            artwork_store_bounded: false,
            write_ratings_to_tags: true,
            artist_images_online: true,
            ratings_imported_from_tags: false,
            tags_backfilled: false,
            embedded_cues_probed: false,
            m4a_ratings_backfilled: false,
            iff_tags_repaired: false,
        }
    }
}
