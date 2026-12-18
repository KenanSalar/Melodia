use std::fs;
use std::slice;
use std::sync::atomic::{AtomicU32, Ordering};

use tempfile::TempDir;

use super::*;
use tunebirch_artwork::media::image::artwork::CoverCache;
use tunebirch_core::entities::artist::ArtistCredit;
use tunebirch_core::entities::scan::FileStamp;
use tunebirch_core::error::AppError;
use tunebirch_core::utils::audio_ext::AUDIO_EXTENSIONS;

fn create_test_files(dir: &Path, names: &[&str]) -> Result<(), AppError> {
    for name in names {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, b"fake audio")?;
    }
    Ok(())
}

/// Walks `dir` with nothing able to stop it, so a `None` is a defect rather than a cancel.
fn walk(dir: &Path) -> Result<Vec<PathBuf>, AppError> {
    collect_media_files(dir, &Unobserved)
        .map(|walk| (0..walk.files.len()).map(|i| walk.files.path_at(i).to_path_buf()).collect())
        .ok_or_else(|| AppError::validation_msg("a walk nothing cancelled came back stopped"))
}

/// `paths` as a walk would hold them, in this order.
fn walked_paths(paths: &[PathBuf]) -> WalkedPaths {
    let mut walked = WalkedPaths::default();
    for path in paths {
        walked.push(path);
    }
    walked
}

#[test]
fn collects_audio_files() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    create_test_files(
        tmp.path(),
        &["song.mp3", "track.flac", "audio.m4a", "clip.aac", "voice.ogg", "pcm.wav"],
    )?;
    let files = walk(tmp.path())?;
    assert_eq!(files.len(), 6);
    Ok(())
}

#[test]
fn ignores_non_audio_files() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    create_test_files(tmp.path(), &["song.mp3", "readme.txt", "cover.jpg", "doc.pdf"])?;
    let files = walk(tmp.path())?;
    assert_eq!(files.len(), 1);
    assert!(files[0].to_string_lossy().ends_with("song.mp3"));
    Ok(())
}

/// A sheet sent to the audio parse would be read, and counted, as a track of its own.
#[test]
fn a_cue_sheet_is_walked_as_a_sheet_and_never_as_audio() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    create_test_files(tmp.path(), &["album.flac", "album.cue", "other.CUE", "notes.txt"])?;
    let walk = collect_media_files(tmp.path(), &Unobserved)
        .ok_or_else(|| AppError::validation_msg("a walk nothing cancelled came back stopped"))?;

    let names = |paths: &WalkedPaths| {
        let mut names: Vec<String> = (0..paths.len())
            .filter_map(|i| paths.path_at(i).file_name()?.to_str().map(str::to_owned))
            .collect();
        names.sort_unstable();
        names
    };

    assert_eq!(names(&walk.files), ["album.flac"]);
    assert_eq!(names(&walk.sheets), ["album.cue", "other.CUE"]);
    Ok(())
}

#[test]
fn handles_empty_directory() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let files = walk(tmp.path())?;
    assert_eq!(files, [] as [PathBuf; 0]);
    Ok(())
}

#[test]
fn follows_nested_directories() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    create_test_files(tmp.path(), &["a/b/deep.flac", "top.mp3", "sub/track.ogg"])?;
    let files = walk(tmp.path())?;
    assert_eq!(files.len(), 3);
    Ok(())
}

#[test]
fn collects_all_supported_extensions() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let audio_files: Vec<String> =
        AUDIO_EXTENSIONS.iter().map(|ext| format!("file.{ext}")).collect();
    let names: Vec<&str> = audio_files.iter().map(std::string::String::as_str).collect();
    create_test_files(tmp.path(), &names)?;
    let files = walk(tmp.path())?;
    assert_eq!(files.len(), AUDIO_EXTENSIONS.len());
    Ok(())
}

/// The extension match is case-folded, so a library ripped on a system that
/// wrote `.FLAC` is collected, and a `.JPG` cover is still not.
#[test]
fn extension_match_is_case_insensitive() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    create_test_files(
        tmp.path(),
        &["Track.FLAC", "Song.Mp3", "clip.AAC", "cover.JPG", "notes.TXT"],
    )?;
    let mut names: Vec<String> = walk(tmp.path())?
        .iter()
        .filter_map(|p| p.file_name()?.to_str().map(str::to_owned))
        .collect();
    names.sort();
    assert_eq!(names, ["Song.Mp3", "Track.FLAC", "clip.AAC"]);
    Ok(())
}

