//! The library as it sits on disk: the `SQLite` schema and its queries, the scanner that fills
//! them, the filesystem watcher that keeps them true, and the tag reader and writer under both.
//!
//! Above `tunebirch-artwork`, which it stores covers through, and above `tunebirch-audio`, which it
//! asks for a duration the container won't state and whether a tag write kept the audio. Below
//! everything that decides *what* to scan: nothing here names a setting, a task or the app's state.

pub mod database;

pub mod media {
    pub mod cue;
    pub mod ingest;
}
