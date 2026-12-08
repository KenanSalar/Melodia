//! Small shared helpers and artwork constants for the UI glue layer: one source of truth for the
//! row conversions, the logged model downcast and UI-thread spawn, the technical-metadata display
//! strings and the cover-decode sizes, rather than a comment in each copy asserting they match.

use std::collections::HashSet;
use std::future::Future;

use async_compat::Compat;
use melodia_core::error::describe;
use slint::{Model, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString};

/// Side length (px) a sharp cover tile is downscaled to. Matches the 384 px maximum on-screen
/// tile in Now Playing, the largest cover the app paints, so it neither upscales nor pays for a
/// 2× `HiDPI` buffer — one decode size across the app being worth more than the buffers it would
/// save on surfaces holding a single image. The two are equal only at 1×, one being a Slint
/// logical length and the other a decode size in physical pixels; neither derives from the other.
pub const COVER_SIZE: u32 = 384;

/// Side length a cover is downscaled to before blurring. A backdrop carries no fine detail and is
/// stretched under `image-fit: cover`, so downscaling first makes the blur cheap and anything
/// larger buys nothing — but **the floor binds harder than the ceiling**: the box average that
/// gets a cover here dilutes thin bright detail into its ground *before* the blur can bloom it, so
/// a sleeve of fine highlights on a dark field flattens well before the wash itself looks any
/// different.
pub const BLUR_TARGET: u32 = 128;

/// `fast_blur` sigma at [`BLUR_TARGET`] — a soft wash of colour with no recognisable
/// shapes left in it. Proportional to that side, so the two move together or the wash changes
/// strength. The Now Playing tier's, that being the one backdrop with nothing painted over it;
/// every band runs lighter and says so at its own `BlurSpec`.
pub const BLUR_SIGMA: f32 = 16.0;

/// Copy an `image` RGB8 buffer into a Slint `SharedPixelBuffer`. Both are tightly packed,
/// so the byte lengths match and one `copy_from_slice` suffices.
pub fn buffer_from_rgb(img: &image::RgbImage) -> SharedPixelBuffer<Rgb8Pixel> {
    let (w, h) = img.dimensions();
    let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(w, h);
    buf.make_mut_bytes().copy_from_slice(img.as_raw());
    buf
}

/// The `M` behind `rows`, logged under `label` rather than passed over when it isn't one: the
/// model and whatever the caller has in hand disagree from there on, and nothing else says so.
pub fn installed<'a, M: 'static, T>(rows: &'a ModelRc<T>, label: &str) -> Option<&'a M> {
    let found = rows.as_any().downcast_ref::<M>();
    if found.is_none() {
        log::warn!("{label}: {} downcast failed, left as it was", std::any::type_name::<M>());
    }
    found
}

/// Runs `task` on the UI thread, a refused spawn logged under `label` rather than dropped.
pub fn spawn_on_ui(label: &str, task: impl Future<Output = ()> + 'static) {
    if let Err(e) = slint::spawn_local(Compat::new(task)) {
        log::warn!("{label} spawn_local: {}", describe(&e));
    }
}

/// An optional field as the empty string Slint gates on when it is absent. `default()` allocates
/// nothing, where `SharedString::from("")` allocates for its terminator like any other text.
pub fn opt_shared(text: Option<impl AsRef<str>>) -> SharedString {
    match text {
        Some(text) if !text.as_ref().is_empty() => SharedString::from(text.as_ref()),
        _ => SharedString::default(),
    }
}

/// One `SharedString` per distinct text over a conversion pass, so the artist, album, genre and
/// cover path an album's tracks repeat are one buffer shared by every row. Drop it with the pass;
/// the rows keep what they were handed.
#[derive(Default)]
pub struct StringPool {
    seen: HashSet<SharedString>,
}

impl StringPool {
    pub fn intern(&mut self, text: &str) -> SharedString {
        if text.is_empty() {
            return SharedString::default();
        }
        if let Some(shared) = self.seen.get(text) {
            return shared.clone();
        }
        let shared = SharedString::from(text);
        self.seen.insert(shared.clone());
        shared
    }
}

/// Saturating `i64 → i32`: Slint's generated models use `i32` ids, the DB `i64`.
pub fn clamp_i64_to_i32(v: i64) -> i32 {
    i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX })
}

/// Saturating `usize → i32` for a collection length.
pub fn len_as_i32(len: usize) -> i32 {
    i32::try_from(len).unwrap_or(i32::MAX)
}

/// An optional index as a Slint `int`: `-1` for none, and for one past an `i32`'s reach.
pub fn index_as_i32(index: Option<usize>) -> i32 {
    index.and_then(|index| i32::try_from(index).ok()).unwrap_or(-1)
}

/// The entry a Slint `int` index names, `None` for `-1` or past the end.
pub fn item_at<T>(items: &[T], index: i32) -> Option<&T> {
    usize::try_from(index).ok().and_then(|index| items.get(index))
}

/// Saturating `u32 → i32`, for a tally on its way into a gettext plural.
pub fn count_as_i32(n: u32) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// lofty's container name as every surface prints it: `Mpeg` → "MPEG".
pub fn format_codec(codec: &str) -> String {
    codec.to_uppercase()
}

/// kbps → "320 kbps".
pub fn format_bitrate(kbps: i32) -> String {
    format!("{kbps} kbps")
}

/// Bits per sample → "24-bit".
pub fn format_bit_depth(bits: i32) -> String {
    format!("{bits}-bit")
}

/// Hz → "44.1 kHz" / "48 kHz".
pub fn format_sample_rate(hz: i32) -> String {
    let khz = f64::from(hz) / 1000.0;
    if khz.fract().abs() < f64::EPSILON { format!("{khz:.0} kHz") } else { format!("{khz:.1} kHz") }
}

/// Bytes → "512 B" / "2 KB" / "5.0 MB", in integer math, so no `i64 as f64` trips the pedantic
/// `cast_precision_loss`.
pub fn format_size(bytes: i64) -> String {
    const KIB: i64 = 1024;
    const MIB: i64 = 1024 * KIB;
    const GIB: i64 = 1024 * MIB;
    let b = bytes.max(0);
    if b < KIB {
        format!("{b} B")
    } else if b < MIB {
        format!("{} KB", b / KIB)
    } else if b < GIB {
        format!("{}.{} MB", b / MIB, (b % MIB) * 10 / MIB)
    } else {
        format!("{}.{} GB", b / GIB, (b % GIB) * 10 / GIB)
    }
}

/// Channel count → "Mono" / "Stereo" / "N channels", untranslated: built in Rust, where `@tr`
/// can't reach.
pub fn format_channels(n: i32) -> String {
    match n {
        1 => "Mono".to_owned(),
        2 => "Stereo".to_owned(),
        n => format!("{n} channels"),
    }
}

#[cfg(test)]
#[path = "tests/util_tests.rs"]
mod tests;
