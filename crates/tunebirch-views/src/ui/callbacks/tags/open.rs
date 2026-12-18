//! Opening the dialog: fetch what the selection says, fold it down to what it agrees on, and
//! record the baseline the commit diffs against.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use async_compat::Compat;
use slint::{
    ComponentHandle, Image, Model, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString, VecModel,
};

use crate::ui::callbacks::DialogClaim;
use crate::ui::util::{
    clamp_i64_to_i32, format_bit_depth, format_bitrate, format_channels, format_codec,
    format_sample_rate, format_size, len_as_i32, opt_shared,
};
use tunebirch_app::library;
use tunebirch_app::library::lyrics::LyricsKey;
use tunebirch_app::state::AppState;
use tunebirch_core::entities::album::ReleaseTagRow;
use tunebirch_core::entities::artist::{ArtistCredit, JOIN_PHRASES};
use tunebirch_core::entities::credits::RoleCredits;
use tunebirch_core::entities::cue::{CueTrack, SheetFile, SheetTrack};
use tunebirch_core::entities::genre::GenreList;
use tunebirch_core::entities::tags::{ArtworkEdit, FileTags, RoleCreditEdit};
use tunebirch_core::entities::track::TagEditRow;
use tunebirch_core::error::{AppError, describe};
use tunebirch_ui::{AppWindow, Dialog, Settings, TagEditor, TagLock};

use super::artwork::decode_cover_preview;
use super::credits::{rows_from_credit, write_credit_rows};
use super::fold::{bpm_key, common_by, common_str, common_value, fmt_bpm, fmt_int, int_key};
use super::form::{CREDIT_ALBUM_ARTIST, CREDIT_ARTIST, CREDIT_FIELD_COUNT, FormState, ListFields};
use super::lists::{common_roles, write_genre_rows, write_role_rows};
use super::session::TagSession;

