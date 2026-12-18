use tunebirch_testkit::http::{TestResponse, TestServer};

use super::helpers::{
    TestResult, favorite_row, init_service, lb_love_service, paths_in, sample_item, scrobble_row,
};
use crate::services::integrations::scrobble::{
    LastfmCredentials, ListenBrainzCredentials, LoveTarget, ScrobbleService,
};
use tunebirch_core::entities::integrations::ScrobbleFlags;

#[test]
fn fresh_service_is_disconnected_and_empty() -> TestResult {
    let dir = tempfile::tempdir()?;
    let service = init_service(&paths_in(dir.path()), &ScrobbleFlags::default());

    let status = service.status();
    assert!(!status.lastfm.connected);
    assert!(!status.listenbrainz.connected);
    assert_eq!(status.lastfm.username, None);
    assert_eq!(service.queued_len(), 0);
    Ok(())
}

#[tokio::test]
async fn lastfm_credentials_persist_across_reinit() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths_in(dir.path());

    let service = init_service(&paths, &ScrobbleFlags::default());
    service
        .set_lastfm_credentials(Some(LastfmCredentials {
            session_key: "sk-abc".to_owned(),
            username: "listener".to_owned(),
        }))
        .await?;
    assert!(service.status().lastfm.connected);

    // A fresh service over the same paths must read the persisted credential.
    let reloaded = init_service(&paths, &ScrobbleFlags::default());
    let status = reloaded.status();
    assert!(status.lastfm.connected);
    assert_eq!(status.lastfm.username.as_deref(), Some("listener"));
    Ok(())
}

#[tokio::test]
async fn disconnect_clears_credential() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths_in(dir.path());

    let service = init_service(&paths, &ScrobbleFlags::default());
    service
        .set_lastfm_credentials(Some(LastfmCredentials {
            session_key: "sk-abc".to_owned(),
            username: "listener".to_owned(),
        }))
        .await?;
    service.set_lastfm_credentials(None).await?;
    assert!(!service.status().lastfm.connected);

    let reloaded = init_service(&paths, &ScrobbleFlags::default());
    assert!(!reloaded.status().lastfm.connected);
    Ok(())
}

#[tokio::test]
async fn pushed_scrobble_persists_across_reinit() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths_in(dir.path());

    let service = init_service(&paths, &ScrobbleFlags::default());
    service.push_scrobble(sample_item()).await?;
    assert_eq!(service.queued_len(), 1);

    let reloaded = init_service(&paths, &ScrobbleFlags::default());
    assert_eq!(reloaded.queued_len(), 1);
    Ok(())
}

#[test]
fn set_flags_updates_status() -> TestResult {
    let dir = tempfile::tempdir()?;
    let service = init_service(&paths_in(dir.path()), &ScrobbleFlags::default());
    assert!(!service.status().listenbrainz.love_enabled);

    service.set_flags(ScrobbleFlags {
        lastfm_enabled: true,
        listenbrainz_enabled: false,
        listenbrainz_love_enabled: true,
        ..Default::default()
    });
    let status = service.status();
    assert!(status.lastfm.enabled);
    assert!(status.listenbrainz.love_enabled);
    assert!(!status.lastfm.love_enabled);
    assert!(!status.listenbrainz.enabled);
    Ok(())
}

#[tokio::test]
async fn status_watch_observes_credential_and_flag_changes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let service = init_service(&paths_in(dir.path()), &ScrobbleFlags::default());

    // The initial value seeds the channel — disconnected on a fresh service.
    let mut rx = service.subscribe_status();
    assert!(!rx.borrow_and_update().lastfm.connected);

    // A connect publishes; the receiver sees the new username.
    service
        .set_lastfm_credentials(Some(LastfmCredentials {
            session_key: "sk-abc".to_owned(),
            username: "listener".to_owned(),
        }))
        .await?;
    let connected = rx.borrow_and_update().clone();
    assert!(connected.lastfm.connected);
    assert_eq!(connected.lastfm.username.as_deref(), Some("listener"));

    // A background-style auto-disconnect (submitter path) publishes too.
    service.set_lastfm_credentials(None).await?;
    assert!(!rx.borrow_and_update().lastfm.connected);

    // A flag flip publishes without touching credentials.
    service.set_flags(ScrobbleFlags {
        lastfm_enabled: true,
        listenbrainz_enabled: false,
        ..Default::default()
    });
    assert!(rx.borrow_and_update().lastfm.enabled);
    Ok(())
}

