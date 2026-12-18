//! The two loops either side of the queue: the submitter's retry ladder, its last round and the
//! grace a quit gives a round, and the row enrichment the detector's effects are carried out
//! through.
//!
//! The drain itself is `tunebirch-integrations`' to test and is covered there, against a local
//! server its own crate can point it at, including what a stopped round writes back. So are the
//! detector's *decisions*, which are the pure `DetectorState`'s. What is left for here is what
//! neither of those covers: the ladder and the grace wrapped around the drain, the second driven
//! with a stand-in round on a paused clock, and `fetch_row`'s single-slot cache, whose key is the
//! only thing standing between a session's second scrobble and its first track's name.
//!
//! `run_detector` itself stays undriven, and the reason is an observation rather than a seam.
//! Its priming and its shutdown arm are real decisions, but the only way to see either from
//! outside is a queued listen, and queuing one means arming a provider. `update_now_playing`
//! reads the same two flags `enqueue_scrobble` does, so an armed service turns the primed
//! view-model into an outbound POST at `listenbrainz_base`, and `with_listenbrainz_base` is
//! `pub(crate)` to `tunebirch-integrations`. Splitting effect production from effect execution the
//! way `handlers::evaluate_playing_tick` does would unlock both; that is a production change and
//! wants its own argument.
//!
//! Nothing here reaches the network. Last.fm is absent from all of it for `helpers.rs`' reason
//! one crate over: its readiness reads `option_env!` keys baked in at compile time, so a keyed
//! build and a keyless CI one would disagree about whether a case ran while reporting the same.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use tempfile::TempDir;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{
    BASE_BACKOFF, MAX_BACKOFF, SHUTDOWN_GRACE, defer, fetch_row, process_effects, run_submitter,
    run_with_grace, wait_for,
};
use tunebirch_core::config::Paths;
use tunebirch_core::entities::integrations::ScrobbleFlags;
use tunebirch_core::entities::track::ScrobbleRow;
use tunebirch_integrations::services::integrations::scrobble::detector::Effect;
use tunebirch_integrations::services::integrations::scrobble::{
    ListenBrainzCredentials, QueuedItem, ScrobbleService, ScrobbleTrack,
};
use tunebirch_store::database::DbPool;
use tunebirch_store::database::queries;
use tunebirch_store::database::queries::fixtures::insert_test_track;

type AnyError = Box<dyn std::error::Error>;
type TestResult = Result<(), AnyError>;

/// A service over a throwaway data root with neither provider connected, so a drain settles the
/// queue without a socket.
fn disconnected_service(dir: &std::path::Path) -> Arc<ScrobbleService> {
    let paths = Paths::rooted_at(dir.to_path_buf());
    let _ = paths.create_dirs();
    Arc::new(ScrobbleService::init(&paths, &ScrobbleFlags::default(), Arc::new(OnceLock::new())))
}

/// A service `ListenBrainz` would take a listen from, so `enqueue_scrobble` sets a flag and the
/// item reaches the queue. Connecting it also arms `update_now_playing`, which posts rather than
/// queues, so no case built on this may feed a [`Effect::NowPlaying`].
async fn armed_service(dir: &std::path::Path) -> Result<Arc<ScrobbleService>, AnyError> {
    let paths = Paths::rooted_at(dir.to_path_buf());
    let _ = paths.create_dirs();
    let flags = ScrobbleFlags { listenbrainz_enabled: true, ..ScrobbleFlags::default() };
    let service = Arc::new(ScrobbleService::init(&paths, &flags, Arc::new(OnceLock::new())));
    service
        .set_listenbrainz_credentials(Some(ListenBrainzCredentials {
            token: "token".to_owned(),
            username: "listener".to_owned(),
        }))
        .await?;
    Ok(service)
}

