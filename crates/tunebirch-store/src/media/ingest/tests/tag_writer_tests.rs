//! Tag-writer tests.
//!
//! The pure-`apply_edit` cases need nothing on disk. The round-trips copy a real
//! fixture out of `test-assets/` into a `TempDir` first — **never** write to the
//! checked-in asset, and note the assets deliberately do NOT live in
//! `crates/tunebirch/tests/fixtures/`: `headless.rs` beside it adds that directory as a
//! library folder and asserts `scanned == 1`, and the scan is recursive, so any audio
//! file added under it breaks that test.

use std::path::{Path, PathBuf};

use lofty::file::TaggedFileExt;
use lofty::prelude::{Accessor, ItemKey};
use lofty::tag::{ItemValue, Tag, TagItem, TagType};
use tempfile::TempDir;

use super::*;
use crate::media::ingest::cover_embed::cover_picture_from_path;
use crate::media::ingest::metadata::{TagScope, extract_metadata, read_tags};
use tunebirch_artwork::media::image::artwork;
use tunebirch_core::entities::credits::{CreditRole, ROLES, RoleCredit, RoleCredits};
use tunebirch_core::entities::genre::GenreList;
use tunebirch_core::error::AppError;
use tunebirch_testkit::{ASSETS_DIR, UNBOUNDED};

// ---------------------------------------------------------------- helpers

fn assets_dir() -> PathBuf {
    PathBuf::from(ASSETS_DIR)
}

/// Copy a checked-in fixture into `tmp` and hand back the working copy.
fn stage(tmp: &TempDir, name: &str) -> Result<PathBuf, AppError> {
    let src = assets_dir().join(name);
    let dst = tmp.path().join(name);
    std::fs::copy(&src, &dst)?;
    Ok(dst)
}

fn missing(what: &str) -> AppError {
    AppError::validation_msg(format!("missing {what}"))
}

/// Re-read a file's **primary** tag through the reader the writer now shares, so a fixture
/// whose extension lofty's own map misses re-reads here too.
fn read_primary(path: &Path) -> Result<Tag, AppError> {
    let tagged = read_tags(path, TagScope::Full)?;
    let tag = tagged.primary_tag().ok_or_else(|| missing("primary tag"))?.clone();
    Ok(tag)
}

fn text(tag: &Tag, key: ItemKey) -> Option<String> {
    tag.get_string(key).map(str::to_owned)
}

/// An edit that touches every field, so one call proves a whole container.
fn full_edit() -> TagEdit {
    TagEdit {
        title: FieldEdit::Set("New Title".into()),
        artist: FieldEdit::Set(ArtistCredit::from_name("New Artist")),
        album_artist: FieldEdit::Set(ArtistCredit::from_name("New Album Artist")),
        album: FieldEdit::Set("New Album".into()),
        genres: FieldEdit::Set(GenreList::from_name("Shoegaze")),
        year: FieldEdit::Set(2024),
        original_year: FieldEdit::Set(1999),
        track_number: FieldEdit::Set(7),
        disc_number: FieldEdit::Set(2),
        credits: FieldEdit::Set(RoleCreditEdit::whole(RoleCredits::new(vec![RoleCredit {
            role: CreditRole::Composer,
            name: "New Composer".into(),
            detail: String::new(),
        }]))),
        comment: FieldEdit::Set("New Comment".into()),
        bpm: FieldEdit::Set(128.0),
        lyrics: FieldEdit::Set("la la la".into()),
        artwork: ArtworkEdit::Keep,
        ..TagEdit::default()
    }
}

fn assert_full_edit_landed(tag: &Tag) -> Result<(), AppError> {
    assert_eq!(text(tag, ItemKey::TrackTitle).as_deref(), Some("New Title"));
    assert_eq!(text(tag, ItemKey::TrackArtist).as_deref(), Some("New Artist"));
    assert_eq!(text(tag, ItemKey::AlbumArtist).as_deref(), Some("New Album Artist"));
    assert_eq!(text(tag, ItemKey::AlbumTitle).as_deref(), Some("New Album"));
    assert_eq!(text(tag, ItemKey::Genre).as_deref(), Some("Shoegaze"));
    assert_eq!(text(tag, ItemKey::Composer).as_deref(), Some("New Composer"));
    assert_eq!(text(tag, ItemKey::Comment).as_deref(), Some("New Comment"));
    assert_eq!(tag.track(), Some(7));
    assert_eq!(tag.disk(), Some(2));

    let date = tag.date().ok_or_else(|| missing("date"))?;
    assert_eq!(date.year, 2024);

    let original = text(tag, ItemKey::OriginalReleaseDate).ok_or_else(|| missing("orig year"))?;
    assert!(original.starts_with("1999"), "original year should round-trip, got {original:?}");
    Ok(())
}

// ------------------------------------------------------- pure `apply_edit`

#[test]
fn default_edit_is_a_noop() {
    assert!(TagEdit::default().is_noop());
    assert!(!TagEdit { title: FieldEdit::Set("x".into()), ..TagEdit::default() }.is_noop());
    // Artwork alone is enough to make it real work.
    assert!(!TagEdit { artwork: ArtworkEdit::Remove, ..TagEdit::default() }.is_noop());
}

#[test]
fn keep_leaves_the_existing_value_alone() {
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.insert_text(ItemKey::TrackTitle, "Original".into());

    let unsupported = apply_edit(&mut tag, &TagEdit::default(), None);

    assert_eq!(unsupported, [] as [TagField; 0]);
    assert_eq!(text(&tag, ItemKey::TrackTitle).as_deref(), Some("Original"));
}

#[test]
fn clear_removes_the_key_rather_than_writing_an_empty_string() {
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.insert_text(ItemKey::TrackTitle, "Original".into());

    let edit = TagEdit { title: FieldEdit::Clear, ..TagEdit::default() };
    apply_edit(&mut tag, &edit, None);

    // Not `Some("")` — a ghost empty tag is exactly what we must not produce.
    assert_eq!(text(&tag, ItemKey::TrackTitle), None);
}

