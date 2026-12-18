//! Turns OS media-control and tray events into `library::*` calls on the runtime. Named for the
//! crate it ships in; it imports no Slint.

use tunebirch_app::library;
use tunebirch_app::state::AppState;
use tunebirch_core::error::describe;
use tunebirch_engine::player::engine::event_sink::{EventSink, PlayerEvent};

pub struct SlintEventSink {
    pub state: AppState,
}

impl EventSink for SlintEventSink {
    fn handle(&self, ev: PlayerEvent) {
        let ctx = self.state.playback_ctx();
        if let PlayerEvent::SeekTo(ms) = ev {
            library::playback::request_seek(&ctx, ms);
        }
        let s = self.state.clone();
        self.state.runtime.spawn(async move {
            let r = match ev {
                PlayerEvent::Play => library::playback::player_play(&ctx),
                PlayerEvent::Pause => library::playback::player_pause(&ctx),
                PlayerEvent::PlayPause => library::playback::player_toggle_play_pause(&ctx),
                PlayerEvent::Next => library::playback::player_next(&ctx),
                PlayerEvent::Previous => library::playback::player_previous(&ctx),
                PlayerEvent::Stop => library::playback::player_stop(&ctx),
                PlayerEvent::SeekTo(_) => library::playback::player_seek(&ctx),
                PlayerEvent::SetVolume(v) => {
                    library::playback::player_set_volume_committed(&ctx, v).await
                }
                PlayerEvent::SetShuffle(enabled) => library::queue::queue_set_shuffle(&s, enabled),
                PlayerEvent::SetRepeat(mode) => library::queue::queue_set_repeat(&s, mode),
                PlayerEvent::SetSpeed(speed) => {
                    library::playback::player_set_playback_speed_committed(&ctx, speed).await
                }
            };
            if let Err(e) = r {
                log::warn!("media controls -> library error: {}", describe(&e));
            }
        });
    }
}