// ── scan_files_parallel ──

/// Creates a minimal valid WAV file for scanner tests.
fn create_minimal_wav(path: &std::path::Path) -> Result<(), AppError> {
    let sample_rate: u32 = 44_100;
    let data_size: u32 = 4;
    let byte_rate = sample_rate * 2; // mono 16-bit
    let file_size = 36 + data_size;

    let mut buf = Vec::with_capacity(48);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&file_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // mono
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes()); // block align
    buf.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_size.to_le_bytes());
    buf.extend_from_slice(&[0u8; 4]);

    fs::write(path, &buf)?;
    Ok(())
}

fn test_cover_cache() -> CoverCache {
    tunebirch_artwork::media::image::artwork::new_cover_cache()
}

#[test]
fn scan_files_parallel_empty_returns_empty() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let artwork_dir = tmp.path().join("artwork");
    fs::create_dir(&artwork_dir)?;

    let result = scan_files_parallel(&[], &artwork_dir, &test_cover_cache(), &Unobserved);
    assert!(result.is_empty());
    Ok(())
}

/// A file nothing can parse still reaches the library, titled from its filename. The
/// formats with no tag reader at all (Matroska, CAF) arrive the same way, and a scan
/// that dropped them would leave a file sitting in a watched folder that the library
/// never mentions.
#[test]
fn scan_files_parallel_keeps_a_filename_row_for_unparseable_tags() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let artwork_dir = tmp.path().join("artwork");
    fs::create_dir(&artwork_dir)?;

    let bad_file = tmp.path().join("bad.mp3");
    fs::write(&bad_file, b"not valid audio")?;

    let files = vec![bad_file];
    let result = scan_files_parallel(&files, &artwork_dir, &test_cover_cache(), &Unobserved);

    let [scanned] = result.as_slice() else {
        return Err(AppError::validation_msg("the unparseable file produced no row"));
    };
    assert_eq!(scanned.metadata.title, "bad");
    assert_eq!(scanned.metadata.duration_ms, 0);
    assert_eq!(scanned.metadata.codec, None);
    assert_eq!(scanned.metadata.artist, ArtistCredit::default());
    Ok(())
}

/// The hash above the parse is what makes the fallback safe, so a file that can't be
/// read at all must still drop rather than arrive as an empty row.
#[test]
fn scan_files_parallel_drops_files_it_cannot_read() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let artwork_dir = tmp.path().join("artwork");
    fs::create_dir(&artwork_dir)?;

    let files = vec![tmp.path().join("gone.mp3")];
    let result = scan_files_parallel(&files, &artwork_dir, &test_cover_cache(), &Unobserved);
    assert!(result.is_empty());
    Ok(())
}

/// Counts the parse's progress reports.
struct ReadCounter(AtomicU32);

impl ScanObserver for ReadCounter {
    fn is_cancelled(&self) -> bool {
        false
    }

    fn read(&self, _done: u32, _file_name: &str) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn scan_files_parallel_reports_progress_to_its_observer() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let artwork_dir = tmp.path().join("artwork");
    fs::create_dir(&artwork_dir)?;

    // Create 10 valid WAV files to trigger a progress report (fires every 10)
    let mut files = Vec::new();
    for i in 0..10 {
        let path = tmp.path().join(format!("track_{i}.wav"));
        create_minimal_wav(&path)?;
        files.push(path);
    }

    let counter = ReadCounter(AtomicU32::new(0));
    scan_files_parallel(&files, &artwork_dir, &test_cover_cache(), &counter);

    // With 10 files, a report fires at file 10 (every 10 files)
    assert!(counter.0.load(Ordering::Relaxed) >= 1);
    Ok(())
}

/// Stopped before it starts.
struct Cancelled;

impl ScanObserver for Cancelled {
    fn is_cancelled(&self) -> bool {
        true
    }
}

/// A partial list read as the whole tree would purge every row the walk hadn't reached.
#[test]
fn a_cancelled_walk_answers_none_rather_than_a_partial_list() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    create_test_files(tmp.path(), &["a.mp3", "b.flac"])?;

    assert!(collect_media_files(tmp.path(), &Cancelled).is_none());
    Ok(())
}