/// `request-edit`: fetch rows (+ lyrics + cover for a single selection),
/// populate, and open the dialog on the next UI tick.
pub(super) fn wire_request_edit(
    te: &TagEditor,
    ui: &AppWindow,
    state: &AppState,
    session: &Rc<RefCell<TagSession>>,
) {
    let weak = ui.as_weak();
    let state = state.clone();
    let session = session.clone();
    te.on_request_edit(move |ids_model, tab| {
        let ids: Vec<i64> = ids_model.iter().map(i64::from).collect();
        if ids.is_empty() {
            return;
        }
        let Some(claim) = DialogClaim::take_from(&weak) else { return };
        let weak = weak.clone();
        let s = state.clone();
        let session = session.clone();
        let _ = slint::spawn_local(Compat::new(async move {
            let rows = match library::tags::get_tag_edit_rows(&s.db, &ids).await {
                Ok(rows) if !rows.is_empty() => rows,
                Ok(_) => return,
                Err(e) => {
                    log::warn!("tag edit fetch: {}", describe(&e));
                    return;
                }
            };
            let single = rows.len() == 1;
            let outside =
                or_logged(library::tags::get_tag_edit_outside(&s.db, &ids).await, "outside rows");
            let FileReads { tags: files, reads_cue_block } = read_files(&s, &rows, &outside).await;
            let lock = tag_lock(&rows, reads_cue_block);

            // Lyrics live in the file, and so does the authoritative credit, join rows seeded from
            // `artist_id` alone knowing only the first name. A multi-selection takes the database
            // instead, N file reads on the open path being what the row projection avoids, and so
            // does a cue sheet's track, its file's tags stating the whole disc. A track filed
            // outside the library has no join rows, so a selection reads it too, a sheet's track
            // as its sheet read over its image.
            let (lyrics, credits) = if single && !rows[0].is_sheet_track() {
                let file = files.get(&rows[0].id);
                let lyrics = file
                    .and_then(|tags| library::lyrics::best_tag_entry(&tags.lyrics))
                    .map_or_default(str::to_owned);
                (lyrics, vec![file.map_or_default(|tags| tags.credits.clone())])
            } else {
                let mut by_id =
                    or_logged(library::tags::get_tag_edit_credits(&s.db, &ids).await, "credits");
                by_id.extend(files.iter().map(|(&id, tags)| (id, tags.credits.clone())));
                (String::new(), by_row(&rows, &by_id))
            };

            // What the Now Playing panel would show for this track, which is the tag only when
            // nothing better exists. Offered rather than applied: writing it is a tag edit like
            // any other, so it goes through this dialog's own Save.
            let resident = if single {
                library::lyrics::resident_text(&s, LyricsKey::from(&rows[0]))
                    .await
                    .unwrap_or_else(|e| {
                        log::debug!("tag edit: no resident sheet: {}", describe(&e));
                        None
                    })
                    .filter(|text| text.trim() != lyrics.trim())
            } else {
                None
            };

            let cover = decode_first_cover(&s, &rows).await;

            // From the database, single selection included, as argued at
            // `library::tags::get_tag_edit_role_credits`, except for a track filed outside the
            // library, which has no join rows to read.
            let mut roles_by_id = or_logged(
                library::tags::get_tag_edit_role_credits(&s.db, &ids).await,
                "role credits",
            );
            let mut genres_by_id =
                or_logged(library::tags::get_tag_edit_genres(&s.db, &ids).await, "genres");

            // Release-level tags live on `albums`, so the Details tab reads them through the album
            // each selected track sits on, or off the file where it sits on none.
            let mut release = or_logged(
                library::tags::get_tag_edit_release_tags(&s.db, &ids).await,
                "release tags",
            );
            for (id, tags) in files.into_iter().filter(|(id, _)| outside.contains(id)) {
                roles_by_id.insert(id, tags.roles);
                genres_by_id.insert(id, tags.genres);
                if let Some(slot) =
                    ids.iter().position(|&asked| asked == id).and_then(|at| release.get_mut(at))
                {
                    *slot = tags.release;
                }
            }
            let roles: Vec<RoleCredits> = by_row(&rows, &roles_by_id);
            let genre_lists: Vec<GenreList> = by_row(&rows, &genres_by_id);

            let Some(ui) = weak.upgrade() else { return };
            if !claim.holds(&ui) {
                return;
            }
            populate(
                &ui,
                &session,
                Fetched {
                    rows,
                    lock,
                    credits,
                    roles,
                    genre_lists,
                    release,
                    lyrics,
                    resident,
                    cover,
                },
            );
            // After `populate`, which resets to Tags. Lyrics and Summary are unmounted over many
            // rows, so only a single selection may open on the tab asked for.
            if single {
                let te = ui.global::<TagEditor>();
                te.set_active_tab(tab.clamp(te.get_tab_tags(), te.get_tab_summary()));
            }
            ui.global::<Dialog>().set_open(true);
        }));
    });
}

/// The first cover among `rows`, decoded off the UI thread, a full-resolution source being able to
/// jank it.
async fn decode_first_cover(
    s: &AppState,
    rows: &[TagEditRow],
) -> Option<SharedPixelBuffer<Rgb8Pixel>> {
    let file = rows.iter().find_map(|r| {
        r.artwork_path.as_deref().filter(|p| !p.is_empty()).map(|p| s.paths.artwork_file(p))
    })?;
    s.runtime.spawn_blocking(move || decode_cover_preview(&file)).await.ok().flatten()
}

/// What an opening fetch answered, or its default with a line in the log.
///
/// A read error costs the dialog one field and nothing else: a form missing its genres is better
/// than no form at all, and the field stays at `Keep` because its baseline is what was shown.
fn or_logged<T: Default>(result: Result<T, AppError>, what: &str) -> T {
    result.unwrap_or_else(|e| {
        log::warn!("tag edit {what}: {}", describe(&e));
        T::default()
    })
}

/// What the dialog reads off disk for a selection.
#[derive(Default)]
struct FileReads {
    /// Each track's tags read off disk, by track id: the whole file a single selection opens on,
    /// and every track filed outside the library.
    tags: HashMap<i64, FileTags>,
    /// Whether a selected track's sheet is FLAC's native block, which holds no text to write.
    reads_cue_block: bool,
}