#[tokio::test]
async fn enqueue_love_queues_listenbrainz_when_mbid_present() -> TestResult {
    let dir = tempfile::tempdir()?;
    let service = lb_love_service(&paths_in(dir.path()), true).await?;
    assert!(service.love_sync_active());

    service.enqueue_love(&scrobble_row(Some("mbid-1")), true).await?;
    assert_eq!(service.queued_len(), 1);

    let queue = service.queue.lock();
    let love = queue.loves.front();
    assert!(matches!(
        love,
        Some(l) if l.loved && l.listenbrainz_remaining && !l.lastfm_remaining
    ));
    Ok(())
}

#[tokio::test]
async fn enqueue_love_skips_listenbrainz_without_mbid() -> TestResult {
    let dir = tempfile::tempdir()?;
    let service = lb_love_service(&paths_in(dir.path()), true).await?;

    // No MBID for LB to key on, and Last.fm's love toggle is off in this fixture, so no
    // provider wants the row.
    service.enqueue_love(&scrobble_row(None), true).await?;
    assert_eq!(service.queued_len(), 0);
    Ok(())
}

#[tokio::test]
async fn love_sync_inactive_when_flag_disabled() -> TestResult {
    let dir = tempfile::tempdir()?;
    let service = lb_love_service(&paths_in(dir.path()), false).await?;

    assert!(!service.love_sync_active());
    service.enqueue_love(&scrobble_row(Some("mbid-1")), true).await?;
    assert_eq!(service.queued_len(), 0);
    Ok(())
}

#[tokio::test]
async fn backfill_loves_queues_listenbrainz_favorites_with_mbid() -> TestResult {
    let dir = tempfile::tempdir()?;
    let service = lb_love_service(&paths_in(dir.path()), true).await?;
    assert!(service.love_target_armed(LoveTarget::ListenBrainz));

    let rows = [
        favorite_row(1, "Song A", Some("mbid-1")),
        favorite_row(2, "Song B", None), // no MBID → skipped for LB
        favorite_row(3, "Song C", Some("mbid-3")),
    ];
    // One batch: only the two MBID-tagged favorites are queued.
    let queued = service.backfill_loves(&rows, LoveTarget::ListenBrainz).await?;
    assert_eq!(queued, 2);
    assert_eq!(service.queued_len(), 2);

    let queue = service.queue.lock();
    assert!(queue.loves.iter().all(|l| l.loved && l.listenbrainz_remaining && !l.lastfm_remaining));
    Ok(())
}

#[tokio::test]
async fn backfill_loves_noop_when_target_not_armed() -> TestResult {
    let dir = tempfile::tempdir()?;
    let service = lb_love_service(&paths_in(dir.path()), false).await?;
    assert!(!service.love_target_armed(LoveTarget::ListenBrainz));

    let queued = service
        .backfill_loves(&[favorite_row(1, "Song A", Some("mbid-1"))], LoveTarget::ListenBrainz)
        .await?;
    assert_eq!(queued, 0);
    assert_eq!(service.queued_len(), 0);
    Ok(())
}

/// Arming needs a stored session as well as the toggle, so turning love-sync on before
/// connecting queues nothing. Asserted on the session rather than on `is_configured()`, which
/// reads keys baked in at compile time and so differs between a keyed build and a keyless one.
#[tokio::test]
async fn backfill_loves_is_unarmed_for_lastfm_without_a_stored_session() -> TestResult {
    let dir = tempfile::tempdir()?;
    let service = init_service(
        &paths_in(dir.path()),
        &ScrobbleFlags { lastfm_love_enabled: true, ..Default::default() },
    );
    assert!(!service.love_target_armed(LoveTarget::Lastfm));
    let queued = service
        .backfill_loves(&[favorite_row(1, "Song A", Some("mbid-1"))], LoveTarget::Lastfm)
        .await?;
    assert_eq!(queued, 0);
    Ok(())
}