#[test]
fn a_year_only_edit_preserves_an_existing_month_and_day() -> Result<(), AppError> {
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.set_date(Timestamp { year: 2001, month: Some(6), day: Some(15), ..Timestamp::default() });

    let edit = TagEdit { year: FieldEdit::Set(2024), ..TagEdit::default() };
    apply_edit(&mut tag, &edit, None);

    let date = tag.date().ok_or_else(|| missing("date"))?;
    assert_eq!(date.year, 2024);
    assert_eq!(date.month, Some(6), "month must survive a year-only edit");
    assert_eq!(date.day, Some(15), "day must survive a year-only edit");
    Ok(())
}

#[test]
fn keep_leaves_replaygain_and_musicbrainz_keys_untouched() {
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.insert_text(ItemKey::ReplayGainTrackGain, "-6.50 dB".into());
    tag.insert_text(ItemKey::MusicBrainzRecordingId, "mbid-123".into());

    // A real edit to an unrelated field must not disturb them.
    let edit = TagEdit { title: FieldEdit::Set("New".into()), ..TagEdit::default() };
    apply_edit(&mut tag, &edit, None);

    assert_eq!(text(&tag, ItemKey::ReplayGainTrackGain).as_deref(), Some("-6.50 dB"));
    assert_eq!(text(&tag, ItemKey::MusicBrainzRecordingId).as_deref(), Some("mbid-123"));
}

#[test]
fn bpm_writes_the_integer_key_on_id3v2_and_the_decimal_key_on_vorbis() {
    // ID3v2 has TBPM (IntegerBpm) but NO plain `Bpm` mapping.
    let mut id3 = Tag::new(TagType::Id3v2);
    let unsupported =
        apply_edit(&mut id3, &TagEdit { bpm: FieldEdit::Set(128.5), ..TagEdit::default() }, None);
    assert!(
        unsupported.is_empty(),
        "BPM must not be reported unsupported on ID3v2 — IntegerBpm maps"
    );
    assert_eq!(text(&id3, ItemKey::IntegerBpm).as_deref(), Some("129"));

    // Vorbis has BPM but NO IntegerBpm mapping.
    let mut vorbis = Tag::new(TagType::VorbisComments);
    let unsupported = apply_edit(
        &mut vorbis,
        &TagEdit { bpm: FieldEdit::Set(128.5), ..TagEdit::default() },
        None,
    );
    assert_eq!(unsupported, [] as [TagField; 0]);
    assert_eq!(text(&vorbis, ItemKey::Bpm).as_deref(), Some("128.5"));
}

/// The integer and decimal keys must never disagree, and neither may ever carry
/// the literal string `"NaN"`.
///
/// `f64::clamp` does **not** absorb NaN — it compares `self < min` and
/// `self > max`, both false for NaN — so a `"nan"` typed into the dialog's BPM
/// field (which `str::parse::<f64>()` happily accepts) would otherwise render
/// straight into TBPM. MP4 is the tag type that maps *both* keys, so one tag
/// proves they agree.
#[test]
fn bpm_set_is_bounded_and_nan_safe() {
    for (input, expected) in
        [(f64::NAN, "0"), (-5.0, "0"), (1e9, "1000"), (f64::from(UNBOUNDED), "1000")]
    {
        let mut tag = Tag::new(TagType::Mp4Ilst);
        apply_edit(&mut tag, &TagEdit { bpm: FieldEdit::Set(input), ..TagEdit::default() }, None);

        assert_eq!(
            text(&tag, ItemKey::IntegerBpm).as_deref(),
            Some(expected),
            "IntegerBpm for {input}"
        );
        assert_eq!(
            text(&tag, ItemKey::Bpm).as_deref(),
            Some(expected),
            "the decimal key must carry the same bounded value as the integer one"
        );
    }
}

#[test]
fn clearing_bpm_removes_both_keys() {
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.insert_text(ItemKey::Bpm, "128.5".into());
    tag.insert_text(ItemKey::IntegerBpm, "128".into());

    apply_edit(&mut tag, &TagEdit { bpm: FieldEdit::Clear, ..TagEdit::default() }, None);

    assert_eq!(text(&tag, ItemKey::Bpm), None);
    assert_eq!(text(&tag, ItemKey::IntegerBpm), None);
}

#[test]
fn lyrics_key_is_chosen_by_tag_type() {
    // Vorbis: must be LYRICS (what Picard/foobar2000/MusicBee read), not
    // UNSYNCEDLYRICS — where no other player would look.
    let mut vorbis = Tag::new(TagType::VorbisComments);
    apply_edit(
        &mut vorbis,
        &TagEdit { lyrics: FieldEdit::Set("words".into()), ..TagEdit::default() },
        None,
    );
    assert_eq!(text(&vorbis, ItemKey::Lyrics).as_deref(), Some("words"));

    // ID3v2 has no `Lyrics` mapping at all — it must land in USLT.
    let mut id3 = Tag::new(TagType::Id3v2);
    let unsupported = apply_edit(
        &mut id3,
        &TagEdit { lyrics: FieldEdit::Set("words".into()), ..TagEdit::default() },
        None,
    );
    assert_eq!(unsupported, [] as [TagField; 0]);
    assert_eq!(text(&id3, ItemKey::UnsyncLyrics).as_deref(), Some("words"));
}

#[test]
fn clearing_lyrics_removes_both_keys() {
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.insert_text(ItemKey::Lyrics, "a".into());
    tag.insert_text(ItemKey::UnsyncLyrics, "b".into());

    apply_edit(&mut tag, &TagEdit { lyrics: FieldEdit::Clear, ..TagEdit::default() }, None);

    assert_eq!(text(&tag, ItemKey::Lyrics), None);
    assert_eq!(text(&tag, ItemKey::UnsyncLyrics), None);
}