/// One row per artist, in id order. An empty artist lands as a `NULL` column, which is the shape
/// a file with no tags scans to and the one neither provider will accept.
///
/// The folder goes in first because `insert_test_track` hard-codes `folder_id: 1`.
async fn seeded_tracks(db: &DbPool, dir: &TempDir, artists: &[&str]) -> Result<Vec<i64>, AnyError> {
    queries::folder::insert_folder(db, &dir.path().to_string_lossy(), true).await?;

    let mut ids = Vec::with_capacity(artists.len());
    for (n, artist) in artists.iter().enumerate() {
        let path = dir.path().join(format!("track{n}.flac"));
        let title = format!("Track {n}");
        ids.push(
            insert_test_track(db, &path.to_string_lossy(), &title, artist, "Album", "Rock").await?,
        );
    }
    Ok(ids)
}

/// A row that says where it came from, so a case can tell one handed back by the cache from one
/// the database answered with.
fn cached_row(id: i64, title: &str) -> ScrobbleRow {
    ScrobbleRow {
        id,
        title: title.to_owned(),
        artist: Some("Artist".to_owned()),
        album: None,
        album_artist: None,
        duration_ms: 180_000,
        track_number: None,
        musicbrainz_track_id: None,
        musicbrainz_release_id: None,
    }
}

/// A pending listen. Pushed rather than enqueued on purpose: pushing does not wake the
/// submitter, which is what leaves it parked for the shutdown to find.
fn queued_listen() -> QueuedItem {
    QueuedItem {
        track: ScrobbleTrack {
            artist: "Artist".to_owned(),
            track: "Song".to_owned(),
            album: None,
            album_artist: None,
            duration_secs: Some(180),
            track_number: None,
            recording_mbid: None,
            release_mbid: None,
        },
        timestamp: 1_700_000_000,
        lastfm_remaining: true,
        listenbrainz_remaining: true,
    }
}

/// A provider that names its own window has measured something we can only guess at, so its
/// wait wins whenever it is the longer of the two. The ladder still advances, so a second
/// deferral is not retried at the same rate as the first.
#[test]
fn a_providers_own_wait_wins_over_the_local_ladder() {
    let asked = Duration::from_secs(90);
    let (wait, next) = defer(asked, BASE_BACKOFF);

    assert_eq!(wait, asked, "a 429 asking 90s is not retried at 15s");
    assert_eq!(next, BASE_BACKOFF * 2);

    // And the other way: a provider naming nothing falls back to the ladder.
    let (wait, _) = defer(Duration::ZERO, BASE_BACKOFF);
    assert_eq!(wait, BASE_BACKOFF);
}

/// The ladder doubles and then stops. Without the ceiling a long outage walks the wait past any
/// plausible session, and a listen queued early would never be retried at all.
#[test]
fn the_backoff_ladder_doubles_up_to_its_ceiling_and_stays_there() {
    // Seconds, written out rather than folded into a monotonicity check: a ladder that jumped
    // straight from the first step to the ceiling satisfies "never backwards, never past it" and
    // is exactly the regression worth catching.
    const CLIMB: [u64; 8] = [30, 60, 120, 240, 480, 900, 900, 900];

    let mut backoff = BASE_BACKOFF;
    let mut seen = Vec::with_capacity(CLIMB.len());
    for _ in 0..CLIMB.len() {
        let (_, next) = defer(Duration::ZERO, backoff);
        backoff = next;
        seen.push(next.as_secs());
    }

    assert_eq!(seen, CLIMB, "a 15s base doubling into a 15min ceiling");
}

/// `None` is how the loop parks until something wakes it, and it must not resolve on its own.
/// A `Some` elapses on the clock rather than in real time.
#[tokio::test(start_paused = true)]
async fn an_unset_wait_parks_where_a_set_one_elapses() {
    let parked = tokio::time::timeout(MAX_BACKOFF * 2, wait_for(None)).await;
    assert!(parked.is_err(), "an unset wait is not a delay, it is a park");

    let started = tokio::time::Instant::now();
    wait_for(Some(BASE_BACKOFF)).await;
    assert!(started.elapsed() >= BASE_BACKOFF);
}