#[tokio::test]
async fn enqueue_loves_batches_favorites_under_one_persist() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths_in(dir.path());
    let service = lb_love_service(&paths, true).await?;
    assert!(service.love_sync_active());

    let rows = [
        favorite_row(1, "Song A", Some("mbid-1")),
        favorite_row(2, "Song B", None), // no MBID → skipped for LB (keyless build has no Last.fm)
        favorite_row(3, "Song C", Some("mbid-3")),
    ];
    // One lock + one save for the whole selection; only MBID-tagged rows queue.
    service.enqueue_loves(&rows, true).await?;
    assert_eq!(service.queued_len(), 2);
    assert!(
        service
            .queue
            .lock()
            .loves
            .iter()
            .all(|l| l.loved && l.listenbrainz_remaining && !l.lastfm_remaining)
    );

    // The single persist is real — a fresh service over the same paths reads it.
    let reloaded = init_service(&paths, &ScrobbleFlags::default());
    assert_eq!(reloaded.queued_len(), 2);
    Ok(())
}

#[tokio::test]
async fn enqueue_loves_noop_when_love_sync_inactive() -> TestResult {
    let dir = tempfile::tempdir()?;
    let service = lb_love_service(&paths_in(dir.path()), false).await?;
    assert!(!service.love_sync_active());

    service.enqueue_loves(&[favorite_row(1, "Song A", Some("mbid-1"))], true).await?;
    assert_eq!(service.queued_len(), 0);
    Ok(())
}

/// Now-playing is the one path that reads the provider gate a second time, spelled inline rather
/// than through `listenbrainz_scrobble_ready`. Drift between the two copies posts for a provider
/// scrobbling refuses, or goes quiet for one it accepts, and neither shows up in the queue.
///
/// It spawns and returns, so the request arriving is the only observation there is. The handler
/// says so on a channel rather than the test polling `requests()`, which would be a sleep.
#[tokio::test]
async fn now_playing_reaches_a_connected_provider() -> TestResult {
    let (served, mut arrived) = tokio::sync::mpsc::unbounded_channel();
    let server = TestServer::start(move |request| {
        let _ = served.send(request.path.clone());
        TestResponse::ok("{}")
    })?;
    let dir = tempfile::tempdir()?;
    let service = init_service(
        &paths_in(dir.path()),
        &ScrobbleFlags { listenbrainz_enabled: true, ..Default::default() },
    )
    .with_listenbrainz_base(server.base_url());
    service
        .set_listenbrainz_credentials(Some(ListenBrainzCredentials {
            token: "tok".to_owned(),
            username: "lb-user".to_owned(),
        }))
        .await?;

    service.update_now_playing(sample_item().track);

    // A bound rather than a wait: the request lands in microseconds, and awaiting the channel bare
    // turns a regression into a hung suite with nothing to read.
    let arrival = tokio::time::timeout(std::time::Duration::from_secs(5), arrived.recv()).await;
    assert_eq!(arrival?.as_deref(), Some("/1/submit-listens"));
    assert_eq!(service.queued_len(), 0, "ephemeral: nothing durable is written for it");
    Ok(())
}

// --- the gate the detector checks before reading a track's row ---

/// The credentials a row of the gate's table has stored.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stored {
    Nothing,
    ListenBrainz,
    /// A `ListenBrainz` token and a Last.fm session. Last.fm's own scrobble toggle stays off
    /// wherever a session is stored, so no row turns on keys a build may lack.
    Both,
}

/// A toggle a row of the gate's table has switched on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Toggle {
    ListenBrainzScrobble,
    ListenBrainzLove,
    LastfmScrobble,
}

/// One row of the gate's table, and whether a listen would reach a provider there.
struct Wiring {
    what: &'static str,
    stored: Stored,
    on: &'static [Toggle],
    active: bool,
}

