//! What a cover cache remembers about one path's decode, failures included.

use std::path::{Path, PathBuf};

use melodia_core::utils::missing_artwork;

/// Failures are cached as well as successes, so a binding re-running doesn't re-open a file that
/// already failed. How it failed decides whether the answer can go stale.
#[derive(Clone)]
pub enum Decoded<T> {
    Ready(T),
    /// On disk and undecodable. Settled: asking again would fail the same way.
    Broken,
    /// Gone from disk. The library restores a stored cover by extracting it again, usually under
    /// the same content-addressed name, so this answer lapses once the file reappears.
    Missing,
}

impl<T> Decoded<T> {
    /// Classifies a decode of `path` that produced nothing, reporting a missing file to the
    /// artwork restore here so no cache can forget to.
    pub fn failed(path: &Path) -> Self {
        if !is_gone(path) {
            return Self::Broken;
        }
        missing_artwork::report();
        Self::Missing
    }

    /// Whether this answer still holds for the file `file` names. Only a missing file that is back
    /// says no, so naming the file and its `stat` are paid by entries that are already failures.
    pub fn is_current(&self, file: impl FnOnce() -> PathBuf) -> bool {
        !matches!(self, Self::Missing) || !is_back(&file())
    }

    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            Self::Broken | Self::Missing => None,
        }
    }
}

/// Only a definite not-found: a `stat` failing for another reason says nothing about whether the
/// file is there, and a cover reported missing gets its references cleared.
fn is_gone(path: &Path) -> bool {
    matches!(path.try_exists(), Ok(false))
}

/// Only a definite yes, the same caution the other way round: an entry that can't tell stays
/// missing, where a re-decode would fail and settle it as broken, which never lapses.
fn is_back(path: &Path) -> bool {
    matches!(path.try_exists(), Ok(true))
}

#[cfg(test)]
#[path = "tests/decoded_tests.rs"]
mod tests;