/// The running counts the walk reports, in order.
#[derive(Default)]
struct FoundLog(std::sync::Mutex<Vec<u32>>);

impl ScanObserver for FoundLog {
    fn is_cancelled(&self) -> bool {
        false
    }

    fn found(&self, count: u32) {
        // Poisoned only by a panic that has already failed the test.
        if let Ok(mut counts) = self.0.lock() {
            counts.push(count);
        }
    }
}

#[test]
fn the_walk_counts_the_audio_files_it_finds_and_nothing_else() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    create_test_files(tmp.path(), &["a.mp3", "cover.jpg", "b.flac", "notes.txt", "c.ogg"])?;
    let log = FoundLog::default();

    collect_media_files(tmp.path(), &log);

    let counts = log.0.into_inner().map_err(|_| AppError::validation_msg("log poisoned"))?;
    assert_eq!(counts, [1, 2, 3]);
    Ok(())
}

/// A file a cancelled parse still read would be written by the chunk the cancel cut short, so
/// stopping costs more than the one transaction it promises.
#[test]
fn a_cancelled_parse_reads_nothing() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let artwork_dir = tmp.path().join("artwork");
    fs::create_dir(&artwork_dir)?;
    // Unparseable, so each would otherwise come back as a filename row.
    let file = tmp.path().join("unread.mp3");
    fs::write(&file, b"not valid audio")?;

    let result = scan_files_parallel(&[file], &artwork_dir, &test_cover_cache(), &Cancelled);

    assert!(result.is_empty());
    Ok(())
}

// ── file_is_current and the walk index (incremental-scan filter) ──

/// The row a scan would hold for `path` as it stands on disk.
fn row_for(path: &Path) -> Result<FileStamp, AppError> {
    let meta = std::fs::metadata(path)?;
    let size = i64::try_from(meta.len()).unwrap_or(i64::MAX);
    let mtime = crate::media::ingest::metadata::date_modified_from_metadata(&meta);
    Ok(FileStamp { file_size: Some(size), date_modified: mtime })
}

/// A row's path as the store spells it, which is what the index compares against.
fn stored(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn any_row() -> FileStamp {
    FileStamp { file_size: None, date_modified: None }
}

#[test]
fn a_file_with_no_row_is_read() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let f = tmp.path().join("a.wav");
    create_minimal_wav(&f)?;
    let index = WalkIndex::new(walked_paths(slice::from_ref(&f)), Vec::new());
    assert_eq!(index.changed(|_| true), [f]);
    Ok(())
}

#[test]
fn file_is_current_true_when_size_and_mtime_match() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let f = tmp.path().join("a.wav");
    create_minimal_wav(&f)?;
    assert!(file_is_current(&f, row_for(&f)?.borrowed()));
    Ok(())
}

#[test]
fn file_is_current_false_when_size_differs() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let f = tmp.path().join("a.wav");
    create_minimal_wav(&f)?;
    let mut row = row_for(&f)?;
    // Simulate a content edit: stored size no longer matches the file.
    row.file_size = row.file_size.map(|s| s + 1);
    assert!(!file_is_current(&f, row.borrowed()));
    Ok(())
}

#[test]
fn file_is_current_false_when_mtime_differs() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let f = tmp.path().join("a.wav");
    create_minimal_wav(&f)?;
    let mut row = row_for(&f)?;
    // Stored mtime no longer matches — e.g. tags were rewritten in place.
    row.date_modified = Some("1999-01-01T00:00:00Z".to_owned());
    assert!(!file_is_current(&f, row.borrowed()));
    Ok(())
}

/// The incremental filter leaves an unchanged file unread, so a row is checked against the walk.
/// Checked against what was parsed, a rescan with nothing new would purge the whole library. The
/// walk arrives unsorted and the rows in yet another order, the index owing both its own sort.
#[test]
fn only_a_row_the_walk_did_not_find_is_an_orphan() {
    let root = PathBuf::from("music");
    let (early, found, gone, late) =
        (root.join("a.mp3"), root.join("m.mp3"), root.join("n.mp3"), root.join("z.mp3"));
    let files = walked_paths(&[late.clone(), found.clone(), early.clone()]);
    let mut index = WalkIndex::new(files, Vec::new());

    for path in [&found, &gone, &late, &early] {
        index.add_row(stored(path), any_row());
    }

    assert_eq!(index.take_orphans(), [stored(&gone)]);
}