/// A tag holding one lyrics entry under each `(key, text)`, in order, as a file with several
/// reads into lofty's generic tag.
fn lyrics_tag(tag_type: TagType, entries: &[(ItemKey, &str)]) -> Tag {
    let mut tag = Tag::new(tag_type);
    for &(key, entry) in entries {
        let pushed = tag.push(TagItem::new(key, ItemValue::Text(entry.to_owned())));
        assert!(pushed, "{key:?} has no home in {tag_type:?}, so the fixture is missing an entry");
    }
    tag
}

#[test]
fn every_lyrics_entry_is_read_by_key_and_then_in_tag_order() {
    let tag = lyrics_tag(
        TagType::VorbisComments,
        &[
            (ItemKey::Lyrics, "first"),
            (ItemKey::UnsyncLyrics, "unsynced"),
            (ItemKey::Lyrics, "second"),
        ],
    );

    assert_eq!(lyrics_entries(&tag), ["first", "second", "unsynced"]);
}

#[test]
fn a_blank_lyrics_entry_is_not_an_entry() {
    let tag =
        lyrics_tag(TagType::VorbisComments, &[(ItemKey::Lyrics, ""), (ItemKey::Lyrics, "words")]);

    assert_eq!(lyrics_entries(&tag), ["words"]);
}

/// The entries left after saving `new` over a tag holding one entry under `held_under`.
fn entries_after_saving_over(tag_type: TagType, held_under: ItemKey) -> Vec<String> {
    let mut tag = lyrics_tag(tag_type, &[(held_under, "old")]);
    apply_edit(
        &mut tag,
        &TagEdit { lyrics: FieldEdit::Set("new".into()), ..TagEdit::default() },
        None,
    );
    lyrics_entries(&tag)
}

#[test]
fn saving_lyrics_replaces_an_m4a_entry_read_under_the_other_key() {
    // A `©lyr` atom reads back as `Lyrics` where a save writes `UnsyncLyrics`, so clearing only
    // the key it writes leaves the old atom first.
    assert_eq!(entries_after_saving_over(TagType::Mp4Ilst, ItemKey::Lyrics), ["new"]);
}

#[test]
fn saving_lyrics_replaces_a_flac_entry_under_the_other_key() {
    assert_eq!(entries_after_saving_over(TagType::VorbisComments, ItemKey::UnsyncLyrics), ["new"]);
}

/// The dialog's single-selection Lyrics tab reads via `read_lyrics`, which must
/// see whatever `apply_edit` wrote — including on MP3, where lyrics land in
/// `USLT` (there is no `ID3v2` `Lyrics` mapping) and only the `UnsyncLyrics`
/// read finds them. A writer↔reader round-trip; neither half is meaningful
/// alone.
#[test]
fn read_lyrics_round_trips_on_flac_and_mp3() -> Result<(), AppError> {
    let tmp = TempDir::new()?;

    let flac = stage(&tmp, "silence.flac")?;
    apply_to_file(
        &flac,
        &TagEdit { lyrics: FieldEdit::Set("first line\nsecond line".into()), ..TagEdit::default() },
        None,
    )?;
    assert_eq!(read_lyrics(&flac)?, ["first line\nsecond line"]);

    let mp3 = stage(&tmp, "silence.mp3")?;
    apply_to_file(
        &mp3,
        &TagEdit { lyrics: FieldEdit::Set("mp3 lyrics".into()), ..TagEdit::default() },
        None,
    )?;
    assert_eq!(read_lyrics(&mp3)?, ["mp3 lyrics"]);

    Ok(())
}

// ------------------------------------------------- M4A: the `pic_type` trap

/// **The trap this whole module is shaped around.**
///
/// MP4 flattens every picture's `pic_type` to `Other` on read. A naive
/// `remove_picture_type(CoverFront)` therefore matches nothing, the tag ends up
/// holding `[old(Other), new(CoverFront)]`, both get written to `covr`, and on the
/// next read our own reader's "`CoverFront` > `CoverBack` > first available" fallback
/// picks up **the old cover**. Replace silently reverts.
///
/// This test fails against a `clear_front_cover` that only removes `CoverFront`.
#[test]
fn m4a_artwork_replace_actually_replaces() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = stage(&tmp, "silence-cover.m4a")?;
    let artwork_dir = tmp.path().join("artwork");
    std::fs::create_dir(&artwork_dir)?;

    // Sanity: the fixture really does start with an embedded cover, else the trap
    // couldn't manifest and this test would pass vacuously.
    let before = read_primary(&audio)?;
    assert_eq!(before.pictures().len(), 1, "fixture must carry exactly one embedded cover");
    let old_bytes = before.pictures()[0].data().to_vec();

    let new_cover = assets_dir().join("cover.jpg");
    let picture = cover_picture_from_path(&new_cover)?;
    let new_bytes = picture.data().to_vec();
    assert_ne!(old_bytes, new_bytes, "fixtures must differ, or nothing is proven");

    let edit = TagEdit { artwork: ArtworkEdit::Replace, ..TagEdit::default() };
    let written = apply_to_file(&audio, &edit, Some(&picture))?;
    assert_eq!(written.unsupported, [] as [TagField; 0]);

    // Exactly one picture — not the old one lingering beside the new one.
    let after = read_primary(&audio)?;
    assert_eq!(
        after.pictures().len(),
        1,
        "the old `Other`-typed cover must be gone, not merely joined by the new one"
    );
    assert_eq!(
        after.pictures()[0].data(),
        new_bytes.as_slice(),
        "the embedded cover must be the NEW image"
    );

    // And prove it end-to-end through the real reader, which is where the stale
    // cover would actually have surfaced.
    let cache = artwork::new_cover_cache();
    let meta = extract_metadata(&audio, &artwork_dir, &cache, false)?;
    let cached = meta.artwork_path.ok_or_else(|| missing("artwork_path"))?;
    let cached_bytes = std::fs::read(tmp.path().join(&cached))?;
    assert_eq!(
        cached_bytes, new_bytes,
        "find_and_cache_artwork must resolve to the new cover, not the stale one"
    );
    Ok(())
}

