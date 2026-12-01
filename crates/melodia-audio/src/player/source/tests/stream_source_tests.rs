use std::io::{self, Cursor, Read};
use std::num::{NonZeroUsize, TryFromIntError};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use melodia_testkit::random_input::{Corpus, RustLiteral, SplitMix64, Sweep};
use reqwest::Url;

use crate::player::source::audio::SourceFormat;
use crate::player::source::prebuffer::{PrebufferSource, StreamShared};
use crate::player::source::stream_decode::{LiveSource, MAX_READ_AHEAD};
use crate::player::source::stream_source::{
    ABANDON_POLL, PLAYLIST_GET, PREFETCH_FALLBACK_BYTES, PREFETCH_MAX_BYTES, PREFETCH_MIN_BYTES,
    PREFETCH_SECONDS, RECONNECT_ATTEMPTS, RECONNECT_MAX_DELAY, abandoned, codec_from_mime,
    codec_token, first_stream_url, is_playlist_content_type, is_playlist_url, prefetch_bytes,
    reconnect_delay, sleep_unless_abandoned, strip_titles,
};
use crate::player::source::tests::helpers::shape;

/// `Some(verdict)` when `raw` parsed, `None` when it didn't — so a typo in a test URL fails the
/// assertion instead of quietly satisfying a negative one.
fn playlist_verdict(raw: &str) -> Option<bool> {
    Url::parse(raw).ok().as_ref().map(is_playlist_url)
}

#[test]
fn playlist_extensions_are_recognised_case_insensitively() {
    for raw in [
        "http://example.test/stream.pls",
        "http://example.test/stream.M3U",
        "https://example.test/live.m3u8",
        "http://example.test/a.asx",
    ] {
        assert_eq!(playlist_verdict(raw), Some(true), "{raw} should read as a playlist");
    }
}

/// A mount routinely carries a session parameter after its name, so the query must not be part of
/// what the extension is read off.
#[test]
fn a_query_string_does_not_hide_the_extension() {
    assert_eq!(playlist_verdict("http://example.test/stream.pls?token=abc"), Some(true));
    assert_eq!(playlist_verdict("http://example.test/stream.mp3?file=x.pls"), Some(false));
}

#[test]
fn an_audio_mount_is_not_a_playlist() {
    for raw in [
        "http://example.test/stream.mp3",
        "http://example.test/stream",
        "http://example.test/",
        "http://example.test/live/aac",
    ] {
        assert_eq!(playlist_verdict(raw), Some(false), "{raw} should not read as a playlist");
    }
}

#[test]
fn playlist_content_types_are_recognised_with_and_without_parameters() {
    assert!(is_playlist_content_type("audio/x-scpls"));
    assert!(is_playlist_content_type("AUDIO/X-MPEGURL"));
    assert!(is_playlist_content_type("application/vnd.apple.mpegurl; charset=utf-8"));
    assert!(!is_playlist_content_type("audio/mpeg"));
    assert!(!is_playlist_content_type("application/ogg"));
}

const PLS_BODY: &str = "[playlist]\r\n\
                        NumberOfEntries=2\r\n\
                        File1=http://example.test/live.mp3\r\n\
                        Title1=Example FM\r\n\
                        File2=http://backup.test/live.mp3\r\n";

const M3U_BODY: &str = "#EXTM3U\n\n#EXTINF:-1,Example FM\nhttp://example.test/live.mp3\n";

const ASX_BODY: &str = "<ASX version=\"3.0\">\n  <Entry>\n    \
                        <Ref href=\"http://example.test/live.mp3\" />\n  </Entry>\n</ASX>";

#[test]
fn a_pls_body_yields_its_first_entry() {
    assert_eq!(first_stream_url(PLS_BODY).as_deref(), Some("http://example.test/live.mp3"));
}

#[test]
fn an_m3u_body_skips_comments_and_blank_lines() {
    assert_eq!(first_stream_url(M3U_BODY).as_deref(), Some("http://example.test/live.mp3"));
}

#[test]
fn an_asx_body_yields_the_first_href() {
    assert_eq!(first_stream_url(ASX_BODY).as_deref(), Some("http://example.test/live.mp3"));
}

#[test]
fn a_single_quoted_href_works_too() {
    let body = "<Ref href='https://example.test/live.aac'/>";

    assert_eq!(first_stream_url(body).as_deref(), Some("https://example.test/live.aac"));
}