/// Reads off disk what `rows` holds nowhere else. Every image whose sheet is inside it is read
/// once, for whether that sheet can take an edit. A read that fails is logged and left to the
/// database's answer.
async fn read_files(s: &AppState, rows: &[TagEditRow], outside: &HashSet<i64>) -> FileReads {
    let single = rows.len() == 1;
    let sheet_tracks: Vec<i64> =
        rows.iter().filter(|row| row.is_sheet_track()).map(|row| row.id).collect();
    let mut sheets: HashMap<i64, SheetFile> = if sheet_tracks.is_empty() {
        HashMap::new()
    } else {
        let read = library::tags::get_tag_edit_sheets(&s.db, &sheet_tracks).await;
        let tracks: Vec<SheetTrack> = or_logged(read, "cue sheets");
        tracks.into_iter().map(|track| (track.id, track.sheet)).collect()
    };
    let mut wanted: Vec<(i64, FileRead)> = Vec::new();
    // Each image whose sheet is inside it, with the outside tracks whose tags it answers.
    let mut embedded: HashMap<PathBuf, Vec<(i64, CueTrack)>> = HashMap::new();
    for row in rows {
        let path = PathBuf::from(&row.file_path);
        let is_outside = outside.contains(&row.id);
        match (row.cue_track, sheets.remove(&row.id)) {
            (Some(track), Some(SheetFile::Embedded(_))) => {
                let tracks = embedded.entry(path).or_default();
                if is_outside {
                    tracks.push((row.id, track));
                }
            }
            (Some(track), Some(SheetFile::Cue(sheet))) if is_outside => {
                let read = FileRead::SheetTrack { sheet: sheet.into(), image: path, track };
                wanted.push((row.id, read));
            }
            (None, _) if single || is_outside => wanted.push((row.id, FileRead::Whole(path))),
            _ => {}
        }
    }
    if wanted.is_empty() && embedded.is_empty() {
        return FileReads::default();
    }
    let read = s.runtime.spawn_blocking(move || {
        let mut reads = FileReads::default();
        for (id, read) in wanted {
            match read.tags() {
                Ok(tags) => {
                    reads.tags.insert(id, tags);
                }
                Err(e) => {
                    log::warn!("tag edit: reading {}: {}", read.path().display(), describe(&e));
                }
            }
        }
        for (image, tracks) in embedded {
            let numbers: Vec<CueTrack> = tracks.iter().map(|&(_, track)| track).collect();
            match library::tags::read_embedded_sheet(&image, &numbers) {
                Ok(sheet) => {
                    reads.reads_cue_block |= !sheet.is_editable;
                    let ids = tracks.iter().map(|&(id, _)| id);
                    reads.tags.extend(ids.zip(sheet.tracks.into_iter().map(|(_, tags)| tags)));
                }
                Err(e) => {
                    log::warn!("tag edit: reading {}: {}", image.display(), describe(&e));
                }
            }
        }
        reads
    });
    read.await.unwrap_or_else(|e| {
        log::warn!("tag edit: the file read failed: {}", describe(&e));
        FileReads::default()
    })
}

/// The most restrictive lock a track of the selection asks for.
fn tag_lock(rows: &[TagEditRow], reads_cue_block: bool) -> TagLock {
    if rows.iter().any(TagEditRow::is_hidden_track) {
        TagLock::HiddenTrack
    } else if reads_cue_block {
        TagLock::CueBlock
    } else if rows.iter().any(TagEditRow::is_sheet_track) {
        TagLock::Sheet
    } else {
        TagLock::None
    }
}

/// Where the dialog reads one track's own tags.
enum FileRead {
    Whole(PathBuf),
    SheetTrack { sheet: PathBuf, image: PathBuf, track: CueTrack },
}

impl FileRead {
    fn tags(&self) -> Result<FileTags, AppError> {
        match self {
            Self::Whole(path) => library::tags::read_file_tags(path),
            Self::SheetTrack { sheet, image, track } => {
                library::tags::read_sheet_track_tags(sheet, image, *track)
            }
        }
    }

    fn path(&self) -> &Path {
        match self {
            Self::Whole(path) | Self::SheetTrack { image: path, .. } => path,
        }
    }
}

/// Line a by-id fetch up with `rows`, defaulting whatever it didn't answer for.
fn by_row<T: Clone + Default>(rows: &[TagEditRow], by_id: &HashMap<i64, T>) -> Vec<T> {
    rows.iter().map(|r| by_id.get(&r.id).cloned().unwrap_or_default()).collect()
}

/// The ‹multiple values› sentinel where the selection disagrees, the normal hint otherwise.
fn placeholder(disagrees: bool, sentinel: &SharedString) -> SharedString {
    if disagrees { sentinel.clone() } else { SharedString::default() }
}