#[test]
fn m4a_artwork_remove_actually_removes() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = stage(&tmp, "silence-cover.m4a")?;

    let edit = TagEdit { artwork: ArtworkEdit::Remove, ..TagEdit::default() };
    apply_to_file(&audio, &edit, None)?;

    let after = read_primary(&audio)?;
    assert!(after.pictures().is_empty(), "Remove must clear the `Other`-typed cover MP4 gives us");
    Ok(())
}

/// A WebP cover must normalize to JPEG and **save**.
///
/// lofty's `Picture::from_reader` sniffs only PNG/JPEG/GIF/BMP/TIFF, so a WebP is
/// rejected outright — and even a format lofty *does* sniff (TIFF) would still be
/// refused by MP4's `covr` writer, which accepts only Gif/Jpeg/Png/Bmp. The
/// normalizer is what makes a WebP pick survivable at all, and M4A is the target
/// that proves it.
#[test]
fn m4a_accepts_a_webp_cover_by_normalizing_it_to_jpeg() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = stage(&tmp, "silence.m4a")?;

    let webp = assets_dir().join("cover.webp");
    // Raw lofty refuses the WebP outright — this is the thing being worked around.
    let raw = std::fs::File::open(&webp)?;
    let mut reader = std::io::BufReader::new(raw);
    assert!(
        lofty::picture::Picture::from_reader(&mut reader).is_err(),
        "precondition: lofty must reject a raw WebP, else this test proves nothing"
    );

    let picture = cover_picture_from_path(&webp)?;
    assert_eq!(
        picture.mime_type(),
        Some(&lofty::picture::MimeType::Jpeg),
        "a WebP must be re-encoded to JPEG"
    );

    let edit = TagEdit { artwork: ArtworkEdit::Replace, ..TagEdit::default() };
    // The assertion is simply that this does not error: an un-normalized WebP
    // would trip MP4's `FileEncodingError` here.
    apply_to_file(&audio, &edit, Some(&picture))?;

    let after = read_primary(&audio)?;
    assert_eq!(after.pictures().len(), 1);
    Ok(())
}

// -------------------------------------------------------- FLAC (Vorbis)

#[test]
fn flac_round_trips_a_full_edit_with_lyrics_under_the_lyrics_key() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = stage(&tmp, "silence.flac")?;

    let written = apply_to_file(&audio, &full_edit(), None)?;
    assert!(
        written.unsupported.is_empty(),
        "VorbisComments maps every field: {:?}",
        written.unsupported
    );

    let tag = read_primary(&audio)?;
    assert_eq!(tag.tag_type(), TagType::VorbisComments);
    assert_full_edit_landed(&tag)?;

    // The interop-critical part: LYRICS, not UNSYNCEDLYRICS.
    assert_eq!(text(&tag, ItemKey::Lyrics).as_deref(), Some("la la la"));
    // And BPM as the decimal key, which is the only one Vorbis maps.
    assert_eq!(text(&tag, ItemKey::Bpm).as_deref(), Some("128"));
    Ok(())
}

/// The `read_cover_art` trap: `apply_to_file` must parse WITH pictures, or
/// lofty's save rewrites the tag from a picture-less parse and silently deletes
/// every embedded image.
#[test]
fn an_embedded_picture_survives_an_edit_that_does_not_touch_artwork() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = stage(&tmp, "silence-cover.flac")?;

    let before = read_primary(&audio)?;
    assert_eq!(before.pictures().len(), 1, "fixture must carry a cover");
    let cover_bytes = before.pictures()[0].data().to_vec();

    // ArtworkEdit::Keep — we are editing text only.
    let edit = TagEdit { title: FieldEdit::Set("Retitled".into()), ..TagEdit::default() };
    apply_to_file(&audio, &edit, None)?;

    let after = read_primary(&audio)?;
    assert_eq!(after.pictures().len(), 1, "the embedded picture must survive a text-only edit");
    assert_eq!(after.pictures()[0].data(), cover_bytes.as_slice());
    Ok(())
}

// --------------------------------------------------------- MP3 (ID3v2)

#[test]
fn mp3_round_trips_a_full_edit_with_bpm_in_tbpm() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = stage(&tmp, "silence.mp3")?;

    let written = apply_to_file(&audio, &full_edit(), None)?;
    assert!(written.unsupported.is_empty(), "ID3v2 maps every field: {:?}", written.unsupported);

    let tag = read_primary(&audio)?;
    assert_eq!(tag.tag_type(), TagType::Id3v2);
    assert_full_edit_landed(&tag)?;

    // ID3v2 has no plain `Bpm` key — it must have gone to TBPM (IntegerBpm).
    assert_eq!(text(&tag, ItemKey::IntegerBpm).as_deref(), Some("128"));
    // And lyrics to USLT, since ID3v2 has no `Lyrics` mapping.
    assert_eq!(text(&tag, ItemKey::UnsyncLyrics).as_deref(), Some("la la la"));
    Ok(())
}

/// The writer and the reader must agree about where `ID3v2` keeps BPM.
///
/// `ItemKey::Bpm` has no `ID3v2` mapping, so the writer puts BPM in `TBPM`
/// (`IntegerBpm`). `extract_metadata` used to read `Bpm` alone, which meant a BPM
/// edit on an MP3 landed in the file correctly and then vanished from the app on
/// the next scan. This is the round-trip that pins the reader's fallback.
#[test]
fn an_mp3_bpm_edit_is_read_back_by_extract_metadata() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = stage(&tmp, "silence.mp3")?;

    let edit = TagEdit { bpm: FieldEdit::Set(128.0), ..TagEdit::default() };
    apply_to_file(&audio, &edit, None)?;

    let cache = artwork::new_cover_cache();
    let meta = extract_metadata(&audio, tmp.path(), &cache, true)?;
    assert_eq!(
        meta.bpm,
        Some(128.0),
        "the reader must fall back to IntegerBpm (TBPM), which is the only key ID3v2 maps"
    );
    Ok(())
}

