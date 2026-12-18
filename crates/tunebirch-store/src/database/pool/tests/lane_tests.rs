use std::path::Path;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

use super::super::IDLE_CONNECTIONS_CLOSED_WITHIN;
use super::super::open::Role;
use super::{IDLE_TIMEOUT, Lane, REAP_RETRY};
use crate::database::sql;
use tunebirch_core::error::AppError;

async fn call(lane: &Arc<Lane>) -> Result<(), AppError> {
    lane.run(|conn| sql::fetch_one::<i64>(conn, "SELECT 1", ())).await.map(drop)
}

async fn lane_after_a_call(dir: &Path) -> Result<Arc<Lane>, AppError> {
    let lane = Lane::file(dir.join("reaped.db"), Role::Writer, 1, Handle::current());
    call(&lane).await?;
    Ok(lane)
}

/// A reaper on a fixed period finds a connection used partway through too young, and leaves it a
/// whole period more, past [`IDLE_CONNECTIONS_CLOSED_WITHIN`].
async fn lane_called_again_midway(dir: &Path) -> Result<Arc<Lane>, AppError> {
    let lane = lane_after_a_call(dir).await?;
    sleep(IDLE_TIMEOUT / 2).await;
    call(&lane).await?;
    Ok(lane)
}

fn idle_count(lane: &Lane) -> usize {
    lane.connections().idle.len()
}

/// Far past the grace, so a call still waiting by then is waiting on the first call's check-in.
const HELD_UP: Duration = Duration::from_secs(10);

/// Two permits, so a second call reaches the check-out rather than queueing for a permit.
fn two_call_lane(dir: &Path) -> Arc<Lane> {
    Lane::file(dir.join("shared.db"), Role::Writer, 2, Handle::current())
}

/// A call holding its connection until `release` drops. Its blocking task keeps a paused clock
/// from advancing on its own, so a waiting call's grace runs out only when the test moves it.
struct HeldCall {
    call: JoinHandle<Result<(), AppError>>,
    release: mpsc::Sender<()>,
}

async fn hold_a_connection(lane: &Arc<Lane>) -> Result<HeldCall, AppError> {
    let (holding, held) = oneshot::channel();
    let (release, released) = mpsc::channel::<()>();
    let lane = Arc::clone(lane);
    let call = tokio::spawn(async move {
        lane.run(move |_conn| {
            let _ = holding.send(());
            let _ = released.recv();
            Ok(())
        })
        .await
    });
    held.await.map_err(AppError::io_source)?;
    Ok(HeldCall { call, release })
}

fn spawn_call(lane: &Arc<Lane>) -> JoinHandle<Result<(), AppError>> {
    let lane = Arc::clone(lane);
    tokio::spawn(async move { call(&lane).await })
}

async fn joined(call: JoinHandle<Result<(), AppError>>) -> Result<(), AppError> {
    call.await.map_err(AppError::io_source)?
}

/// Reads woken by one song change arrive together, and a connection opened for the second keeps
/// its caches a whole [`IDLE_TIMEOUT`].
#[tokio::test(start_paused = true)]
async fn a_call_arriving_while_another_holds_the_connection_takes_it_once_checked_in()
-> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let lane = two_call_lane(tmp.path());
    let held = hold_a_connection(&lane).await?;
    let second = spawn_call(&lane);
    // Polls the second call to its check-out while the first still holds the connection.
    tokio::task::yield_now().await;

    drop(held.release);
    joined(held.call).await?;
    joined(second).await?;

    assert_eq!(idle_count(&lane), 1, "the second call opened a connection of its own");
    Ok(())
}

/// A slow read, a library-sized fold, holds no other read up past the grace. On a live clock: the
/// held call would keep a paused one from running the grace out.
#[tokio::test]
async fn a_call_behind_one_still_running_past_the_grace_opens_its_own() -> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let lane = two_call_lane(tmp.path());
    let _held = hold_a_connection(&lane).await?;

    let second = timeout(HELD_UP, call(&lane)).await;

    assert!(matches!(second, Ok(Ok(()))), "held up behind the first call: {second:?}");
    Ok(())
}

/// An idle connection holds its page cache until the reaper closes it, and `heap_trim`'s second
/// trim is timed to run after that.
#[tokio::test(start_paused = true)]
async fn a_connection_left_idle_is_closed_within_the_bound() -> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let lane = lane_after_a_call(tmp.path()).await?;
    assert_eq!(idle_count(&lane), 1, "the call kept no connection, so none is left to reap");

    sleep(IDLE_CONNECTIONS_CLOSED_WITHIN).await;

    assert_eq!(idle_count(&lane), 0);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_connection_closes_a_full_timeout_after_its_last_call() -> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let lane = lane_called_again_midway(tmp.path()).await?;

    sleep(IDLE_TIMEOUT + REAP_RETRY / 2).await;

    assert_eq!(idle_count(&lane), 0);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_connection_stays_open_until_a_full_timeout_after_its_last_call() -> Result<(), AppError>
{
    let tmp = tempfile::tempdir()?;
    let lane = lane_called_again_midway(tmp.path()).await?;

    sleep(IDLE_TIMEOUT.saturating_sub(REAP_RETRY / 2)).await;

    assert_eq!(idle_count(&lane), 1, "closed ahead of its timeout, so the next call reopens it");
    Ok(())
}

/// Stands in for a call between taking its permit and checking out its connection: closing that
/// connection without a permit would break the lane's one connection per permit.
#[tokio::test(start_paused = true)]
async fn an_expired_connection_with_every_permit_out_closes_within_a_retry_of_their_return()
-> Result<(), AppError> {
    let tmp = tempfile::tempdir()?;
    let lane = lane_after_a_call(tmp.path()).await?;
    let every_permit =
        Arc::clone(&lane.permits).try_acquire_owned().map_err(|_| AppError::DatabaseClosed)?;
    sleep(IDLE_TIMEOUT + REAP_RETRY / 2).await;
    assert_eq!(idle_count(&lane), 1, "the reaper closed a connection it held no permit for");

    drop(every_permit);
    sleep(REAP_RETRY).await;

    assert_eq!(idle_count(&lane), 0);
    Ok(())
}