/// A query string puts an `=` in a line that is already a whole URL, which reads as a `.pls`
/// key/value pair. Falling through to the whole line is what recovers it.
#[test]
fn a_bare_url_carrying_a_query_string_is_not_read_as_a_key_value_pair() {
    let body = "#EXTM3U\nhttp://example.test/live.mp3?token=abc123\n";

    assert_eq!(
        first_stream_url(body).as_deref(),
        Some("http://example.test/live.mp3?token=abc123")
    );
}

/// And the `.pls` reading still wins where it should: `split_once` cuts at the *first* `=`, so a
/// station URL with its own query survives on the right-hand side.
#[test]
fn a_pls_entry_keeps_its_own_query_string() {
    let body = "[playlist]\nFile1=http://example.test/live.mp3?token=abc123\n";

    assert_eq!(
        first_stream_url(body).as_deref(),
        Some("http://example.test/live.mp3?token=abc123")
    );
}

/// Foreign exporters write a BOM, and the first line is exactly the one that has to survive it.
#[test]
fn a_leading_byte_order_mark_is_stripped() {
    let body = "\u{FEFF}http://example.test/live.mp3\n";

    assert_eq!(first_stream_url(body).as_deref(), Some("http://example.test/live.mp3"));
}

#[test]
fn a_playlist_naming_nothing_playable_yields_none() {
    assert_eq!(first_stream_url(""), None);
    assert_eq!(first_stream_url("#EXTM3U\n#EXTINF:-1,Nothing\n"), None);
    assert_eq!(first_stream_url("[playlist]\nNumberOfEntries=0\n"), None);
    // A relative path is a track playlist, not a station one, and this player cannot open it.
    assert_eq!(first_stream_url("../music/track.mp3\n"), None);
}

/// A content type is the station's text as much as the body is, so the two share a corpus.
#[test]
fn no_station_playlist_or_content_type_panics_its_reading() -> Result<(), TryFromIntError> {
    let corpus = Corpus {
        documents: &[
            PLS_BODY,
            M3U_BODY,
            ASX_BODY,
            "<Ref href='https://example.test/live.aac'/>",
            "\u{FEFF}http://example.test/live.mp3?token=abc123\n",
            "audio/x-scpls",
            "application/vnd.apple.mpegurl; charset=utf-8",
            "audio/mpeg",
        ],
        tokens: &[
            "[playlist]",
            "File1=",
            "<ref href=",
            "href=",
            "\"",
            "'",
            "=",
            "#EXTM3U",
            "http://example.test/live.mp3",
            "\r\n",
            ";",
        ],
        max_len: usize::try_from(PLAYLIST_GET.max_bytes)?,
    };

    Sweep::default().text(&corpus, |text| {
        first_stream_url(text);
        is_playlist_content_type(text);
        codec_from_mime(Some(text));
    });
    Ok(())
}

/// The whole budget, written out, and then past it. The last rung lands exactly on
/// [`RECONNECT_MAX_DELAY`], so the cap clamps nothing today and only starts doing work if the
/// attempt count rises — which is why both constants are pinned here rather than the shape they
/// happen to make.
#[test]
fn the_backoff_grows_to_its_cap_and_then_gives_up() {
    let ladder: Vec<Option<u64>> = (0..RECONNECT_ATTEMPTS)
        .map(|attempt| reconnect_delay(attempt).map(|delay| delay.as_secs()))
        .collect();

    assert_eq!(ladder, vec![Some(1), Some(2), Some(4), Some(8), Some(16)], "the whole budget");
    assert_eq!(
        reconnect_delay(RECONNECT_ATTEMPTS - 1),
        Some(RECONNECT_MAX_DELAY),
        "and its last rung is the cap",
    );
    assert_eq!(reconnect_delay(RECONNECT_ATTEMPTS), None, "a station gone for good is left alone");
    assert_eq!(reconnect_delay(u32::MAX), None, "and stays left alone");
}