/// Everything one open of the dialog fetched, before any of it reaches a property. The four
/// slices are per selected track and **parallel to `rows`**.
struct Fetched {
    rows: Vec<TagEditRow>,
    lock: TagLock,
    credits: Vec<(ArtistCredit, ArtistCredit)>,
    roles: Vec<RoleCredits>,
    genre_lists: Vec<GenreList>,
    release: Vec<ReleaseTagRow>,
    lyrics: String,
    resident: Option<String>,
    cover: Option<SharedPixelBuffer<Rgb8Pixel>>,
}

/// What every `field!` writes through: the global, the ‹multiple values› sentinel, and the
/// baseline being recorded.
struct Form<'a> {
    te: &'a TagEditor<'a>,
    sentinel: SharedString,
    originals: FormState,
}

/// Sets one field, its placeholder and its diff baseline. The leading field name pairs it with
/// `read_text_fields`, which reads the same name back, so the two can't drift as an index could.
macro_rules! field {
    ($form:expr, $name:ident, $val:expr, $set:ident, $set_ph:ident) => {{
        let (value, disagrees) = $val;
        $form.te.$set(SharedString::from(value.as_str()));
        $form.te.$set_ph(placeholder(disagrees, &$form.sentinel));
        $form.originals.text.$name = value;
    }};
}

/// A `TagEditRow` string column, folded to the value the whole selection agrees on.
macro_rules! shared {
    ($rows:expr, $field:ident) => {
        common_str($rows.iter().map(|r| r.$field.as_deref().unwrap_or_default()))
    };
}

/// A `TagEditRow` whole-number column, folded the same way.
macro_rules! int {
    ($rows:expr, $field:ident) => {
        common_by($rows.iter().map(|r| r.$field), int_key, fmt_int)
    };
}

/// A release-level column, read off the album the selection sits on rather than off `tracks`.
macro_rules! release {
    ($release:expr, $field:ident) => {
        common_str($release.iter().map(|r| r.$field.as_str()))
    };
}

/// Fill the `TagEditor` global from the fetched rows and record the snapshot.
fn populate(ui: &AppWindow, session: &RefCell<TagSession>, fetched: Fetched) {
    let Fetched { rows, lock, credits, roles, genre_lists, release, lyrics, resident, cover } =
        fetched;
    let te = ui.global::<TagEditor>();
    te.set_lock(lock);
    let mut form = Form {
        te: &te,
        sentinel: ui.global::<Settings>().invoke_tag_multiple_values(),
        originals: FormState::default(),
    };

    let tags = fill_tags_tab(&mut form, &rows, &credits, &genre_lists);
    let role_edit = fill_credits_tab(ui, &form, &roles);
    fill_details_tab(&mut form, &rows, &release);
    fill_lyrics_tab(&mut form, lyrics);

    finalize_populate(
        &te,
        session,
        &rows,
        Baseline {
            originals: form.originals,
            lists: ListFields { credits: tags.credits, genres: tags.genres, roles: role_edit },
            join_phrases: tags.join_phrases,
        },
        resident,
        cover,
    );
}

/// What the Tags tab hands the baseline beyond its text fields.
struct TagsTab {
    credits: [ArtistCredit; CREDIT_FIELD_COUNT],
    genres: GenreList,
    join_phrases: Vec<(String, String)>,
}