/// An MP3 carrying **only** an `ID3v1` tag must get a fresh `ID3v2` tag.
///
/// This is why the writer targets `primary_tag_type()` and never `first_tag_mut()`:
/// `ID3v1`'s whole key set is eight items, so applying the edit there would silently
/// drop album-artist, composer, BPM and lyrics — half the user's work, with no
/// error.
#[test]
fn an_id3v1_only_mp3_gains_a_fresh_id3v2_tag_and_loses_nothing() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = stage(&tmp, "silence-id3v1.mp3")?;

    // Precondition: the fixture really has ID3v1 and no ID3v2, else this proves
    // nothing.
    let tagged = read_tags(&audio, TagScope::Full)?;
    assert!(tagged.tag(TagType::Id3v2).is_none(), "fixture must not already carry an ID3v2 tag");
    assert!(tagged.tag(TagType::Id3v1).is_some(), "fixture must carry an ID3v1 tag");

    let written = apply_to_file(&audio, &full_edit(), None)?;
    assert!(written.unsupported.is_empty(), "{:?}", written.unsupported);

    let tag = read_primary(&audio)?;
    assert_eq!(
        tag.tag_type(),
        TagType::Id3v2,
        "the edit must land in a fresh ID3v2 tag, not the ID3v1 one"
    );
    assert_full_edit_landed(&tag)?;

    // The four fields ID3v1 has no key for — the whole point of the fix.
    assert_eq!(text(&tag, ItemKey::AlbumArtist).as_deref(), Some("New Album Artist"));
    assert_eq!(text(&tag, ItemKey::Composer).as_deref(), Some("New Composer"));
    assert_eq!(text(&tag, ItemKey::IntegerBpm).as_deref(), Some("128"));
    assert_eq!(text(&tag, ItemKey::UnsyncLyrics).as_deref(), Some("la la la"));
    Ok(())
}

// ---------------------------------------------------------------- WAV

/// WAV's primary tag is **`ID3v2`**, not RIFF INFO.
///
/// It is tempting to read `RIFF_INFO_MAP` (no album-artist / disc / BPM / lyrics)
/// and expect a WAV edit to come back mostly-unsupported. It doesn't: `Id3v2Tag`
/// is writable in WAV, stored in an `ID3 ` chunk, and maps everything. The sparse
/// RIFF map is only reachable by explicitly targeting `TagType::RiffInfo` — which
/// this writer never does.
#[test]
fn wav_round_trips_a_full_edit_through_a_fresh_id3v2_tag() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = stage(&tmp, "silence.wav")?;

    let written = apply_to_file(&audio, &full_edit(), None)?;
    assert!(
        written.unsupported.is_empty(),
        "WAV's primary tag is ID3v2, which maps every field: {:?}",
        written.unsupported
    );

    let tag = read_primary(&audio)?;
    assert_eq!(tag.tag_type(), TagType::Id3v2);
    assert_full_edit_landed(&tag)?;
    Ok(())
}

// ------------------------------------------------- the other two containers
//
// FLAC and WAV prove the *key mappings* for VorbisComments and ID3v2, but a tag
// type says nothing about the container writer wrapped around it — OGG rewrites
// pages and AIFF writes an ID3 chunk, and those are separate code paths in lofty.
// These two cover the rest of what Tunebirch scans.

#[test]
fn ogg_round_trips_a_full_edit() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = stage(&tmp, "silence.ogg")?;

    let written = apply_to_file(&audio, &full_edit(), None)?;
    assert!(
        written.unsupported.is_empty(),
        "VorbisComments maps every field: {:?}",
        written.unsupported
    );

    let tag = read_primary(&audio)?;
    assert_eq!(tag.tag_type(), TagType::VorbisComments);
    assert_full_edit_landed(&tag)?;

    // Same Vorbis key choices as FLAC: LYRICS, and BPM as the decimal key.
    assert_eq!(text(&tag, ItemKey::Lyrics).as_deref(), Some("la la la"));
    assert_eq!(text(&tag, ItemKey::Bpm).as_deref(), Some("128"));
    Ok(())
}

/// `.oga` is the one extension we scan whose format lofty parses while its own map has no entry
/// for it, so every open of one resolves through the reader's header sniff. The scan already
/// read these; until the writer shared that opener, saving an edit to one failed as an unknown
/// format and so did the Lyrics tab.
#[test]
fn an_oga_round_trips_a_full_edit_despite_its_extension() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = tmp.path().join("quiet.oga");
    std::fs::copy(assets_dir().join("silence.ogg"), &audio)?;

    let written = apply_to_file(&audio, &full_edit(), None)?;
    assert!(
        written.unsupported.is_empty(),
        "VorbisComments maps every field: {:?}",
        written.unsupported
    );

    let tag = read_primary(&audio)?;
    assert_eq!(tag.tag_type(), TagType::VorbisComments);
    assert_full_edit_landed(&tag)?;
    assert_eq!(read_lyrics(&audio)?, ["la la la"]);
    Ok(())
}