/// A listen queued while the submitter is parked must not sit there until the next launch. The
/// shutdown arm is `biased` first precisely so the last round runs before the loop notices
/// anything else.
#[tokio::test]
async fn a_shutdown_flushes_what_is_still_queued() -> TestResult {
    let dir = tempfile::tempdir()?;
    let service = disconnected_service(dir.path());

    let shutdown = CancellationToken::new();
    let submitter = tokio::spawn(run_submitter(shutdown.clone(), Arc::clone(&service)));

    // Let the loop take its entry drain on the empty queue and park, so what follows is the
    // last round rather than that first pass finding the item.
    tokio::task::yield_now().await;
    service.push_scrobble(queued_listen()).await?;
    assert_eq!(service.queued_len(), 1, "test setup: parked with work waiting");

    shutdown.cancel();
    submitter.await?;

    assert_eq!(service.queued_len(), 0, "the last round drained the queue on the way out");
    Ok(())
}

/// How far into a round the quit lands, in the cases that have one.
const QUIT_AT: Duration = Duration::from_secs(1);

/// tokio's timer resolution, so the nearest a deadline can sit to another without sharing it.
const TIMER_STEP: Duration = Duration::from_millis(1);

/// A stand-in for a drain round: it ends after `length` unless `stop` fires first, and says how
/// far in that came. `Some` coming back at all means the round was awaited past its stop rather
/// than dropped, which is what lets the real one write back.
async fn round_lasting(length: Duration, stop: &CancellationToken) -> Option<Duration> {
    let started = Instant::now();
    tokio::select! {
        () = stop.cancelled() => Some(started.elapsed()),
        () = tokio::time::sleep(length) => None,
    }
}

/// A round of `length` under a quit landing [`QUIT_AT`] into it.
async fn round_quit_at(length: Duration) -> Option<Duration> {
    let stop = CancellationToken::new();
    let shutdown = CancellationToken::new();
    let quitting = shutdown.clone();
    tokio::spawn(async move {
        tokio::time::sleep(QUIT_AT).await;
        quitting.cancel();
    });
    run_with_grace(round_lasting(length, &stop), &stop, &shutdown).await
}

/// The grace is a bound on a quit, not on a round. Counting it without the quit would cut every
/// long love backfill into grace-sized pieces mid-session.
#[tokio::test(start_paused = true)]
async fn a_round_with_no_quit_is_never_stopped() {
    let stop = CancellationToken::new();
    let shutdown = CancellationToken::new();

    let stopped_at =
        run_with_grace(round_lasting(SHUTDOWN_GRACE * 100, &stop), &stop, &shutdown).await;

    assert_eq!(stopped_at, None);
}

/// One step inside the grace: a request that answers before the grace is spent still counts.
#[tokio::test(start_paused = true)]
async fn a_round_ending_inside_the_grace_is_left_to_finish() {
    let stopped_at = round_quit_at((QUIT_AT + SHUTDOWN_GRACE).saturating_sub(TIMER_STEP)).await;

    assert_eq!(stopped_at, None);
}

/// The quit that motivated the grace: a request that never answers once held the app open past
/// its shutdown budget. Stopped a grace after the quit, not a grace after the round began.
#[tokio::test(start_paused = true)]
async fn a_round_still_running_a_grace_after_the_quit_is_stopped() {
    let stopped_at = round_quit_at(SHUTDOWN_GRACE * 100).await;

    assert_eq!(stopped_at, Some(QUIT_AT + SHUTDOWN_GRACE));
}

/// The cache exists so a play's now-playing read is reused at its scrobble, so its whole value is
/// being consulted at all. Handing it a row the database does not hold is what makes that visible.
#[tokio::test]
async fn a_cached_row_is_reused_rather_than_read_again() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = DbPool::test_pool().await?;
    let ids = seeded_tracks(&db, &dir, &["Artist"]).await?;
    let mut cached = Some((ids[0], cached_row(ids[0], "held in hand")));

    let found = fetch_row(&db, ids[0], &mut cached).await;

    assert_eq!(found.map(|row| row.title), Some("held in hand".to_owned()));
    Ok(())
}