fn fill_tags_tab(
    form: &mut Form<'_>,
    rows: &[TagEditRow],
    credits: &[(ArtistCredit, ArtistCredit)],
    genre_lists: &[GenreList],
) -> TagsTab {
    let te = form.te;
    field!(
        form,
        title,
        common_str(rows.iter().map(|r| r.title.as_str())),
        set_title,
        set_title_placeholder
    );

    // The two credits. `common_value` decides the ‹multiple values› sentinel the way `common_str`
    // does, and the hint rides on the first row's own input rather than a field-wide placeholder.
    let mut phrases: Vec<(String, String)> = JOIN_PHRASES
        .iter()
        .map(|(label, rendered)| ((*label).to_owned(), (*rendered).to_owned()))
        .collect();
    let (artist, artist_disagrees) = common_value(credits.iter().map(|(a, _)| a));
    let (album_artist, album_artist_disagrees) = common_value(credits.iter().map(|(_, a)| a));
    let artist_rows = rows_from_credit(&artist, &mut phrases);
    let album_artist_rows = rows_from_credit(&album_artist, &mut phrases);

    te.set_join_phrases(ModelRc::new(VecModel::from(
        phrases.iter().map(|(label, _)| SharedString::from(label.as_str())).collect::<Vec<_>>(),
    )));
    write_credit_rows(te, CREDIT_ARTIST, artist_rows);
    write_credit_rows(te, CREDIT_ALBUM_ARTIST, album_artist_rows);
    te.set_artist_placeholder(placeholder(artist_disagrees, &form.sentinel));
    te.set_album_artist_placeholder(placeholder(album_artist_disagrees, &form.sentinel));
    te.set_artist_preview(opt_shared(artist.line()));
    te.set_album_artist_preview(opt_shared(album_artist.line()));
    field!(form, album, shared!(rows, album), set_album, set_album_placeholder);
    // The genre list, one row per name. The rows themselves are the baseline, so nothing is
    // recorded in `originals.text`.
    let (genres, genres_disagree) = common_value(genre_lists.iter());
    write_genre_rows(te, &genres);
    te.set_genre_placeholder(placeholder(genres_disagree, &form.sentinel));
    field!(form, year, int!(rows, year), set_year, set_year_placeholder);
    field!(
        form,
        original_year,
        int!(rows, original_year),
        set_original_year,
        set_original_year_placeholder
    );
    field!(
        form,
        track_number,
        int!(rows, track_number),
        set_track_number,
        set_track_number_placeholder
    );
    field!(
        form,
        track_total,
        int!(rows, track_total),
        set_track_total,
        set_track_total_placeholder
    );
    field!(
        form,
        disc_number,
        int!(rows, disc_number),
        set_disc_number,
        set_disc_number_placeholder
    );
    field!(form, disc_total, int!(rows, disc_total), set_disc_total, set_disc_total_placeholder);
    field!(form, comment, shared!(rows, comment), set_comment, set_comment_placeholder);
    field!(
        form,
        bpm,
        common_by(rows.iter().map(|r| r.bpm), bpm_key, fmt_bpm),
        set_bpm,
        set_bpm_placeholder
    );

    TagsTab { credits: [artist, album_artist], genres, join_phrases: phrases }
}

/// The role credits, a list of rows per role, with a sentinel per role: one selection can agree
/// on the composer and disagree on the producer. It rides the edit's own scope, a role the form
/// can't answer for being exactly the one that shows the hint.
fn fill_credits_tab(ui: &AppWindow, form: &Form<'_>, roles: &[RoleCredits]) -> RoleCreditEdit {
    let role_edit = common_roles(roles);
    write_role_rows(ui, role_edit.credits());
    form.te.set_role_placeholders(ModelRc::new(VecModel::from(
        role_edit
            .answered()
            .iter()
            .map(|answered| placeholder(!answered, &form.sentinel))
            .collect::<Vec<_>>(),
    )));
    role_edit
}

fn fill_details_tab(form: &mut Form<'_>, rows: &[TagEditRow], release: &[ReleaseTagRow]) {
    field!(form, subtitle, shared!(rows, subtitle), set_subtitle, set_subtitle_placeholder);
    field!(
        form,
        disc_subtitle,
        shared!(rows, disc_subtitle),
        set_disc_subtitle,
        set_disc_subtitle_placeholder
    );
    field!(form, grouping, shared!(rows, grouping), set_grouping, set_grouping_placeholder);
    field!(form, work, shared!(rows, work), set_work, set_work_placeholder);
    field!(form, movement, shared!(rows, movement), set_movement, set_movement_placeholder);
    field!(
        form,
        movement_number,
        int!(rows, movement_number),
        set_movement_number,
        set_movement_number_placeholder
    );
    field!(
        form,
        movement_total,
        int!(rows, movement_total),
        set_movement_total,
        set_movement_total_placeholder
    );
    field!(
        form,
        initial_key,
        shared!(rows, initial_key),
        set_initial_key,
        set_initial_key_placeholder
    );
    field!(form, mood, shared!(rows, mood), set_mood, set_mood_placeholder);
    field!(form, language, shared!(rows, language), set_language, set_language_placeholder);
    field!(form, isrc, shared!(rows, isrc), set_isrc, set_isrc_placeholder);
    field!(form, copyright, shared!(rows, copyright), set_copyright, set_copyright_placeholder);

    field!(form, label, release!(release, label), set_label, set_label_placeholder);
    field!(
        form,
        catalog_number,
        release!(release, catalog_number),
        set_catalog_number,
        set_catalog_number_placeholder
    );
    field!(form, barcode, release!(release, barcode), set_barcode, set_barcode_placeholder);
    field!(form, media, release!(release, media), set_media, set_media_placeholder);
    field!(
        form,
        release_type,
        release!(release, release_type),
        set_release_type,
        set_release_type_placeholder
    );
    field!(
        form,
        release_country,
        release!(release, release_country),
        set_release_country,
        set_release_country_placeholder
    );

    // A switch has no ‹multiple values› state to show, so a selection that disagrees starts off
    // and an untouched switch stays `Keep` — nothing is written unless the user moves it.
    form.originals.compilation = release.iter().all(|r| r.is_compilation) && !release.is_empty();
    form.te.set_compilation(form.originals.compilation);
}