const WIRINGS: [Wiring; 7] = [
    Wiring { what: "nothing stored or on", stored: Stored::Nothing, on: &[], active: false },
    Wiring {
        what: "both scrobble toggles on, nothing stored",
        stored: Stored::Nothing,
        on: &[Toggle::ListenBrainzScrobble, Toggle::LastfmScrobble],
        active: false,
    },
    Wiring {
        what: "a ListenBrainz token, its toggle off",
        stored: Stored::ListenBrainz,
        on: &[],
        active: false,
    },
    Wiring {
        what: "a ListenBrainz token, only love on",
        stored: Stored::ListenBrainz,
        on: &[Toggle::ListenBrainzLove],
        active: false,
    },
    Wiring {
        what: "a ListenBrainz token, its toggle on",
        stored: Stored::ListenBrainz,
        on: &[Toggle::ListenBrainzScrobble],
        active: true,
    },
    Wiring { what: "both stored, every toggle off", stored: Stored::Both, on: &[], active: false },
    Wiring {
        what: "both stored, ListenBrainz on",
        stored: Stored::Both,
        on: &[Toggle::ListenBrainzScrobble],
        active: true,
    },
];

async fn wired(
    paths: &tunebirch_core::config::Paths,
    wiring: &Wiring,
) -> Result<ScrobbleService, Box<dyn std::error::Error>> {
    let flags = ScrobbleFlags {
        lastfm_enabled: wiring.on.contains(&Toggle::LastfmScrobble),
        listenbrainz_enabled: wiring.on.contains(&Toggle::ListenBrainzScrobble),
        listenbrainz_love_enabled: wiring.on.contains(&Toggle::ListenBrainzLove),
        ..Default::default()
    };
    let service = init_service(paths, &flags);
    if wiring.stored != Stored::Nothing {
        service
            .set_listenbrainz_credentials(Some(ListenBrainzCredentials {
                token: "tok".to_owned(),
                username: "lb-user".to_owned(),
            }))
            .await?;
    }
    if wiring.stored == Stored::Both {
        service
            .set_lastfm_credentials(Some(LastfmCredentials {
                session_key: "sk-abc".to_owned(),
                username: "listener".to_owned(),
            }))
            .await?;
    }
    Ok(service)
}

/// A love toggle is not a listen, and a toggle is nothing without what it stands for stored.
#[tokio::test]
async fn scrobbling_is_active_only_where_a_provider_would_take_a_listen() -> TestResult {
    for wiring in &WIRINGS {
        let dir = tempfile::tempdir()?;
        let service = wired(&paths_in(dir.path()), wiring).await?;

        assert_eq!(service.scrobbling_active(), wiring.active, "{}", wiring.what);
    }
    Ok(())
}

/// The gate is a second spelling of what `enqueue_track` asks, and the two have to agree: a gate
/// shut where a listen would queue drops it, one open where nothing would reads a row for nothing.
#[tokio::test]
async fn the_gate_opens_exactly_where_a_listen_would_queue() -> TestResult {
    for wiring in &WIRINGS {
        let dir = tempfile::tempdir()?;
        let service = wired(&paths_in(dir.path()), wiring).await?;

        service.enqueue_track(sample_item().track, 1_700_000_000).await?;

        assert_eq!(service.scrobbling_active(), service.queued_len() == 1, "{}", wiring.what);
    }
    Ok(())
}

/// The gate reads the live shadow, so it shuts on the toggle or the disconnect that closes it,
/// rather than holding what it read when the service started.
#[tokio::test]
async fn the_gate_closes_as_soon_as_the_provider_does() -> TestResult {
    // A ListenBrainz token, its toggle on.
    let ready = &WIRINGS[4];
    let (toggled_dir, disconnected_dir) = (tempfile::tempdir()?, tempfile::tempdir()?);
    let toggled = wired(&paths_in(toggled_dir.path()), ready).await?;
    let disconnected = wired(&paths_in(disconnected_dir.path()), ready).await?;

    toggled.set_flags(ScrobbleFlags::default());
    disconnected.set_listenbrainz_credentials(None).await?;

    let read = (toggled.scrobbling_active(), disconnected.scrobbling_active());
    assert_eq!(read, (false, false), "(toggled off, disconnected)");
    Ok(())
}