/// `.aifc` rides along because it is a different FORM type reached through the same reader, and
/// a save that lost that distinction leaves a file the scan's strict re-read then rejects — the
/// shape the `.oga` bug had from the outside.
#[test]
fn aiff_and_aifc_round_trip_a_full_edit_through_id3v2() -> Result<(), AppError> {
    for fixture in ["silence.aiff", "silence.aifc"] {
        let tmp = TempDir::new()?;
        let audio = stage(&tmp, fixture)?;

        let written = apply_to_file(&audio, &full_edit(), None)?;
        assert!(
            written.unsupported.is_empty(),
            "{fixture}: AIFF's primary tag is ID3v2, which maps every field: {:?}",
            written.unsupported
        );

        let tag = read_primary(&audio)?;
        assert_eq!(
            tag.tag_type(),
            TagType::Id3v2,
            "{fixture}: not the sparse `AiffText` tag — the writer targets the primary type"
        );
        assert_full_edit_landed(&tag)?;
        assert_eq!(text(&tag, ItemKey::IntegerBpm).as_deref(), Some("128"), "{fixture}");
    }
    Ok(())
}

// ------------------------------------------- release tags and multi-value fields

/// The six release columns as they sit in the tag, in the order the dialog lists them.
fn release_texts(tag: &Tag) -> Vec<Option<String>> {
    [
        ItemKey::Label,
        ItemKey::CatalogNumber,
        ItemKey::Barcode,
        ItemKey::OriginalMediaType,
        ItemKey::MusicBrainzReleaseType,
        ItemKey::ReleaseCountry,
    ]
    .into_iter()
    .map(|key| text(tag, key))
    .collect()
}

fn released_tag() -> Tag {
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.insert_text(ItemKey::Label, "ECM".into());
    tag.insert_text(ItemKey::CatalogNumber, "ECM 1064".into());
    tag.insert_text(ItemKey::Barcode, "042281100420".into());
    tag.insert_text(ItemKey::OriginalMediaType, "CD".into());
    tag.insert_text(ItemKey::MusicBrainzReleaseType, "Album".into());
    tag.insert_text(ItemKey::ReleaseCountry, "DE".into());
    tag.insert_text(ItemKey::FlagCompilation, "1".into());
    tag
}

/// Every release field the dialog offers owes the user a way back to empty — the file half of the
/// same promise `queries::album::clear_release_tags` keeps on the row.
#[test]
fn every_release_field_can_be_cleared_out_of_the_file() {
    let mut tag = released_tag();

    let unsupported = apply_edit(
        &mut tag,
        &TagEdit {
            label: FieldEdit::Clear,
            catalog_number: FieldEdit::Clear,
            barcode: FieldEdit::Clear,
            media: FieldEdit::Clear,
            release_type: FieldEdit::Clear,
            release_country: FieldEdit::Clear,
            compilation: FieldEdit::Clear,
            ..TagEdit::default()
        },
        None,
    );

    assert_eq!(unsupported, [] as [TagField; 0]);
    assert_eq!(release_texts(&tag), vec![None; 6]);
    assert_eq!(text(&tag, ItemKey::FlagCompilation), None);
}

#[test]
fn a_release_field_set_lands_under_its_own_key() {
    let mut tag = Tag::new(TagType::VorbisComments);

    apply_edit(
        &mut tag,
        &TagEdit {
            label: FieldEdit::Set("ECM".into()),
            catalog_number: FieldEdit::Set("ECM 1064".into()),
            barcode: FieldEdit::Set("042281100420".into()),
            media: FieldEdit::Set("CD".into()),
            release_type: FieldEdit::Set("Album".into()),
            release_country: FieldEdit::Set("DE".into()),
            compilation: FieldEdit::Set(true),
            ..TagEdit::default()
        },
        None,
    );

    assert_eq!(
        release_texts(&tag),
        vec![
            Some("ECM".to_owned()),
            Some("ECM 1064".to_owned()),
            Some("042281100420".to_owned()),
            Some("CD".to_owned()),
            Some("Album".to_owned()),
            Some("DE".to_owned()),
        ]
    );
    assert_eq!(text(&tag, ItemKey::FlagCompilation).as_deref(), Some("1"));
}

/// The switch has no third state, so an un-ticked box arrives as `Set(false)` and has to remove
/// the tag rather than write a `0` every other reader would take as present.
#[test]
fn an_unticked_compilation_switch_removes_the_tag() {
    let mut tag = released_tag();

    apply_edit(
        &mut tag,
        &TagEdit { compilation: FieldEdit::Set(false), ..TagEdit::default() },
        None,
    );

    assert_eq!(text(&tag, ItemKey::FlagCompilation), None);
}

fn artists(tag: &Tag, key: ItemKey) -> Vec<String> {
    tag.get_strings(key).map(str::to_owned).collect()
}

/// **A credit of one name writes no list at all.** The list tag's absence is what says "this
/// string is one artist", so a one-entry list left behind by a credit the user reduced would keep
/// claiming the opposite — and the next scan would read the reduced credit back as two.
#[test]
fn a_credit_reduced_to_one_name_leaves_no_list_behind() {
    let mut tag = Tag::new(TagType::VorbisComments);
    apply_edit(
        &mut tag,
        &TagEdit {
            artist: FieldEdit::Set(ArtistCredit::from_tags(
                "Alice feat. Bob",
                &["Alice".to_owned(), "Bob".to_owned()],
            )),
            ..TagEdit::default()
        },
        None,
    );
    assert_eq!(artists(&tag, ItemKey::TrackArtists), vec!["Alice", "Bob"]);
    assert_eq!(text(&tag, ItemKey::TrackArtist).as_deref(), Some("Alice feat. Bob"));

    apply_edit(
        &mut tag,
        &TagEdit { artist: FieldEdit::Set(ArtistCredit::from_name("Alice")), ..TagEdit::default() },
        None,
    );

    assert_eq!(artists(&tag, ItemKey::TrackArtists), [] as [String; 0]);
    assert_eq!(text(&tag, ItemKey::TrackArtist).as_deref(), Some("Alice"));
}