/// Single selection only; multi mode leaves it "" ⇒ Keep.
fn fill_lyrics_tab(form: &mut Form<'_>, lyrics: String) {
    form.te.set_lyrics(SharedString::from(lyrics.as_str()));
    form.te.set_lyrics_placeholder(SharedString::default());
    form.originals.text.lyrics = lyrics;
}

/// Everything the commit diffs against, as it was the moment the dialog opened. `join_phrases`
/// rides with it, the picker list offered being part of what the user was shown.
struct Baseline {
    originals: FormState,
    lists: ListFields,
    join_phrases: Vec<(String, String)>,
}

/// Finish a `populate`: scalar flags, cover, Summary, and the session snapshot.
fn finalize_populate(
    te: &TagEditor,
    session: &RefCell<TagSession>,
    rows: &[TagEditRow],
    baseline: Baseline,
    resident: Option<String>,
    cover: Option<SharedPixelBuffer<Rgb8Pixel>>,
) {
    let single = rows.len() == 1;
    te.set_track_count(len_as_i32(rows.len()));
    te.set_track_id(match rows {
        [row] => clamp_i64_to_i32(row.id),
        _ => -1,
    });
    te.set_active_tab(te.get_tab_tags());
    te.set_has_resident_lyrics(resident.is_some());

    if let Some(buf) = cover {
        te.set_cover(Image::from_rgb8(buf));
        te.set_has_cover(true);
    } else {
        te.set_cover(Image::default());
        te.set_has_cover(false);
    }

    set_summary(te, single.then(|| &rows[0]));

    *session.borrow_mut() = TagSession {
        ids: rows.iter().map(|r| r.id).collect(),
        originals: baseline.originals,
        original_lists: baseline.lists,
        join_phrases: baseline.join_phrases,
        artwork: ArtworkEdit::Keep,
        picked: None,
        resident_lyrics: resident,
    };
}

/// Fills the read-only Summary from a single row, or blanks it over many, where the tab isn't
/// mounted but a stale single-selection value shouldn't linger.
fn set_summary(te: &TagEditor, row: Option<&TagEditRow>) {
    fn s(row: Option<&TagEditRow>, get: impl Fn(&TagEditRow) -> String) -> SharedString {
        opt_shared(row.map(get))
    }
    te.set_summary_path(s(row, |r| r.file_path.clone()));
    te.set_summary_codec(s(row, |r| r.codec.as_deref().map_or_default(format_codec)));
    te.set_summary_bitrate(s(row, |r| r.bitrate.map_or_default(format_bitrate)));
    te.set_summary_sample_rate(s(row, |r| r.sample_rate.map_or_default(format_sample_rate)));
    te.set_summary_bit_depth(s(row, |r| r.bit_depth.map_or_default(format_bit_depth)));
    te.set_summary_channels(s(row, |r| r.channels.map_or_default(format_channels)));
    te.set_summary_size(s(row, |r| r.file_size.map_or_default(format_size)));
    te.set_summary_duration(s(row, |r| crate::ui::tracks::format_duration_ms(r.duration_ms)));
    te.set_summary_modified(s(row, |r| r.date_modified.as_deref().unwrap_or_default().to_owned()));
    te.set_summary_hash(s(row, |r| r.file_hash.as_deref().unwrap_or_default().to_owned()));
}
