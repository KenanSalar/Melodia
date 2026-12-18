//! The draft the timing suites edit, opened on a sheet as a tag holds it with no nudge kept, and
//! read back as a save writes it.

use super::super::Draft;
use crate::library::lyrics::{LocalText, TextHome};
use tunebirch_core::error::AppError;

pub(crate) fn draft(text: &str) -> Result<Draft, AppError> {
    Draft::opened_on(LocalText { text: text.to_owned(), home: TextHome::Tag }, None)
}

/// The text a save of `draft` writes.
pub(crate) fn saved(draft: &Draft) -> String {
    draft.to_save().text
}

/// A TTML sheet holding `lines`, its namespaces bound as Apple binds them.
pub(crate) fn document(lines: &str) -> String {
    format!(
        r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><div>{lines}</div></body></tt>"#
    )
}