#[test]
fn a_cleared_credit_takes_both_of_its_keys() {
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.insert_text(ItemKey::AlbumArtist, "Alice & Bob".into());
    tag.insert_text(ItemKey::AlbumArtists, "Alice".into());

    apply_edit(&mut tag, &TagEdit { album_artist: FieldEdit::Clear, ..TagEdit::default() }, None);

    assert_eq!(text(&tag, ItemKey::AlbumArtist), None);
    assert_eq!(artists(&tag, ItemKey::AlbumArtists), [] as [String; 0]);
}

/// One value per name, which is the multi-value form every reader understands — never the
/// `"; "`-joined single value other taggers write and `metadata::read_genres` merely tolerates.
#[test]
fn a_second_genre_is_written_as_a_second_value() {
    let mut tag = Tag::new(TagType::VorbisComments);

    apply_edit(
        &mut tag,
        &TagEdit {
            genres: FieldEdit::Set(GenreList::new(vec!["Rock".to_owned(), "Metal".to_owned()])),
            ..TagEdit::default()
        },
        None,
    );

    assert_eq!(artists(&tag, ItemKey::Genre), vec!["Rock", "Metal"]);
}

/// A performer's instrument travels inside the value, so the write and the read have to agree
/// about where the name ends.
#[test]
fn a_performers_instrument_survives_the_write() {
    let mut tag = Tag::new(TagType::VorbisComments);

    apply_edit(
        &mut tag,
        &TagEdit {
            credits: FieldEdit::Set(RoleCreditEdit::whole(RoleCredits::new(vec![RoleCredit {
                role: CreditRole::Performer,
                name: "Alice Monroe".into(),
                detail: "cello".into(),
            }]))),
            ..TagEdit::default()
        },
        None,
    );

    assert_eq!(text(&tag, ItemKey::Performer).as_deref(), Some("Alice Monroe (cello)"));
}

/// **Every key goes before one is written.** `release_timestamp` prefers `ReleaseDate`, so a file
/// carrying both that and `RecordingDate` would otherwise read back the year the edit never
/// touched — the edit landing under a key nothing reads first.
#[test]
fn a_year_edit_leaves_no_earlier_key_to_be_read_instead() {
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.insert_text(ItemKey::ReleaseDate, "1959".into());
    tag.insert_text(ItemKey::RecordingDate, "1958".into());

    apply_edit(&mut tag, &TagEdit { year: FieldEdit::Set(2024), ..TagEdit::default() }, None);

    assert_eq!(text(&tag, ItemKey::ReleaseDate), None);
    assert_eq!(text(&tag, ItemKey::RecordingDate).as_deref(), Some("2024"));
}

/// What an MP3 actually keeps of a role credit.
///
/// `ID3v2`'s one hole. `TMCL` reaches the generic tag on the way *in* and there is no key to put it
/// back through, so a performer credit is reported and dropped rather than written; the other nine
/// round-trip. Only a real file settles which, and a user losing a credit silently is the thing the
/// report exists to prevent.
#[test]
fn mp3_reports_the_roles_it_has_no_key_to_write() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = stage(&tmp, "silence.mp3")?;

    let every_role: Vec<RoleCredit> = ROLES
        .into_iter()
        .map(|role| RoleCredit { role, name: "Alice".into(), detail: String::new() })
        .collect();

    let written = apply_to_file(
        &audio,
        &TagEdit {
            credits: FieldEdit::Set(RoleCreditEdit::whole(RoleCredits::new(every_role))),
            ..TagEdit::default()
        },
        None,
    )?;

    // Sorted, since `ROLES` order is the list's own presentation choice and free to change.
    let mut reported: Vec<&str> =
        written.unsupported.iter().copied().map(TagField::as_db_str).collect();
    reported.sort_unstable();
    assert_eq!(reported, ["performer"]);

    let tag = read_primary(&audio)?;
    assert_eq!(text(&tag, ItemKey::Composer).as_deref(), Some("Alice"));
    assert_eq!(text(&tag, ItemKey::Conductor).as_deref(), Some("Alice"));
    assert_eq!(
        text(&tag, ItemKey::Producer).as_deref(),
        Some("Alice"),
        "TIPL is written, not just read"
    );
    assert_eq!(text(&tag, ItemKey::Performer), None, "reported, and genuinely not stored");
    Ok(())
}

/// FLAC is the format with no holes at all, which is what makes the `ID3v2` set above a property
/// of that format rather than of the writer.
#[test]
fn flac_writes_every_role_there_is() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio = stage(&tmp, "silence.flac")?;

    let every_role: Vec<RoleCredit> = ROLES
        .into_iter()
        .map(|role| RoleCredit { role, name: "Alice".into(), detail: String::new() })
        .collect();

    let written = apply_to_file(
        &audio,
        &TagEdit {
            credits: FieldEdit::Set(RoleCreditEdit::whole(RoleCredits::new(every_role))),
            ..TagEdit::default()
        },
        None,
    )?;

    assert!(written.unsupported.is_empty(), "{:?}", written.unsupported);
    assert_eq!(text(&read_primary(&audio)?, ItemKey::Performer).as_deref(), Some("Alice"));
    Ok(())
}

/// A tag write must not move bytes under a reader that already has the file open, and that reader
/// is usually a deck playing the track: an in-place rewrite shifts everything after the tag, and
/// what the decoder reads at its old offsets stops being the track. Renaming an edited copy over
/// it leaves the open handle on the file it opened.
#[test]
fn a_tag_write_leaves_a_reader_on_the_file_it_opened() -> Result<(), AppError> {
    use std::io::Read;

    let tmp = TempDir::new()?;
    let path = stage(&tmp, "silence.opus")?;
    let before = std::fs::read(&path)?;
    let mut opened_first = std::fs::File::open(&path)?;

    let edit = TagEdit { title: FieldEdit::Set("Edited".to_owned()), ..TagEdit::default() };
    apply_to_file(&path, &edit, None)?;

    let mut through_the_old_handle = Vec::new();
    opened_first.read_to_end(&mut through_the_old_handle)?;
    assert_eq!(through_the_old_handle, before, "a handle opened first keeps its own bytes");
    assert_ne!(std::fs::read(&path)?, before, "and the path holds the edited file");
    Ok(())
}

