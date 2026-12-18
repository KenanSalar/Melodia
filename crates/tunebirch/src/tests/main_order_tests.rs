//! Source-order pins for `main()`'s pre-UI boot and its exit tail.
//!
//! Sibling to `boot/tests/ui_setup_tests.rs`, which pins the orderings *inside* the UI setup;
//! these three sit either side of it, in the stretch of `main()` that runs before an `AppWindow`
//! exists and the stretch that runs after the event loop returns. Neither stretch is reachable by
//! a test that executes it: everything between them wants a real audio device, a real database
//! and a Slint event loop.
//!
//! All three hold the same kind of property, and it is the kind coverage cannot see. The app
//! builds, boots, plays and exits with any of them reversed. What breaks is a memory cap that
//! silently stops applying, a forwarding launch that opens a log file it does not own, and a
//! bug report missing the tail of the session it was filed about.
//!
//! The order is read off `main`'s own body, and which stage holds a call off that stage's body.
//! An offset across the whole file would compare where the stage functions are *defined*.

use tunebirch_testkit::{block_after, strip_line_comments};

const MAIN: &str = include_str!("../main.rs");

/// The body of `fn <name>` in `main.rs`, comments stripped so prose naming a call can't stand
/// in for it.
fn body_of(name: &str) -> String {
    let src = strip_line_comments(MAIN);
    let body = block_after(&src, &format!("fn {name}(")).to_owned();
    assert!(!body.is_empty(), "no `fn {name}` with a body in main.rs; the pins below read it");
    body
}

/// The offset of `needle` in `body`, having first pinned that there is exactly one of it.
///
/// The count assert is what keeps the ordering assert honest: a renamed or deleted anchor would
/// otherwise make `find` answer `None` and the comparison pass or fail for a reason that has
/// nothing to do with the order. `unwrap_or` rather than `unwrap` because the crate denies it,
/// and neither default is reachable past the assert above.
fn offset_in(body: &str, needle: &str) -> usize {
    assert_eq!(
        body.matches(needle).count(),
        1,
        "expected exactly one `{needle}`; the pins below read its position"
    );
    body.find(needle).unwrap_or(usize::MAX)
}

/// `mallopt(M_ARENA_MAX, 2)` binds only the arenas glibc has not created yet, so it has to run
/// ahead of the first allocation on any thread. Both of the things it must precede allocate
/// immediately and on threads of their own: `flexi_logger` opens and buffers a file, and the
/// tokio builder spawns the worker pool.
///
/// Moved below either one, the cap still applies to whatever is left and the process still boots,
/// plays and exits. The only symptom is idle RSS climbing back toward the per-thread-arena
/// figure this project was started over, which no test in the tree measures and no user reports
/// as a bug.
#[test]
fn the_arena_cap_is_taken_before_anything_allocates_on_a_thread_of_its_own() {
    // Once in the file as well as once in its stage, or a second call written straight into
    // `main` would run ahead of the stage order below without failing it.
    let file = strip_line_comments(MAIN);
    for (stage, call) in [
        ("prepare_process", "pin_arenas_and_thresholds("),
        ("install_diagnostics", "logging::install("),
        ("build_runtime", "tokio::runtime::Builder::new_multi_thread("),
    ] {
        offset_in(&file, call);
        offset_in(&body_of(stage), call);
    }

    let main = body_of("main");
    let cap = offset_in(&main, "prepare_process(");
    let logger = offset_in(&main, "install_diagnostics(");
    let runtime = offset_in(&main, "build_runtime(");

    assert!(
        cap < logger,
        "the logger opens and buffers a file on its own thread; arenas it creates first are \
         outside the cap"
    );
    assert!(
        cap < runtime,
        "the tokio builder spawns the worker pool; arenas those threads create first are \
         outside the cap"
    );
}

