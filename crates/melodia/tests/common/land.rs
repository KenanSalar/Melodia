//! Landing a blocking deck op with no audio passing.
//!
//! The op waits on whoever turns the mixer, so it runs on another thread while this one services
//! the voices. Servicing plays nothing, so the op lands on the same output frame every run.

use std::time::{Duration, Instant};

use melodia_playback::player::playback::output::mixer::MixerPull;

/// Wall clock, since the wait is on a thread being woken; past it is only a hang.
const BUDGET: Duration = Duration::from_secs(5);

/// Runs `op` on its own thread while servicing `pull`, and hands back what it returned.
///
/// Spawned rather than scoped: a scope waits out a hung op, where this fails at [`BUDGET`].
pub fn land<T: Send + 'static>(
    pull: &mut MixerPull,
    op: impl FnOnce() -> T + Send + 'static,
) -> std::io::Result<T> {
    let landing = std::thread::spawn(op);
    let began = Instant::now();
    while !landing.is_finished() {
        assert!(began.elapsed() < BUDGET, "a deck op never landed");
        pull.service();
        // On a contended runner the op waits for a core this loop would otherwise keep.
        std::thread::yield_now();
    }
    landing.join().map_err(|_| std::io::Error::other("a deck op panicked"))
}