/// What the toast names the container, which is the half of an unsupported report the user reads.
///
/// Nothing else in the suite reads `WriteOutcome::format`. Every variant lofty ships today is
/// listed, so this is an equality rather than a sample.
///
/// What it cannot see: `FileType` is `#[non_exhaustive]` and nothing enumerates it at runtime, so
/// the `_ => None` arm is unreachable while that list stands and a variant added upstream would
/// fall through it silently. That is the arm's purpose — a vaguer message rather than a build that
/// cannot see the new format — but it means a new container owes a row here by hand.
#[test]
fn every_container_this_build_can_write_names_itself() {
    use lofty::file::FileType;

    let cases = [
        (FileType::Aac, Some("AAC")),
        (FileType::Aiff, Some("AIFF")),
        (FileType::Ape, Some("APE")),
        (FileType::Flac, Some("FLAC")),
        (FileType::Mpeg, Some("MP3")),
        (FileType::Mp4, Some("M4A")),
        (FileType::Mpc, Some("Musepack")),
        (FileType::Opus, Some("Opus")),
        (FileType::Vorbis, Some("Ogg Vorbis")),
        (FileType::Speex, Some("Speex")),
        (FileType::Wav, Some("WAV")),
        (FileType::WavPack, Some("WavPack")),
    ];

    for (file_type, expected) in cases {
        assert_eq!(format_name(file_type), expected, "{file_type:?}");
    }
    assert_eq!(format_name(FileType::Custom("Tracker")), Some("Tracker"), "a format lofty grew");
}

/// The clause a container this build cannot name still owes. It is the greppable half: a message
/// naming no format at all reads as a bug where a vaguer one reads as a container we do not know.
#[test]
fn a_container_this_build_cannot_name_is_still_described() {
    let clause = describe_unsupported(None, &[TagField::Credit(CreditRole::Performer)]);

    assert_eq!(clause, "this container has no key for performer");
    assert_eq!(
        describe_unsupported(Some("MP3"), &[TagField::Lyrics, TagField::Rating]),
        "MP3 has no key for lyrics, rating"
    );
}

/// `Tag::insert_text` used to succeed on `ID3v2` and write nothing for these two, so the dialog
/// reported a clean save and the file came back without them. The lofty bump taught its support
/// check the mapping the write conversion already had.
#[test]
fn mp3_round_trips_the_movement_pair_the_bump_taught_it() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let path = stage(&tmp, "silence.mp3")?;

    let edit = TagEdit {
        movement: FieldEdit::Set("Allegro".into()),
        movement_number: FieldEdit::Set(2),
        movement_total: FieldEdit::Set(4),
        ..TagEdit::default()
    };
    let written = apply_to_file(&path, &edit, None)?;

    assert_eq!(written.unsupported, vec![], "MP3 states a key for all three");
    assert_eq!(written.format, Some("MP3"));
    let tag = read_primary(&path)?;
    assert_eq!(text(&tag, ItemKey::Movement).as_deref(), Some("Allegro"));
    assert_eq!(text(&tag, ItemKey::MovementNumber).as_deref(), Some("2"));
    assert_eq!(text(&tag, ItemKey::MovementTotal).as_deref(), Some("4"));
    Ok(())
}

/// The tag in memory holds the stars whatever lofty's save then drops, so only a read of the file
/// shows they landed.
#[test]
fn an_m4a_keeps_the_stars_a_write_gives_it() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let path = stage(&tmp, "silence.m4a")?;

    apply_to_file(&path, &TagEdit { rating: FieldEdit::Set(4), ..TagEdit::default() }, None)?;

    assert_eq!(rating_tags::read_stars(&path)?, Some(4));
    Ok(())
}

// ---------------------------------------------------------- the audio check

/// `ogg` with a page holding no segments ahead of its last, the audio page, which takes the next
/// number. The format allows such a page; lofty's reader refuses one.
fn with_an_empty_page_ahead_of_the_audio(mut ogg: Vec<u8>) -> Result<Vec<u8>, AppError> {
    let audio_at =
        ogg.windows(4).rposition(|bytes| bytes == b"OggS").ok_or_else(|| missing("an Ogg page"))?;
    let mut empty = ogg[audio_at..audio_at + 26].to_vec();
    // No flags, the audio page's end of stream among them, and it ends no packet: granule -1.
    empty[5] = 0;
    empty[6..14].fill(0xFF);
    empty.push(0);
    tunebirch_testkit::restate_ogg_checksum(&mut empty);

    let numbered = ogg[audio_at + 18..audio_at + 22].first_chunk::<4>().copied();
    let sequence = u32::from_le_bytes(numbered.ok_or_else(|| missing("a page number"))?) + 1;
    ogg[audio_at + 18..audio_at + 22].copy_from_slice(&sequence.to_le_bytes());
    tunebirch_testkit::restate_ogg_checksum(&mut ogg[audio_at..]);
    ogg.splice(audio_at..audio_at, empty);
    Ok(ogg)
}

/// lofty rewrites an Ogg by copying its pages back until one fails to parse, and reports success,
/// so the copy here ends ahead of the audio.
#[test]
fn a_tag_write_whose_copy_would_play_differently_is_refused() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let path = stage(&tmp, "silence.ogg")?;
    let original = with_an_empty_page_ahead_of_the_audio(std::fs::read(&path)?)?;
    std::fs::write(&path, &original)?;

    let refused = apply_to_file(
        &path,
        &TagEdit { title: FieldEdit::Set("Kept".into()), ..TagEdit::default() },
        None,
    );

    assert!(matches!(refused, Err(AppError::Metadata { .. })), "{refused:?}");
    assert_eq!(std::fs::read(&path)?, original, "the file a refused write would have replaced");
    Ok(())
}
