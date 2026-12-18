---
paths:
  - crates/tunebirch-store/src/media/ingest/**/*.rs
  - crates/tunebirch-artwork/src/media/image/**/*.rs
  - crates/tunebirch-app/src/tasks/**/*.rs
  - crates/tunebirch-app/src/library/**/*.rs
  - crates/tunebirch-store/src/database/queries/**/*.rs
---

# Rayon Best Practices

## When to Use

- **CPU-bound work** → Rayon (`par_iter`, `par_sort`, parallel map/reduce)
- **I/O-bound work** → Tokio (async, non-blocking)
- **Mixed** → `spawn_blocking`, with the parallel part under `pool.install`

## Parallel Iteration

- Replace `.iter()` with `.par_iter()` for data-parallel operations
- Chain operations freely — Rayon parallelizes the entire pipeline, not just individual steps
- `par_iter().map().filter().collect()` works like sequential but parallel
- Use `par_sort_unstable()` over `par_sort()` when element order among equals doesn't matter —
  faster

## Thread Pool

- **This tree's global pool is two threads** (`main.rs`'s `GLOBAL_RAYON_THREADS`), shared with
  every JPEG decoded outside a pool, so a bare `par_iter` from a blocking task is neither wide nor
  alone there. Bulk work over library files runs under
  `tunebirch_store::media::ingest::scan_pool::ScanPool::install`, which argues why, the loudness
  pass excepted, on its own low-priority pool (`tasks::loudness::pool`).
- Custom pools via `ThreadPoolBuilder::new().num_threads(n).build()` — use `pool.install(|| ...)`
  to run work on it

## Performance Considerations

- **Don't parallelize small collections** — overhead dominates below ~1000 trivial items
- Default work-splitting is usually optimal — only tune with `with_min_len()`/`with_max_len()`
  after benchmarking
- Avoid locks inside `par_iter` closures — causes contention and serializes execution
- Avoid blocking I/O inside `par_iter` — use Tokio for I/O, Rayon for computation
- `par_iter` closures must be `Send` — no `Rc`, no non-Send types

## Bridging with Tokio

```rust
// CPU-bound work from async: a blocking task, the parallel part under a pool
let index = tokio::task::spawn_blocking(move || pool.install(|| build_index(files)))
    .await
    .map_err(|e| AppError::scanner("Scan walk task failed", e))?;
```

## Reduction Patterns

- `par_iter().sum()`, `.min()`, `.max()` for simple reductions
- `par_iter().reduce(identity, combine_fn)` for custom reductions
- `par_iter().fold(init, fold_fn).reduce(identity, combine_fn)` for fold-then-reduce (when fold
  state is expensive to create)

## Scoped Parallelism

- `rayon::scope(|s| { s.spawn(|_| work()); })` — spawn tasks that can borrow from the enclosing
  stack frame
- Scoped tasks are guaranteed to finish before `scope()` returns — safe to pass `&T` references
  without `'static`
- Use `rayon::join(|| a(), || b())` for simple two-task fork-join without needing a scope

## Advanced Iteration

- `par_iter().map_with(init, |state, item| ...)` — thread-local mutable state per worker (avoids
  locking)
- `par_iter().flat_map_iter(|item| sequential_iter)` — flatten with a sequential inner iterator
  per item
- `par_iter().while_some()` — halts as soon as any element produces `None`
- Collect directly into `HashMap`: `par_iter().map(|x| (k, v)).collect::<HashMap<_,_>>()`

## Panic Handling

- **Release builds are `panic = "abort"`**: a panic in a pool thread ends the process, so
  `catch_unwind` never returns `Err` there, and propagation and `panic_fuse()` change only what
  a debug build or a test sees. A per-item failure is a `Result` the closure returns.
