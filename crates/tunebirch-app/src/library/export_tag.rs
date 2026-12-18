//! The tags playlist and station exports add to Extended M3U, one `#` line each, which other
//! players skip as a comment.
//!
//! An import also reads the `#MELODIA-` spelling until #116 closes the rename window: exports sit
//! in files on users' disks, where no release can rewrite them.

const PREFIX: &str = "#TUNEBIRCH-";
const LEGACY_PREFIX: &str = "#MELODIA-";

/// A tag by its name, the part between the prefix and the `:`.
#[derive(Clone, Copy)]
pub(super) struct ExportTag(&'static str);

impl ExportTag {
    pub(super) const fn named(name: &'static str) -> Self {
        Self(name)
    }

    /// Writes the tag up to its value.
    pub(super) fn push_to(self, out: &mut String) {
        out.push_str(PREFIX);
        out.push_str(self.0);
        out.push(':');
    }

    /// The value `line` carries for this tag, in either spelling.
    pub(super) fn value_in(self, line: &str) -> Option<&str> {
        [PREFIX, LEGACY_PREFIX]
            .into_iter()
            .find_map(|prefix| line.strip_prefix(prefix)?.strip_prefix(self.0)?.strip_prefix(':'))
    }
}
