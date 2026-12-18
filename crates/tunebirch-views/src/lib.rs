//! The Slint bridge: the view slices, the shared component library under them, and the callbacks
//! wiring the two together.
//!
//! **No `tunebirch-store`, no `tunebirch-net`**, and the manifest is what says so: the UI reaches
//! the database through `tunebirch-app`'s library API and opens no socket, and nothing below
//! re-exports either, so `tunebirch_store::database` is unresolved here rather than private. Why
//! it isn't split further is `docs/adr/0018-what-is-not-split-and-zero-features.md`'s.

pub mod ui;
