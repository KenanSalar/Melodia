//! What the library will ingest, asked of a file extension.

/// The sole gate on what the library ingests: containers an encoder emits, hence no `alac`, which
/// lives in `.m4a`. A new entry owes two `crates/tunebirch/wix/main.wxs` rows (pinned by
/// `crates/tunebirch/tests/packaging.rs`) and a MIME type in the packaged `.desktop` entry where
/// freedesktop defines one.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "m4a", "m4b", "aac", "ogg", "oga", "opus", "wav", "aiff", "aif", "aifc", "mka",
    "caf",
];

/// `ext` without the dot, in any case. Case-folded rather than lowercased, since the library walk
/// asks this of every file in the tree.
pub fn is_audio_extension(ext: &str) -> bool {
    AUDIO_EXTENSIONS.iter().any(|a| ext.eq_ignore_ascii_case(a))
}

/// A cue sheet's extension. It owes what an [`AUDIO_EXTENSIONS`] entry owes the installers, since
/// a sheet opens from the file manager too.
pub const CUE_SHEET_EXTENSION: &str = "cue";

/// Whether `ext`, without the dot and in any case, names a cue sheet.
pub fn is_cue_sheet(ext: &str) -> bool {
    ext.eq_ignore_ascii_case(CUE_SHEET_EXTENSION)
}

/// Whether the library takes a file with `ext`: audio, or a cue sheet over it.
pub fn is_library_extension(ext: &str) -> bool {
    is_audio_extension(ext) || is_cue_sheet(ext)
}