/// A ring nobody is reading is a socket nobody is listening to. The delay is served in
/// [`ABANDON_POLL`] slices so a dropped source is noticed within one of them rather than after the
/// whole wait, which at the top of the ladder is sixteen seconds of holding a connection open for
/// a station the user has already left.
#[test]
fn a_reconnect_wait_gives_up_as_soon_as_the_source_is_dropped() {
    let shared = StreamShared::new();
    let (source, _writer) =
        PrebufferSource::new(shared.clone(), shape(2, 48_000), SourceFormat::F32);
    drop(source);
    let wait = ABANDON_POLL * 40;

    let started = std::time::Instant::now();
    let carry_on = sleep_unless_abandoned(&shared, wait);

    assert!(!carry_on, "the source is gone, so there is nothing to reconnect for");
    // Half the wait rather than a slice of it: what this has to tell apart is a poll from serving
    // the whole delay, and the unpolled version takes all of it.
    assert!(started.elapsed() < wait / 2, "and it did not serve the wait out first");
}

/// Zero is the arm the loop never enters, so the trailing check is the only thing that can answer
/// it — and that check is also what catches a source dropped during the final slice, which no
/// amount of polling ahead of the sleep would see.
#[test]
fn a_wait_with_nothing_left_to_serve_still_reports_the_source() {
    let live = StreamShared::new();
    assert!(sleep_unless_abandoned(&live, Duration::ZERO));

    let dropped = StreamShared::new();
    let (source, _writer) =
        PrebufferSource::new(dropped.clone(), shape(2, 48_000), SourceFormat::F32);
    drop(source);
    assert!(!sleep_unless_abandoned(&dropped, Duration::ZERO));
}

/// A reopen against a dead network can hold its request open far longer than any backoff step, so
/// the feed loop races it against this and a station stopped mid-outage closes the socket now.
/// Dropped after the wait began, so a check made once up front can't pass for the poll.
#[tokio::test(start_paused = true)]
async fn a_source_dropped_while_a_reopen_is_in_flight_is_noticed_within_a_poll() {
    let shared = StreamShared::new();
    let (source, _writer) =
        PrebufferSource::new(shared.clone(), shape(2, 48_000), SourceFormat::F32);
    let reopen = tokio::spawn(async move { abandoned(&shared).await });
    tokio::time::sleep(RECONNECT_MAX_DELAY).await;

    drop(source);
    let noticed = tokio::time::timeout(ABANDON_POLL * 2, reopen).await;

    assert!(matches!(noticed, Ok(Ok(()))), "the reopen outlived the station it was for");
}

#[tokio::test(start_paused = true)]
async fn a_live_source_never_abandons_its_reopen() {
    let shared = StreamShared::new();
    let (_source, _writer) =
        PrebufferSource::new(shared.clone(), shape(2, 48_000), SourceFormat::F32);

    let noticed = tokio::time::timeout(RECONNECT_MAX_DELAY, abandoned(&shared)).await;

    assert!(noticed.is_err(), "a reopen for a station still playing was given up");
}

/// Building the decoder probes the container by *reading*, and `StreamDownload`'s reader parks the
/// calling thread until its downloader task delivers bytes. That task needs a worker, and the
/// runtime has two, so a probe on one takes half the runtime hostage and two stations take all of
/// it. Nothing reports it: the connect simply never returns, so it is pinned by reading the source
/// rather than by a test that would have to hang to fail.
#[test]
fn the_decoder_probe_is_built_on_the_blocking_pool() {
    const SOURCE: &str = include_str!("../stream_source.rs");
    const OPEN: &str = "StreamDecoder::open";
    const HANDOFF: &str = "spawn_blocking";

    let sites: Vec<usize> = SOURCE.match_indices(OPEN).map(|(at, _)| at).collect();
    assert!(!sites.is_empty(), "`{OPEN}` left stream_source.rs, so this pin reads nothing");

    for at in sites {
        let ahead = SOURCE.get(..at).unwrap_or_default();
        // The nearest `spawn_blocking` behind it, with nothing between them that could have ended
        // the statement it would have to be an argument of.
        let handed_off = ahead.rfind(HANDOFF).is_some_and(|from| !ahead[from..].contains(';'));
        assert!(
            handed_off,
            "the probe at byte {at} is not inside a `{HANDOFF}` closure, so it runs on a worker \
             and deadlocks against the download that would satisfy it"
        );
    }
}

