use super::{ParsedEntry, parse, serialize};
use tunebirch_core::entities::cue::CueTrack;
use tunebirch_core::entities::track::PlaylistExportRow;
use tunebirch_testkit::random_input::{Corpus, Sweep, UNCAPPED};

/// Another player's playlist: no `#PLAYLIST`, no `#TUNEBIRCH-HASH`, and comments of its own.
const FOREIGN_PLAYLIST: &str = "#EXTM3U
#EXTINF:181,Some Artist - Some Title
#EXTVLCOPT:network-caching=1000
/home/u/Music/song1.mp3
# a bare comment
/home/u/Music/song2.mp3
";

const ATTRIBUTED_EXTINF: &str = "#EXTM3U\n#EXTINF:213.7 tvg-id=\"x\",Artist - Title\n/m/a.mp3\n";

fn row(
    path: &str,
    hash: Option<&str>,
    title: &str,
    artist: Option<&str>,
    ms: i64,
) -> PlaylistExportRow {
    PlaylistExportRow {
        file_path: path.to_owned(),
        cue_track: None,
        file_hash: hash.map(ToOwned::to_owned),
        title: title.to_owned(),
        artist: artist.map(ToOwned::to_owned),
        duration_ms: ms,
    }
}

#[test]
fn serialize_emits_header_name_and_tags() {
    let tracks = [row("/music/Song.flac", Some("abc123"), "Get Lucky", Some("Daft Punk"), 248_000)];
    let text = serialize("Roadtrip", &tracks);

    assert!(text.starts_with("#EXTM3U\n"));
    assert!(text.contains("#PLAYLIST:Roadtrip\n"));
    assert!(text.contains("#EXTINF:248,Daft Punk - Get Lucky\n"));
    assert!(text.contains("#TUNEBIRCH-HASH:abc123\n"));
    assert!(text.contains("/music/Song.flac\n"));
    assert!(text.ends_with('\n'));
}

#[test]
fn serialize_omits_artist_and_hash_when_absent() {
    let tracks = [row("/music/Untitled.wav", None, "Untitled", None, 0)];
    let text = serialize("X", &tracks);

    // No artist => title only; unknown duration => -1; no hash line.
    assert!(text.contains("#EXTINF:-1,Untitled\n"));
    assert!(!text.contains("#TUNEBIRCH-HASH"));
    assert!(!text.contains(" - "));
}

#[test]
fn round_trip_preserves_path_hash_duration_and_name() {
    let tracks = [
        row("/m/a.flac", Some("HASHA"), "A", Some("Artist A"), 200_000),
        row("/m/b.flac", None, "B", None, 0),
    ];
    let parsed = parse(&serialize("My List", &tracks));

    assert_eq!(parsed.playlist_name.as_deref(), Some("My List"));
    assert_eq!(parsed.entries.len(), 2);

    assert_eq!(parsed.entries[0].path, "/m/a.flac");
    assert_eq!(parsed.entries[0].hash.as_deref(), Some("hasha")); // lowercased
    assert_eq!(parsed.entries[0].duration_secs, Some(200));
    assert_eq!(parsed.entries[0].display.as_deref(), Some("Artist A - A"));

    assert_eq!(parsed.entries[1].path, "/m/b.flac");
    assert_eq!(parsed.entries[1].hash, None);
    assert_eq!(parsed.entries[1].duration_secs, None); // -1 => None
}

#[test]
fn parse_tolerates_foreign_m3u_with_unknown_comments() {
    let parsed = parse(FOREIGN_PLAYLIST);

    assert_eq!(parsed.playlist_name, None);
    assert_eq!(parsed.entries.len(), 2);
    assert_eq!(parsed.entries[0].path, "/home/u/Music/song1.mp3");
    assert_eq!(parsed.entries[0].duration_secs, Some(181));
    assert_eq!(parsed.entries[0].hash, None);
    assert_eq!(parsed.entries[1].path, "/home/u/Music/song2.mp3");
    // The bare comment between the two paths must not attach to song2.
    assert_eq!(parsed.entries[1].display, None);
}

#[test]
fn parse_strips_leading_bom() {
    let text = "\u{FEFF}#EXTM3U\n#PLAYLIST:BOMmy\n/m/a.mp3\n";
    let parsed = parse(text);
    assert_eq!(parsed.playlist_name.as_deref(), Some("BOMmy"));
    assert_eq!(parsed.entries.len(), 1);
    assert_eq!(parsed.entries[0].path, "/m/a.mp3");
}

#[test]
fn parse_handles_crlf_line_endings() {
    let text = "#EXTM3U\r\n#PLAYLIST:CRLF\r\n#EXTINF:90,T\r\n/m/a.mp3\r\n";
    let parsed = parse(text);
    assert_eq!(parsed.playlist_name.as_deref(), Some("CRLF"));
    assert_eq!(parsed.entries.len(), 1);
    assert_eq!(parsed.entries[0].path, "/m/a.mp3");
    assert_eq!(parsed.entries[0].duration_secs, Some(90));
}

