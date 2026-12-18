//! The app's name in its three spellings. A `concat!` or `include_str!` argument takes the macro,
//! which expands to a literal; anything else, a `const` included, takes the constant.

/// The display name, which is also the binary's file name and so its log target.
#[macro_export]
macro_rules! brand_name {
    () => {
        "Tunebirch"
    };
}

/// The lower-case name: file names, the command on `$PATH`, D-Bus and tray ids.
#[macro_export]
macro_rules! brand_slug {
    () => {
        "tunebirch"
    };
}

/// The reverse-DNS id the window, the `.desktop` entry and the metainfo all carry.
#[macro_export]
macro_rules! brand_app_id {
    () => {
        "io.github.kenansalar.Tunebirch"
    };
}

pub const NAME: &str = brand_name!();
pub const SLUG: &str = brand_slug!();
pub const APP_ID: &str = brand_app_id!();