/// A directory the walk couldn't read says nothing about the files in it, and a row purged there
/// takes its rating and play count with it.
#[test]
fn a_row_under_a_path_the_walk_could_not_read_is_spared() {
    let root = PathBuf::from("music");
    let unreadable = root.join("locked");
    let inside = unreadable.join("a.mp3");
    let gone = root.join("gone.mp3");
    let mut index = WalkIndex::new(WalkedPaths::default(), vec![unreadable]);

    index.add_row(stored(&inside), any_row());
    index.add_row(stored(&gone), any_row());

    assert_eq!(index.take_orphans(), [stored(&gone)]);
}

/// A rescan reads only what moved on disk; a row the filter ignores is a launch that re-reads the
/// whole library.
#[test]
fn a_file_whose_row_matches_its_size_and_mtime_is_left_unread() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let (current, edited) = (tmp.path().join("a.wav"), tmp.path().join("b.wav"));
    create_minimal_wav(&current)?;
    create_minimal_wav(&edited)?;
    let mut index = WalkIndex::new(walked_paths(&[edited.clone(), current.clone()]), Vec::new());
    let mut edited_row = row_for(&edited)?;
    edited_row.file_size = edited_row.file_size.map(|size| size + 1);
    index.add_row(stored(&current), row_for(&current)?);
    index.add_row(stored(&edited), edited_row);

    let changed = index.changed(|_| true);

    assert_eq!(changed, [edited]);
    Ok(())
}

/// Every stamp's mtime is a span of one shared buffer, so a span pointing anywhere but at its own
/// row's text reads an unchanged file as edited, or an edited one as current.
#[test]
fn each_file_is_held_to_its_own_rows_mtime() -> Result<(), AppError> {
    use std::time::{Duration, SystemTime};

    let tmp = TempDir::new()?;
    let (older, newer) = (tmp.path().join("a.wav"), tmp.path().join("b.wav"));
    create_minimal_wav(&older)?;
    create_minimal_wav(&newer)?;
    let written = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    fs::File::options().write(true).open(&older)?.set_modified(written)?;
    let mut index = WalkIndex::new(walked_paths(&[older.clone(), newer.clone()]), Vec::new());
    index.add_row(stored(&older), row_for(&older)?);
    index.add_row(stored(&newer), row_for(&newer)?);

    let changed = index.changed(|_| true);

    assert_eq!(changed, Vec::<PathBuf>::new());
    Ok(())
}

/// The walk is sorted and searched by the stored string, `/` and `\` among its bytes, where a
/// path compares component by component. The two orders put these files the other way round, so
/// a sort by path leaves the search missing a row that is there and purging it.
#[test]
fn every_row_is_paired_when_path_order_and_string_order_disagree() {
    let root = PathBuf::from("music");
    let (nested, hyphenated) = (root.join("a").join("b.mp3"), root.join("a-b.mp3"));
    let files = walked_paths(&[nested.clone(), hyphenated.clone()]);
    let mut index = WalkIndex::new(files, Vec::new());

    index.add_row(stored(&nested), any_row());
    index.add_row(stored(&hyphenated), any_row());

    assert_eq!(index.take_orphans(), Vec::<String>::new());
}

/// The store compares paths byte for byte, so the walk has to sort the same way: folding case,
/// accents or numerals would order a file away from where the search looks for its row.
#[test]
fn every_row_is_paired_whatever_case_accent_or_numeral_its_name_carries() {
    let root = PathBuf::from("music");
    let names = ["Track 9.mp3", "ete.mp3", "track 1.mp3", "Été.mp3", "Track 10.mp3"];
    let files = walked_paths(&names.map(|name| root.join(name)));
    let mut index = WalkIndex::new(files, Vec::new());

    for name in ["Été.mp3", "Track 10.mp3", "track 1.mp3", "Track 9.mp3", "ete.mp3"] {
        index.add_row(stored(&root.join(name)), any_row());
    }

    assert_eq!(index.take_orphans(), Vec::<String>::new());
}