#[test]
fn parse_empty_and_header_only_yield_no_entries() {
    assert_eq!(parse("").entries, [] as [ParsedEntry; 0]);
    assert_eq!(parse("#EXTM3U\n").entries, [] as [ParsedEntry; 0]);
    assert_eq!(parse("\n\n   \n").entries, [] as [ParsedEntry; 0]);
}

#[test]
fn parse_extinf_with_float_and_attributes() {
    let parsed = parse(ATTRIBUTED_EXTINF);
    assert_eq!(parsed.entries.len(), 1);
    // Leading integer part is taken; float fraction and attributes ignored.
    assert_eq!(parsed.entries[0].duration_secs, Some(213));
    assert_eq!(parsed.entries[0].display.as_deref(), Some("Artist - Title"));
}

#[test]
fn parse_garbage_extinf_duration_is_none_not_panic() {
    let text = "#EXTM3U\n#EXTINF:notanumber,T\n/m/a.mp3\n";
    let parsed = parse(text);
    assert_eq!(parsed.entries.len(), 1);
    assert_eq!(parsed.entries[0].duration_secs, None);
    assert_eq!(parsed.entries[0].display.as_deref(), Some("T"));
}

#[test]
fn serialize_neutralizes_newlines_in_title() {
    let tracks = [row("/m/a.mp3", None, "Line1\nLine2", Some("Art\rist"), 1000)];
    let text = serialize("Na\nme", &tracks);
    // The #PLAYLIST and #EXTINF lines must each stay single-line.
    assert!(text.contains("#PLAYLIST:Na me\n"));
    assert!(text.contains("#EXTINF:1,Art ist - Line1 Line2\n"));
}

/// Track `number` of a cue sheet over `/m/disc.flac`, which every track of it names as its path.
fn cue_row(number: i64) -> PlaylistExportRow {
    PlaylistExportRow {
        cue_track: CueTrack::try_from(number).ok(),
        ..row("/m/disc.flac", Some("H"), "T", None, 1000)
    }
}

#[test]
fn a_cue_track_is_exported_with_its_number_above_its_path() {
    let text = serialize("X", &[cue_row(2)]);
    assert!(text.ends_with("#TUNEBIRCH-HASH:H\n#TUNEBIRCH-CUE-TRACK:2\n/m/disc.flac\n"), "{text}");
}

#[test]
fn a_whole_file_is_exported_with_no_number() {
    let text = serialize("X", &[row("/m/a.flac", None, "A", None, 1000)]);
    assert!(!text.contains("#TUNEBIRCH-CUE-TRACK"), "{text}");
}

#[test]
fn each_cue_track_reads_back_its_own_number() {
    let parsed =
        parse(&serialize("X", &[cue_row(0), cue_row(2), row("/m/a.flac", None, "A", None, 1000)]));

    let numbers: Vec<Option<u8>> =
        parsed.entries.iter().map(|entry| entry.cue_track.map(CueTrack::number)).collect();

    assert_eq!(numbers, [Some(0), Some(2), None]);
}

#[test]
fn a_cue_track_number_out_of_range_or_unread_names_the_whole_file() {
    for tag in ["#TUNEBIRCH-CUE-TRACK:100", "#TUNEBIRCH-CUE-TRACK:-1", "#TUNEBIRCH-CUE-TRACK:two"] {
        let parsed = parse(&format!("#EXTM3U\n{tag}\n/m/disc.flac\n"));
        assert_eq!(parsed.entries.first().map(|entry| entry.cue_track), Some(None), "{tag}");
    }
}

#[test]
fn no_playlist_file_panics_its_parse() {
    let exported = serialize(
        "Road\ntrip",
        &[
            row("/m/a.flac", Some("HASHA"), "A", Some("Artist A"), 200_000),
            cue_row(2),
            row("C:\\m\\b.mp3", None, "B", None, 0),
        ],
    );
    let corpus = Corpus {
        documents: &[FOREIGN_PLAYLIST, ATTRIBUTED_EXTINF, exported.as_str()],
        tokens: &[
            "#EXTM3U",
            "#EXTINF:",
            "#PLAYLIST:",
            "#TUNEBIRCH-HASH:",
            "#TUNEBIRCH-CUE-TRACK:",
            "#EXTVLCOPT:",
            "#",
            ",",
            " - ",
            ".",
            " tvg-id=\"x\"",
            "/m/a.mp3",
            "C:\\m\\a.mp3",
            "file:///m/a.mp3",
            "https://example.test/a.mp3",
            "\n",
            "\r\n",
        ],
        max_bytes: UNCAPPED,
    };

    Sweep::default().text(&corpus, |text| {
        parse(text);
    });
}
