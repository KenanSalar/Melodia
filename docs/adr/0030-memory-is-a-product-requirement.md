# ADR 30: Memory is a product requirement, and three knobs hold it

**Status:** Accepted, 2026-05-25

The previous version's footprint is why this one exists
([ADR 2](0002-native-rust-desktop-app.md)), so "it is only idle memory" is not an argument that
works here. Two of the biggest movers turned out not to be anything the application allocated, which
is exactly why they were hard to find.

Decision: memory is treated as a requirement with a published number rather than as something to
look at when it gets bad. Peak resident size is measured after notable changes, a feature adding
appreciably to idle memory gets profiled before it merges, caches are bounded, and three specific
knobs are set deliberately.

Alternatives: leaving allocator behaviour at its defaults and treating the result as the platform's
business; swapping the global allocator for one of the well-known alternatives; treating memory as a
thing to look at only when a user complains.

Trade: three knobs are set deliberately, and each was set after something specific went wrong.

- **The allocator's arena count.** The drift that looked like a cache leak in the UI toolkit was
  per-thread arenas: the default scales with core count and each one reserves a large virtual
  region, so a machine with many cores and a process with many threads grows without anything
  leaking. Capping it has to happen before the first allocation on any thread, which is before the
  logger and before the runtime, so it is the first thing `main` does. It must not be capped to
  one, because that serialises every allocation and the audio thread can then stall behind the UI.
- **A one-shot trim shortly after startup**, returning what the scan and the boot path grew into
  and never needed again. It lives with the cap in one module, because the two are one concern and
  separating them is what let a threshold drift out from under the other.
- **The blocking pool ceiling.** The runtime's default allows several hundred threads, and the risk
  is not steady state but a burst: nothing bounds how many blocking tasks are in flight, and the
  tenants that never return a slot are what make the ceiling reachable. The idiom that makes a low
  ceiling comfortable is one blocking task wrapping a parallel iterator, never one per item.

Swapping the global allocator was tried and reverted. The obvious candidate's per-thread segments,
multiplied across the thread count this process actually runs, cost substantially more than they
saved.

All of it costs the same thing: a plain library upgrade can move the number, and someone has to
notice. The measurement is manual and nothing in CI enforces it, so this is a discipline rather than
a gate, which is the weakest form of any of these decisions.

This ADR was written in September 2026. The arena cap predates the repository's first commit; the
blocking pool ceiling was set on 2026-08-14.

**Amendment, 2026-12-06:** startup trims twice rather than once, the second after the database pool
closes the connections the boot opened, and playback going idle, paused or stopped, trims once
more after the pool closes what the songs before it opened, unless it resumes first. It still
never becomes periodic, for the reason `tasks::heap_trim` gives.