/// Binding the single-instance socket is what decides whether this process is the primary or a
/// launch to be forwarded, and it has to be settled before the shared log file is opened.
///
/// A forwarding launch lives for milliseconds and then exits. Opening the rolling log on the way
/// through means two processes holding the same file, with the short-lived one able to trigger a
/// rotation the primary is still writing into, so the evidence a bug report is built from is
/// interleaved or truncated by a launch that did nothing else. Reversed, both processes still do
/// their jobs and the corruption shows up only in a log nobody reads until something else has
/// already gone wrong.
#[test]
fn the_instance_claim_is_settled_before_the_shared_log_is_opened() {
    let main = body_of("main");
    let claim = offset_in(&main, "single_instance::claim(");
    let logger = offset_in(&main, "install_diagnostics(");

    assert!(
        claim < logger,
        "a launch that is about to forward and exit must not open the primary's log file"
    );
}

/// The parked-loop pump arms its heartbeat only when two pumps see the same `NewEvents` count, and
/// `LoopTicks` is the only thing that counts. Left off the backend the count never moves, every
/// pump reads as parked, and a window animating in the ordinary loop wakes it a second time for
/// every timer. Source pins because the install is Windows-only and nothing observes its absence.
#[test]
fn the_backend_handler_is_the_parked_loop_tick_counter() {
    let handlers = MAIN.matches(
        "with_winit_custom_application_handler(ui::window_chrome::parked_loop::LoopTicks)",
    );

    assert_eq!(handlers.count(), 1, "the backend's application handler is no longer `LoopTicks`");
}

/// The selector hands the backend its handler at `select()`, so one added to the builder after it
/// is never installed, and the count stands still exactly as if it were missing.
#[test]
fn the_tick_counter_is_handed_over_before_the_backend_is_selected() {
    let selection = body_of("select_backend");
    let install = offset_in(&selection, "with_winit_custom_application_handler(");
    let select = offset_in(&selection, "backend.select()");

    assert!(install < select, "the tick counter is added to the builder after `select()`");
}

/// For the same reason the log is flushed below, an exclusive claim gives the device back only
/// because the output is closed explicitly. Where the claim carried the volume on the device's own
/// control, that close is also what puts the system volume back.
///
/// Missed, the app still exits cleanly. The device keeps Tunebirch's level, which reads as the system
/// volume having moved on its own, and nothing in the log says why.
#[test]
fn the_output_is_closed_before_either_way_out_of_main() {
    let main = body_of("main");
    let close = offset_in(&main, "close_output(");
    let respawn = offset_in(&main, "respawn_if_requested(");
    let exit = offset_in(&main, "std::process::exit(0);");

    assert!(close < respawn, "`exec` replaces the image with the claim and the device level held");
    assert!(close < exit, "`process::exit` runs no destructor that would hand the device back");
}

/// Neither of the two ways out of `main()` runs a destructor: `respawn_if_requested` `exec`s on
/// Unix and never returns, and `process::exit` unwinds nothing. So the log's buffered tail is
/// only on disk if it was flushed explicitly, ahead of both.
///
/// The lost part is the end of the session, which is the part a crash or a hang is described by
/// and the part `--logs` exists to hand the user. Everything up to the last rotation still
/// survives, so the file looks normal and reads as though the session simply stopped.
#[test]
fn the_log_is_flushed_before_either_way_out_of_main() {
    let main = body_of("main");
    let flush = offset_in(&main, "logging::flush(");
    let respawn = offset_in(&main, "respawn_if_requested(");
    let exit = offset_in(&main, "std::process::exit(0);");

    assert!(flush < respawn, "`exec` replaces the image and never returns to flush anything");
    assert!(flush < exit, "`process::exit` runs no destructor that would flush the buffer");
}

/// Ahead of the task budget, the removal would refuse the exit drain's writes and delete the copies
/// they were making; past either way out, it would never run.
#[test]
fn unfinished_writes_are_removed_after_the_task_budget_and_before_either_way_out() {
    let main = body_of("main");
    let budget = offset_in(&main, "flush_tasks_and_db(");
    let remove = offset_in(&main, "remove_unfinished(");
    let respawn = offset_in(&main, "respawn_if_requested(");
    let exit = offset_in(&main, "std::process::exit(0);");

    assert!(budget < remove, "the drain's writes would be refused and their copies deleted");
    assert!(remove < respawn, "`exec` replaces the image and never returns to remove anything");
    assert!(remove < exit, "`process::exit` runs no destructor that would remove the temp");
}