/// A station that states no usable bitrate gets the fallback rather than a figure derived from a
/// zero, which the directory reports for a large share of live stations.
#[test]
fn a_station_with_no_stated_bitrate_prefetches_the_fallback() {
    assert_eq!(prefetch_bytes(None), PREFETCH_FALLBACK_BYTES);
    assert_eq!(prefetch_bytes(Some(0)), PREFETCH_FALLBACK_BYTES);
}

/// Both ends of the derived figure, worked against the constants rather than round numbers: the
/// floor is what stops a thin stream stuttering through its first seconds, the ceiling what stops
/// a fat one taking noticeably long to start, and between them the answer is
/// [`PREFETCH_SECONDS`] of audio at the stated rate.
#[test]
fn the_prefetch_is_two_seconds_of_audio_between_its_floor_and_its_ceiling() {
    // kbps → bytes, stepping either side of both clamps.
    let cases = [
        (131_u32, PREFETCH_MIN_BYTES),
        (132, 33_000),
        (320, 80_000),
        (524, 131_000),
        (525, PREFETCH_MAX_BYTES),
    ];
    for (kbps, expected) in cases {
        assert_eq!(prefetch_bytes(Some(kbps)), expected, "at {kbps} kbps");
    }

    // The unclamped middle really is the stated number of seconds.
    assert_eq!(prefetch_bytes(Some(320)), 320 * 1_000 / 8 * PREFETCH_SECONDS);
}

/// The decoder's answer, in the spelling the directory files stations under.
///
/// Three MPEG layers collapse onto one token because a listener reading a card does not
/// distinguish them and the directory does not either. The fall-through is the load-bearing arm:
/// it leaves the content type's word standing rather than blanking it, which is what keeps a PCM
/// mount reading `WAV` instead of naming one of a dozen width-and-layout ids.
#[test]
fn every_codec_a_station_can_serve_carries_a_token_of_its_own() {
    use symphonia::core::codecs::audio::well_known::{
        CODEC_ID_AAC, CODEC_ID_ALAC, CODEC_ID_FLAC, CODEC_ID_MP1, CODEC_ID_MP2, CODEC_ID_MP3,
        CODEC_ID_OPUS, CODEC_ID_PCM_ALAW, CODEC_ID_PCM_MULAW, CODEC_ID_VORBIS,
    };

    let cases = [
        ("MPEG layer I", CODEC_ID_MP1, Some("MP3")),
        ("MPEG layer II", CODEC_ID_MP2, Some("MP3")),
        ("MPEG layer III", CODEC_ID_MP3, Some("MP3")),
        ("AAC", CODEC_ID_AAC, Some("AAC")),
        ("Vorbis", CODEC_ID_VORBIS, Some("VORBIS")),
        ("Opus", CODEC_ID_OPUS, Some("OPUS")),
        ("FLAC", CODEC_ID_FLAC, Some("FLAC")),
        ("ALAC", CODEC_ID_ALAC, Some("ALAC")),
        ("A-law PCM", CODEC_ID_PCM_ALAW, None),
        ("mu-law PCM", CODEC_ID_PCM_MULAW, None),
    ];

    for (what, codec, expected) in cases {
        assert_eq!(codec_token(codec), expected, "{what}");
    }
}

#[test]
fn a_stream_reads_back_its_audio_whatever_its_titles_and_wherever_it_ends() {
    Sweep::default().drawn(IcyStream::draw, reads_back_what_was_sent);
}

/// Past `LiveSource`'s cap, a reader that sizes the read after a block by the interval slices past
/// the buffer when that read comes back empty.
#[test]
fn a_stream_ending_straight_after_a_title_block_ends_cleanly() {
    let interval = 16_000;
    let planted = audio(interval);
    let mut bytes = planted.clone();
    bytes.push(0); // An empty block's length byte.
    let mut source = title_stripped(bytes, interval, StreamShared::new());

    let (out, ended) = drain(&mut source, || SYMPHONIA_REFILL);

    assert!(ended.is_ok(), "the stream ended cleanly, so its reader should too");
    assert_eq!(out, planted);
}

const SONG_A: &[u8] = b"StreamTitle='Song A';";

#[test]
fn a_block_naming_no_song_leaves_the_title_showing() -> io::Result<()> {
    let blocks: [(&str, &[u8]); 2] = [
        ("StreamUrl alone", b"StreamUrl='https://example.test/now';"),
        ("NUL padding alone", b"\0"),
    ];

    for (what, block) in blocks {
        assert_eq!(title_after(&[SONG_A, block])?.as_deref(), Some("Song A"), "{what}");
    }
    Ok(())
}