/// A file whose name only starts with a row's is a different file.
#[test]
fn a_row_whose_path_is_a_prefix_of_a_walked_file_is_an_orphan() {
    let root = PathBuf::from("music");
    let (walked, gone) = (root.join("song.mp3.flac"), root.join("song.mp3"));
    let mut index = WalkIndex::new(walked_paths(&[walked]), Vec::new());

    index.add_row(stored(&gone), any_row());

    assert_eq!(index.take_orphans(), [stored(&gone)]);
}

/// An unreadable directory spares what is inside it and nothing beside it, whatever its name
/// shares with a sibling's.
#[test]
fn a_row_beside_an_unreadable_directory_sharing_its_name_prefix_is_still_an_orphan() {
    let root = PathBuf::from("music");
    let gone = root.join("locked2").join("a.mp3");
    let unreadable = vec![root.join("locked")];
    let mut index = WalkIndex::new(WalkedPaths::default(), unreadable);

    index.add_row(stored(&gone), any_row());

    assert_eq!(index.take_orphans(), [stored(&gone)]);
}

/// The scan imports in the order this hands back, so files arriving in whatever order the
/// directory listed them land in the library in path order.
#[test]
fn new_files_are_read_in_path_order() {
    let root = PathBuf::from("music");
    let (a, m, z) = (root.join("a.mp3"), root.join("m.mp3"), root.join("z.mp3"));
    let files = walked_paths(&[z.clone(), a.clone(), m.clone()]);
    let index = WalkIndex::new(files, Vec::new());

    let changed = index.changed(|_| true);

    assert_eq!(changed, [a, m, z]);
}

/// A nested folder's files are walked with the outer folder's and left to that folder's own scan.
#[test]
fn a_file_the_keep_filter_refuses_is_left_unread_even_without_a_row() {
    let root = PathBuf::from("music");
    let (kept, refused) = (root.join("a.mp3"), root.join("nested").join("b.mp3"));
    let files = walked_paths(&[kept.clone(), refused.clone()]);
    let index = WalkIndex::new(files, Vec::new());

    let changed = index.changed(|file| file != refused);

    assert_eq!(changed, [kept]);
}

/// Two names that aren't valid UTF-8 can read back as the same string, which is all the store
/// keeps of either. One row then answers for both, and a file left without it is read again on
/// every launch.
#[cfg(target_os = "linux")]
#[test]
fn two_files_whose_names_read_back_alike_share_their_row() -> Result<(), AppError> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::time::{Duration, SystemTime};

    let tmp = TempDir::new()?;
    let first = tmp.path().join(OsStr::from_bytes(b"\xfe.mp3"));
    let second = tmp.path().join(OsStr::from_bytes(b"\xff.mp3"));
    let written = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    for path in [&first, &second] {
        fs::write(path, b"fake audio")?;
        fs::File::options().write(true).open(path)?.set_modified(written)?;
    }
    let files = walked_paths(&[second.clone(), first.clone()]);
    let mut index = WalkIndex::new(files, Vec::new());
    index.add_row(stored(&first), row_for(&first)?);

    let changed = index.changed(|_| true);

    assert_eq!(changed, Vec::<PathBuf>::new());
    Ok(())
}

// ── trash folders and kept-out files ──

/// Anything a file manager trashed under a library folder would come back as a track.
#[test]
fn the_walk_skips_a_trash_folder_below_its_root() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    create_test_files(
        tmp.path(),
        &["kept.mp3", ".Trash-1000/files/trashed.mp3", "Album/$RECYCLE.BIN/binned.mp3"],
    )?;

    let files = walk(tmp.path())?;

    assert_eq!(files, [tmp.path().join("kept.mp3")]);
    Ok(())
}

#[test]
fn a_root_named_like_a_trash_is_still_walked() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let root = tmp.path().join(".Trash");
    create_test_files(&root, &["song.mp3"])?;

    let files = walk(&root)?;

    assert_eq!(files, [root.join("song.mp3")]);
    Ok(())
}

/// Pruning every hidden folder would purge, history and all, the tracks of anyone who keeps music
/// under one.
#[test]
fn music_under_any_other_dot_folder_is_still_walked() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    create_test_files(tmp.path(), &[".hidden/song.mp3"])?;

    let files = walk(tmp.path())?;

    assert_eq!(files, [tmp.path().join(".hidden").join("song.mp3")]);
    Ok(())
}

