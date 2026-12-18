//! Whether a row matches a filter box's needle, and how many matches a picker draws.
//!
//! Every per-view `SearchBar` narrows a list rather than re-querying `tracks_fts`, a second answer
//! to "what does this query match", and this module is what keeps it the same answer for the lists
//! held in memory. What a row is searchable by is `tunebirch_core`'s `SearchFields`, and the fold
//! is `Needle`'s, covering everything the `unicode61 remove_diacritics 2` tokenizer does. Years are
//! the one deliberate divergence: `Needle::matches_number` is a substring where FTS prefixes.

use tunebirch_core::entities::track::TrackListRow;
use tunebirch_core::entities::track_search::SearchFields;
use tunebirch_core::utils::needle::Needle;

/// How many rows a picker draws, typed into or not: a cap on the drawing, never on what the needle
/// searches. The needle is unthrottled, so uncapped a long list would build a row per match on
/// every keystroke.
pub const PICKER_ROW_CAP: usize = 500;

/// Folded substring match across a track row's five text fields and its year. An empty
/// needle matches every row, so an unfiltered list needs no branch.
pub fn track_matches(r: &TrackListRow, needle: &Needle) -> bool {
    SearchFields::from(r).as_array().iter().any(|f| needle.contains(f))
        || needle.matches_number(r.year)
}

#[cfg(test)]
#[path = "tests/row_match_tests.rs"]
mod tests;