#[test]
fn a_block_s_title_replaces_the_one_showing() -> io::Result<()> {
    let blocks: [(&str, &[u8], Option<&str>); 3] = [
        ("another title", b"StreamTitle='Song B';", Some("Song B")),
        ("a blank title", b"StreamTitle='';", None),
        (
            "a title in Windows-1252",
            b"StreamTitle='Caf\xE9 \x93Live\x94';",
            Some("Caf\u{E9} \u{201C}Live\u{201D}"),
        ),
    ];

    for (what, block, expected) in blocks {
        assert_eq!(title_after(&[SONG_A, block])?.as_deref(), expected, "{what}");
    }
    Ok(())
}

/// What a length byte counts in, a block being padded with NULs to a whole number of them.
const BLOCK_UNIT: usize = 16;
const MAX_BLOCK: usize = 255 * BLOCK_UNIT;
const MAX_BLOCKS: usize = 4;

/// Symphonia's largest read, which `LiveSource` cuts back to its own cap.
const SYMPHONIA_REFILL: usize = 32 * 1024;

const INTERVALS: [usize; 8] =
    [1, 16, MAX_READ_AHEAD - 1, MAX_READ_AHEAD, MAX_READ_AHEAD + 1, 8_192, 16_000, 65_536];

const TITLE_BLOCKS: Corpus<'static, [u8]> = Corpus {
    documents: &[
        b"StreamTitle='Artist - Title';",
        b"StreamTitle='Artist - Title';StreamUrl='https://example.test/now';",
        b"StreamUrl='https://example.test/now';",
        b"StreamTitle='';",
        b"StreamTitle='Caf\xE9 \x93Live\x94';",
        b"StreamTitle='It\xE2\x80\x99s';",
        b"StreamTitle='O'Brien - Song';",
    ],
    tokens: &[b"StreamTitle='", b"StreamUrl='", b"';", b"'", b";", b"=", b"\0", b"\x92"],
    max_len: MAX_BLOCK,
};

/// A stream as a server sends it: `interval` bytes of audio before each block and after the last,
/// the whole cut at `cut`. Described rather than spelled out, so a failing case prints short.
struct IcyStream {
    interval: usize,
    blocks: Vec<Vec<u8>>,
    cut: usize,
    /// Seeds the size of each read.
    reads: u64,
}

impl IcyStream {
    fn draw(rng: &mut SplitMix64) -> Self {
        let interval = *rng.pick(&INTERVALS);
        let count = 1 + rng.below(MAX_BLOCKS);
        let blocks: Vec<Vec<u8>> = (0..count)
            .map(|_| {
                // Half, since most blocks a station sends are empty.
                let empty = rng.below(2) == 0;
                if empty { Vec::new() } else { TITLE_BLOCKS.draw(rng) }
            })
            .collect();
        let cut = draw_cut(rng, &Sent::assemble(interval, &blocks), interval);
        Self { interval, blocks, cut, reads: rng.next_u64() }
    }
}

impl RustLiteral for IcyStream {
    fn rust_literal(&self) -> String {
        let blocks: Vec<String> =
            self.blocks.iter().map(|block| format!("{}.to_vec()", block.rust_literal())).collect();
        format!(
            "IcyStream {{ interval: {}, blocks: vec![{}], cut: {}, reads: {:#X} }}",
            self.interval,
            blocks.join(", "),
            self.cut,
            self.reads,
        )
    }
}

/// The stream before its cut, and the span of each block with its length byte.
struct Sent {
    bytes: Vec<u8>,
    blocks: Vec<Range<usize>>,
}

impl Sent {
    fn assemble(interval: usize, blocks: &[Vec<u8>]) -> Self {
        let planted = audio(interval * (blocks.len() + 1));
        let mut bytes = Vec::new();
        let mut spans = Vec::new();
        for (chunk, block) in planted.chunks(interval).zip(blocks) {
            bytes.extend_from_slice(chunk);
            let start = bytes.len();
            let units = block.len().div_ceil(BLOCK_UNIT);
            let Ok(length) = u8::try_from(units) else {
                unreachable!("a drawn block is cut to what a length byte can declare");
            };
            bytes.push(length);
            bytes.extend_from_slice(block);
            bytes.resize(start + 1 + units * BLOCK_UNIT, 0);
            spans.push(start..bytes.len());
        }
        bytes.extend_from_slice(&planted[interval * blocks.len()..]);
        Self { bytes, blocks: spans }
    }

