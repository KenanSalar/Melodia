//! Gives the device the output moves to an equalizer curve of its own on every `output_changed`,
//! copied from the one it is heard with, so the next device picked starts from what played.

use crate::library;
use crate::state::AppState;
use crate::tasks::TaskSpawner;

pub fn spawn(spawner: &TaskSpawner, state: &AppState) {
    let state = state.clone();
    let mut rx = state.output_changed.subscribe();

    spawner.spawn_cancellable(move |shutdown| async move {
        loop {
            tokio::select! {
                () = shutdown.cancelled() => break,
                changed = rx.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    library::equalizer::follow_heard(&state);
                }
            }
        }
        log::info!("Equalizer follow task stopped");
    });

    log::info!("Equalizer follow task started");
}