#[test]
fn a_kept_out_file_that_matches_its_stamp_is_left_unread() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let spare = tmp.path().join("spare.wav");
    create_minimal_wav(&spare)?;
    let mut index = WalkIndex::new(walked_paths(slice::from_ref(&spare)), Vec::new());
    index.add_kept_out(&stored(&spare), row_for(&spare)?);

    let changed = index.changed(|_| true);

    assert_eq!(changed, [] as [PathBuf; 0]);
    Ok(())
}

#[test]
fn only_a_kept_out_file_the_walk_did_not_find_is_unwalked() {
    let root = PathBuf::from("music");
    let (found, gone) = (root.join("found.mp3"), root.join("gone.mp3"));
    let index = WalkIndex::new(walked_paths(slice::from_ref(&found)), Vec::new());

    let unwalked = index.unwalked([stored(&found), stored(&gone)]);

    assert_eq!(unwalked, [stored(&gone)]);
}

/// A directory the walk couldn't read says nothing about the kept-out files in it, and forgetting
/// them brings each back on the next scan that can.
#[test]
fn a_kept_out_file_under_a_path_the_walk_could_not_read_is_spared() {
    let root = PathBuf::from("music");
    let unreadable = root.join("locked");
    let (inside, gone) = (unreadable.join("spare.mp3"), root.join("gone.mp3"));
    let index = WalkIndex::new(WalkedPaths::default(), vec![unreadable]);

    let unwalked = index.unwalked([stored(&inside), stored(&gone)]);

    assert_eq!(unwalked, [stored(&gone)]);
}

// ── a file the walk missed while a tag write renamed its copy over it ──

/// Purged, a row the walk only missed would take its rating and play count with it.
#[test]
fn a_row_the_walk_missed_is_an_orphan_only_once_its_file_is_gone() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let (on_disk, gone, now_a_folder) =
        (tmp.path().join("a.mp3"), tmp.path().join("b.mp3"), tmp.path().join("c.mp3"));
    fs::write(&on_disk, b"fake audio")?;
    fs::create_dir(&now_a_folder)?;
    let mut index = WalkIndex::new(WalkedPaths::default(), Vec::new());
    for path in [&on_disk, &gone, &now_a_folder] {
        index.add_row(stored(path), any_row());
    }

    assert_eq!(index.take_orphans(), [stored(&gone), stored(&now_a_folder)]);
    Ok(())
}

#[test]
fn a_kept_out_file_the_walk_missed_is_unwalked_only_once_it_is_gone() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let (on_disk, gone) = (tmp.path().join("spare.mp3"), tmp.path().join("gone.mp3"));
    fs::write(&on_disk, b"fake audio")?;
    let index = WalkIndex::new(WalkedPaths::default(), Vec::new());

    let unwalked = index.unwalked([stored(&on_disk), stored(&gone)]);

    assert_eq!(unwalked, [stored(&gone)]);
    Ok(())
}

/// A hard link stands in for a disk that ignores case: two spellings one `stat` answers alike.
#[cfg(target_os = "linux")]
#[test]
fn a_row_whose_file_the_walk_found_under_another_spelling_is_an_orphan() -> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let (respelled, old) = (tmp.path().join("Song.mp3"), tmp.path().join("song.mp3"));
    fs::write(&respelled, b"fake audio")?;
    fs::hard_link(&respelled, &old)?;
    let mut index = WalkIndex::new(walked_paths(slice::from_ref(&respelled)), Vec::new());
    index.add_row(stored(&respelled), any_row());
    index.add_row(stored(&old), any_row());

    assert_eq!(index.take_orphans(), [stored(&old)]);
    Ok(())
}

/// Where the disk keeps case apart, the twin is another file.
#[cfg(target_os = "linux")]
#[test]
fn a_row_the_walk_missed_beside_its_case_twin_is_no_orphan_while_its_file_is_there()
-> Result<(), AppError> {
    let tmp = TempDir::new()?;
    let (twin, missed) = (tmp.path().join("Song.mp3"), tmp.path().join("song.mp3"));
    fs::write(&twin, b"fake audio")?;
    fs::write(&missed, b"other audio")?;
    let mut index = WalkIndex::new(walked_paths(slice::from_ref(&twin)), Vec::new());
    index.add_row(stored(&twin), any_row());
    index.add_row(stored(&missed), any_row());

    assert_eq!(index.take_orphans(), Vec::<String>::new());
    Ok(())
}