    fn audio_before(&self, cut: usize) -> usize {
        let block_bytes: usize =
            self.blocks.iter().map(|span| span.end.min(cut) - span.start.min(cut)).sum();
        cut - block_bytes
    }
}

#[derive(Clone, Copy)]
enum Cut {
    Anywhere,
    AtLengthByte,
    InsideBlock,
    AtBlockEnd,
    WithinOneReadPastBlockEnd,
}

const CUTS: [Cut; 5] = [
    Cut::Anywhere,
    Cut::AtLengthByte,
    Cut::InsideBlock,
    Cut::AtBlockEnd,
    Cut::WithinOneReadPastBlockEnd,
];

fn draw_cut(rng: &mut SplitMix64, sent: &Sent, interval: usize) -> usize {
    let block = rng.pick(&sent.blocks).clone();
    match *rng.pick(&CUTS) {
        Cut::Anywhere => rng.below(sent.bytes.len() + 1),
        Cut::AtLengthByte => block.start,
        Cut::InsideBlock => block.start + 1 + rng.below(block.len()),
        Cut::AtBlockEnd => block.end,
        Cut::WithinOneReadPastBlockEnd => block.end + 1 + rng.below(interval.min(MAX_READ_AHEAD)),
    }
}

fn reads_back_what_was_sent(stream: &IcyStream) {
    let sent = Sent::assemble(stream.interval, &stream.blocks);
    let planted = audio(sent.audio_before(stream.cut));
    let mut bytes = sent.bytes;
    bytes.truncate(stream.cut);
    let mut source = title_stripped(bytes, stream.interval, StreamShared::new());
    let mut sizes = SplitMix64::new(stream.reads);

    let (out, _) = drain(&mut source, || 1 + sizes.below(SYMPHONIA_REFILL));

    assert!(planted.starts_with(&out), "audio came out that the station never sent");
    assert_eq!(
        out.len(),
        planted.len(),
        "audio was lost, though a reader hands back what it read before reporting an error"
    );
}

/// A prime period, so audio from the wrong offset, or a block read as audio, stands out. Tiled by
/// copies, where an iterator pays a call per byte in the unoptimized test build.
fn audio(len: usize) -> Vec<u8> {
    let period: Vec<u8> = (0..=250).collect();
    let mut audio = period.repeat(len.div_ceil(period.len()));
    audio.truncate(len);
    audio
}

/// Read as `connect` reads a station, over bytes in memory.
fn title_stripped(bytes: Vec<u8>, interval: usize, shared: Arc<StreamShared>) -> impl Read {
    LiveSource(strip_titles(Cursor::new(bytes), NonZeroUsize::new(interval), shared))
}

/// The title a listener is shown once `blocks` have played, each after a stretch of audio. The
/// stream ends with its last block, since one ending where a length byte is due reads as cut.
fn title_after(blocks: &[&[u8]]) -> io::Result<Option<String>> {
    let interval = 16_000;
    let blocks: Vec<Vec<u8>> = blocks.iter().map(|block| block.to_vec()).collect();
    let shared = StreamShared::new();
    let sent = Sent::assemble(interval, &blocks);
    let mut bytes = sent.bytes;
    bytes.truncate(sent.blocks.last().map_or(0, |block| block.end));
    let mut source = title_stripped(bytes, interval, Arc::clone(&shared));

    let (_, ended) = drain(&mut source, || SYMPHONIA_REFILL);
    ended?;
    shared.publish_heard_title();
    Ok(shared.title())
}

/// Reads until the end or an error, each read sized by `next_len`, keeping what arrived either way.
fn drain(source: &mut impl Read, mut next_len: impl FnMut() -> usize) -> (Vec<u8>, io::Result<()>) {
    let mut out = Vec::new();
    let mut buf = vec![0; SYMPHONIA_REFILL];
    loop {
        match source.read(&mut buf[..next_len()]) {
            Ok(0) => return (out, Ok(())),
            Ok(read) => out.extend_from_slice(&buf[..read]),
            Err(e) => return (out, Err(e)),
        }
    }
}