/// The id is the whole of the cache's key. Without it every scrobble after the first in a session
/// carries the first track's artist and title, to both providers, and the only place it shows up
/// is the listening history the user cannot check against anything.
#[tokio::test]
async fn a_different_track_replaces_what_the_cache_was_holding() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = DbPool::test_pool().await?;
    let ids = seeded_tracks(&db, &dir, &["First", "Second"]).await?;
    let mut cached = Some((ids[0], cached_row(ids[0], "the track before")));

    let found = fetch_row(&db, ids[1], &mut cached).await;

    assert_eq!(found.map(|row| row.id), Some(ids[1]), "the row asked for, not the one in hand");
    assert_eq!(cached.map(|(id, _)| id), Some(ids[1]), "and the cache moved to it");
    Ok(())
}

/// A track deleted between its play and its scrobble is a miss, not a reason to throw away the row
/// the scrobble still to come is about to ask for.
#[tokio::test]
async fn a_missing_row_answers_nothing_and_leaves_the_cache_alone() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = DbPool::test_pool().await?;
    let ids = seeded_tracks(&db, &dir, &["Artist"]).await?;
    let mut cached = Some((ids[0], cached_row(ids[0], "still wanted")));

    let found = fetch_row(&db, ids[0] + 9_000, &mut cached).await;

    assert!(found.is_none(), "no row, no listen");
    assert_eq!(cached.map(|(id, _)| id), Some(ids[0]));
    Ok(())
}

/// With no provider ready the service would drop the effect, so the row it would be built from is
/// never read, whichever of the three effects it is.
#[tokio::test]
async fn an_effect_reads_no_row_while_no_provider_is_ready() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = DbPool::test_pool().await?;
    let ids = seeded_tracks(&db, &dir, &["Artist"]).await?;
    let service = disconnected_service(dir.path());
    let effects = [
        ("now playing", Effect::NowPlaying { track_id: ids[0] }),
        ("scrobble", Effect::Scrobble { track_id: ids[0], timestamp: 1_700_000_000 }),
        ("finalize", Effect::Finalize { track_id: ids[0], timestamp: 1_700_000_000 }),
    ];

    for (what, effect) in effects {
        let mut cached = None;

        process_effects(vec![effect], &service, &db, &mut cached).await;

        assert_eq!(cached.map(|(id, _)| id), None, "{what}");
    }
    Ok(())
}

/// A track that played out is a listen.
#[tokio::test]
async fn a_scrobble_effect_queues_the_listen() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = DbPool::test_pool().await?;
    let ids = seeded_tracks(&db, &dir, &["Artist"]).await?;
    let service = armed_service(dir.path()).await?;
    let mut cached = None;

    let effect = Effect::Scrobble { track_id: ids[0], timestamp: 1_700_000_000 };
    process_effects(vec![effect], &service, &db, &mut cached).await;

    assert_eq!(service.queued_len(), 1);
    Ok(())
}

/// And so is one cut short by a quit. `Finalize` shares `Scrobble`'s arm; giving it its own is a
/// one-line edit, and it silently drops every listen a shutdown finalizes, which is the only kind
/// the user has no second chance at.
#[tokio::test]
async fn a_finalize_effect_queues_a_listen_too() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = DbPool::test_pool().await?;
    let ids = seeded_tracks(&db, &dir, &["Artist"]).await?;
    let service = armed_service(dir.path()).await?;
    let mut cached = None;

    let effect = Effect::Finalize { track_id: ids[0], timestamp: 1_700_000_000 };
    process_effects(vec![effect], &service, &db, &mut cached).await;

    assert_eq!(service.queued_len(), 1);
    Ok(())
}

/// A row neither service will take is dropped at the enrichment rather than queued: both require a
/// non-empty artist, and a file with no tags scans to exactly that. Queued it would sit in the
/// durable file being retried and refused for the life of the install.
#[tokio::test]
async fn a_row_no_provider_can_scrobble_queues_nothing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = DbPool::test_pool().await?;
    let ids = seeded_tracks(&db, &dir, &[""]).await?;
    let service = armed_service(dir.path()).await?;
    let mut cached = None;

    let effect = Effect::Scrobble { track_id: ids[0], timestamp: 1_700_000_000 };
    process_effects(vec![effect], &service, &db, &mut cached).await;

    assert_eq!(service.queued_len(), 0);
    Ok(())
}
