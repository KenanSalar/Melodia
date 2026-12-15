//! The app's name in its three spellings, so that renaming the app edits this file. A `const`,
//! `concat!` or `include_str!` site takes the macro, which expands to a literal; anything else
//! takes the constant. The `[[bin]]` name in `crates/melodia/Cargo.toml`, `kwin.rs`'s D-Bus names
//! and the packaging files named after [`APP_ID`] spell it too, and change with it.

/// The display name, which is also the binary's file name and so its log target.
#[macro_export]
macro_rules! brand_name {
    () => {
        "Melodia"
    };
}

/// The lower-case name: file names, the command on `$PATH`, D-Bus and tray ids.
#[macro_export]
macro_rules! brand_slug {
    () => {
        "melodia"
    };
}

/// The reverse-DNS id the window, the `.desktop` entry and the metainfo all carry.
#[macro_export]
macro_rules! brand_app_id {
    () => {
        "com.github.kenansalar.melodia"
    };
}

pub const NAME: &str = brand_name!();
pub const SLUG: &str = brand_slug!();
pub const APP_ID: &str = brand_app_id!();
