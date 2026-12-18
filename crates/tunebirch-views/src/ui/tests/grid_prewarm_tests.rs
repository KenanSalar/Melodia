use super::*;
use tunebirch_testkit::write_test_png;

const GRID_GEOMETRY: &str =
    include_str!("../../../../tunebirch-ui/ui/components/grid-geometry.slint");

/// **Both answers in this module are built out of `GridGeometry`'s defaults**, and Slint declares
/// them where Rust can only restate them. Nothing else holds the two trees together: a `min-card-w`
/// nudged in the component silently moves every tier size and every cap, in the direction that
/// leaves the grid's overflow on placeholders.
#[test]
fn the_card_constants_are_the_ones_the_component_declares() {
    for (name, value) in [
        ("min-card-w", MIN_CARD_W),
        ("gap", GAP),
        ("card-text-h", CARD_TEXT_H),
        ("max-card-w", MAX_CARD_W),
    ] {
        let declared = format!("in property <length> {name}: {value}px;");
        assert!(
            GRID_GEOMETRY.contains(&declared),
            "`grid-geometry.slint` no longer declares `{declared}` — Rust sizes every grid tier \
             and cap off that number"
        );
    }
}

fn paths(of: &[Option<&str>], cap: usize) -> Vec<String> {
    unique_artwork_paths(of.iter().copied(), cap)
        .iter()
        .filter_map(|p| p.to_str().map(str::to_owned))
        .collect()
}

#[test]
fn duplicates_collapse_and_first_seen_order_survives() {
    let out = paths(&[Some("b.jpg"), Some("a.jpg"), Some("b.jpg"), Some("c.jpg")], 16);
    assert_eq!(out, vec!["b.jpg", "a.jpg", "c.jpg"]);
}

#[test]
fn missing_and_empty_paths_are_skipped() {
    let out = paths(&[None, Some(""), Some("a.jpg"), None, Some("")], 16);
    assert_eq!(out, vec!["a.jpg"]);
}

#[test]
fn the_cap_counts_kept_paths_not_input_items() {
    // Five inputs, three of which are duplicates of the first: a cap of 2
    // has to yield two *distinct* covers, not stop after the second input.
    let out =
        paths(&[Some("a.jpg"), Some("a.jpg"), Some("a.jpg"), Some("b.jpg"), Some("c.jpg")], 2);
    assert_eq!(out, vec!["a.jpg", "b.jpg"]);
}

#[test]
fn a_zero_cap_yields_nothing() {
    assert_eq!(paths(&[Some("a.jpg")], 0), [] as [String; 0]);
}

/// The cap has to grow with the display and stop at both ends: too small and the grid's overflow
/// paints placeholders, too large and the tier alone is tens of megabytes of resident buffers on
/// a laptop that can't show them. It lived in three byte-identical copies under `albums` /
/// `artists` / `playlists`, each with its own copy of this test, so the band had three places to
/// drift.
#[test]
fn cover_cap_clamps_and_scales_with_resolution() {
    let fallback = NonZeroUsize::new(48).unwrap_or(NonZeroUsize::MIN);
    // Paired with the size that display would really be tuned to, so the two move together here
    // as they do at the one call site that reads them.
    let cap = |w, h| super::cover_cap(w, h, super::cover_size(w, 1.0), fallback).get();

    // A tiny display can't fill many cards — clamps to the floor (32).
    assert_eq!(cap(640, 480), 32);
    // A mid-range display lands off the floor...
    let mid = cap(1920, 1080);
    assert!(mid > 32, "1080p cap {mid} should sit off the floor");
    // ...and the cap is monotonic in display area.
    assert!(cap(1280, 720) <= mid);
    assert!(mid <= cap(2560, 1440));
}

/// **The ceiling is bytes, so the same grid affords more entries at the smaller tier.** An entry
/// count is wrong by the square of the tier size, and it was wrong the expensive way round: the
/// big logical desktops that mount the most cards are the ones packing the smallest cards, where
/// the buffers are a fraction the size. A 4K panel at 1× used to be clamped to the same 96 as a
/// narrow one holding a handful of huge tiles, and paid for it in placeholders.
///
/// Sizes are spelled rather than derived: this is the budget's own arithmetic, and it has to hold
/// for whatever [`super::cover_size`] hands it.
#[test]
fn the_ceiling_is_bytes_rather_than_entries() {
    const BUDGET: usize = 56 * 1024 * 1024;
    let fallback = NonZeroUsize::new(48).unwrap_or(NonZeroUsize::MIN);
    let cap = |tier| super::cover_cap(3840, 2160, tier, fallback).get();

    let (small, large) = (cap(192), cap(512));
    assert!(
        small > large,
        "the same grid affords {small} entries at 192px and {large} at 512px — a ceiling that \
         doesn't move with the buffer size is one of the two answers being wrong"
    );

    for (entries, side) in [(small, 192usize), (large, 512usize)] {
        let bytes = entries.saturating_mul(side).saturating_mul(side).saturating_mul(3);
        assert!(
            bytes <= BUDGET,
            "{entries} entries at {side}px is {bytes} bytes, past the {BUDGET}-byte tier budget"
        );
    }
}

/// `GridGeometry`'s own `card-w`, which production no longer computes — it sizes to the widest
/// card a column count can pack, and this is what that bound has to clear. The `MAX_CARD_W` here
/// is the component's own clamp on a *packed* row; the wider card an under-filled one draws is out
/// of this helper's reach, and `widest_card` argues where that leaves the tier.
fn drawn_card_width(body_w: u32) -> u32 {
    let cols = (body_w.saturating_sub(GAP) / (MIN_CARD_W + GAP)).max(1);
    (body_w.saturating_sub((cols + 1) * GAP) / cols).min(MAX_CARD_W)
}

/// `GridGeometry`'s own arithmetic, so the pin below measures the cap against the number of
/// cards the grid really mounts rather than against a restated guess.
fn mounted_cards(logical_w: u32, logical_h: u32) -> u32 {
    let cols = (logical_w.saturating_sub(GAP) / (MIN_CARD_W + GAP)).max(1);
    let row_h = drawn_card_width(logical_w) + CARD_TEXT_H + GAP;
    // `+ 1` for the partially-visible row, matching `cover_cap`.
    cols * (logical_h.div_ceil(row_h) + 1)
}

/// **The cap has to cover what the grid draws.** The lookup behind a card schedules against this
/// tier, so a cap under the mounted count leaves the overflow on placeholders until a scroll —
/// and it is the pitches, not the clamp, that decide: a cap derived from a card footprint the
/// grid doesn't use is wrong by a ratio at every size.
///
/// The margin is that `cover_cap` measures the *window* while the grid gets what's left of it
/// after the sidebar and the bands. Above the byte ceiling the guarantee stops, deliberately.
///
/// The one call site reads the cap off the window and the size off the content panel, which sits
/// between the window's own width and `Theme.content-min-w`; a wide window's sidebar and queue
/// panel can't take it that narrow, so the range is a superset. A narrower panel mounts fewer
/// cards but can step up to a larger tier, and with it a tighter byte ceiling, so every width in
/// that range is paired with the tier it derives. Checking either half against a spelled-out
/// constant would check the wrong pair.
#[test]
fn the_cap_covers_the_cards_the_grid_mounts() {
    /// `Theme.content-min-w`, the narrowest the shell lets the content panel get.
    const CONTENT_MIN_W: u32 = 452;
    let fallback = NonZeroUsize::new(48).unwrap_or(NonZeroUsize::MIN);

    for (w, h, scale) in [
        (1280, 720, 1.0),
        (1366, 768, 1.0),
        (1600, 900, 1.0),
        (1920, 1080, 1.0),
        (2560, 1440, 1.0),
        // A 4K panel at 1×, the case an entry-count ceiling could not cover.
        (3840, 2160, 1.0),
        // The same panel at 200%, and a 5K at 150%.
        (1920, 1080, 2.0),
        (2560, 1440, 1.5),
    ] {
        // Walked down from the window's own width, so the widest panel is always among them.
        for panel_w in (CONTENT_MIN_W..=w).rev().step_by(7) {
            let tier = super::cover_size(panel_w, scale);
            let cap = super::cover_cap(w, h, tier, fallback).get();
            let mounted = usize::try_from(mounted_cards(panel_w, h)).unwrap_or(usize::MAX);
            assert!(
                cap >= mounted,
                "a {panel_w}px panel in a {w}x{h} window at {scale}× derives a {tier}px tier and \
                 mounts {mounted} cards against a cap of {cap}, so the overflow can only paint \
                 placeholders"
            );
        }
    }
}

/// **The tier is the card's own physical size**, where it used to be a step off the scale factor
/// alone. That got the trade backwards: `GridGeometry` packs toward `min-card-w`, so a card is
/// *smallest* on the panels mounting the most of them, and a fixed pair of sizes made those
/// displays hold every buffer at roughly twice the pixels it drew.
#[test]
fn the_tier_follows_the_card_it_draws() {
    // A wider panel packs smaller cards, so at a fixed scale the tier never grows with the
    // display. That is the case the old constants over-paid for, and the whole 1× range sits
    // under the 256 they spent on it.
    let wide = super::cover_size(1920, 1.0);
    assert!(super::cover_size(2560, 1.0) <= wide);
    assert!(super::cover_size(3840, 1.0) <= super::cover_size(2560, 1.0));
    assert!(wide >= MIN_CARD_W, "a {wide}px tier can't cover a {MIN_CARD_W}px card");

    // Scale multiplies what the card occupies, so the tier follows it up.
    assert!(super::cover_size(1920, 1.5) > wide);
    assert!(super::cover_size(1920, 2.0) > super::cover_size(1920, 1.5));
    assert!(super::cover_size(1920, 2.0) >= MIN_CARD_W * 2);

    // A narrow panel packs one card, and the component stops that one at `MAX_CARD_W`: the tier
    // follows it to the ceiling and no further, where the packing alone asked for well past it.
    assert_eq!(super::cover_size(500, 1.0), MAX_CARD_W);

    // Nothing may exceed what the store keeps, however extreme the pairing.
    assert_eq!(
        super::cover_size(400, 4.0),
        tunebirch_artwork::media::image::artwork::STORE_MAX_DIM
    );
}

/// **The tier has to hold still through a resize drag.** It is re-derived on every winit `Resized`
/// and every move of the content panel's width, and a genuine `set_thumb_size` re-decodes every
/// cover the grid is drawing, so a size that flips between two steps as the window moves
/// re-decodes the visible set over and over, under the drag, on a pool two to four threads wide.
///
/// Sizing to the widest card a column count can pack is what holds it flat. The card itself
/// sweeps `min-card-w` up to that bound inside *every* column band, so a tier tracking it crosses
/// a step boundary twice a band — which is a screenful of decodes per crossing, not a rounding
/// difference.
#[test]
fn the_tier_holds_still_through_a_resize_drag() {
    const MAX_RETUNES: usize = 8;

    for scale in [1.0, 1.25, 1.5, 2.0] {
        let mut retunes = 0;
        let mut previous = None;
        for logical_w in 800..=3840 {
            let size = super::cover_size(logical_w, scale);
            if previous.is_some_and(|prev| prev != size) {
                retunes += 1;
            }
            previous = Some(size);
        }
        assert!(
            retunes <= MAX_RETUNES,
            "a drag from 800 to 3840 logical px at {scale}× retunes the tier {retunes} times, \
             past the {MAX_RETUNES} it can absorb — each one re-decodes every grid's covers"
        );
    }
}

/// **The tier may not land under the card a packed row draws.** Rust is handed the content
/// panel's width while each grid lays out in its own body, which is the whole panel on four pages
/// and the panel less Browse's `page-inset` at both edges on the fifth. The tier has to cover both,
/// or every card is upscaled from a tier too small for it, and `FemtoVG` minifies bilinear with no
/// mipmaps.
#[test]
fn the_tier_covers_the_card_in_every_grid_body() {
    /// Browse's `page-inset` (`pad-lg`) at both edges.
    const BROWSE_INSET: u32 = 32;

    for panel_w in (300_u32..=3840).step_by(7) {
        for body in [panel_w, panel_w - BROWSE_INSET] {
            for scale in [1.0, 1.5, 2.0] {
                let drawn = f64::from(drawn_card_width(body)) * scale;
                let tier = super::cover_size(panel_w, scale);
                // The store's own cap is the one honest exception — past it there is no sharper
                // source left to decode.
                if tier == tunebirch_artwork::media::image::artwork::STORE_MAX_DIM {
                    continue;
                }
                assert!(
                    f64::from(tier) >= drawn,
                    "a {panel_w}px content panel draws {drawn} px of card in a {body}px body at \
                     {scale}× against a {tier}px tier, so the covers upscale"
                );
            }
        }
    }
}

/// **A miss may not decode on the calling thread.** The lookup runs inside a Slint model getter,
/// so the caller is the event loop: a miss is handed to the decode pool and answered with the
/// placeholder, the card coming back on the bump that follows. A hit resolves inline, which is
/// what makes a re-entered tab paint on its first frame.
#[test]
fn a_miss_never_decodes_on_the_calling_thread() -> Result<(), Box<dyn std::error::Error>> {
    let tier = super::install_tier(crate::ui::fixtures::unrooted_paths());
    let (_tmp, path) = write_test_png(512)?;
    let path = path.to_str().ok_or("temp path is not UTF-8")?;

    assert_eq!(
        super::grid_cover(path).size().width,
        0,
        "a miss schedules and answers with the placeholder — decoding here is the regression, \
         one grid-tier decode per visible card in the frame that mounts the grid"
    );

    // What the scheduled decode will have done, without racing the pool for it.
    tier.prewarm(&[PathBuf::from(path)]);
    assert!(
        super::grid_cover(path).size().width > 0,
        "a cover already in the tier resolves inline"
    );
    Ok(())
}

/// The derived half of the relation the `const _` beside [`PROXY_COVER_DIM`] asserts for the
/// fallback: a proxy that equals a size the tier can be tuned to reads as current, and the
/// prewarm behind a re-entry skips it. On screen that is every card on the page keeping its soft
/// tile for the rest of the session.
#[test]
fn the_proxy_stays_under_every_size_the_tier_can_take() {
    for logical_w in [320, 480, 640, 960, 1280, 1920, 2560, 3840, 7680] {
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let size = super::cover_size(logical_w, scale);
            assert!(
                PROXY_COVER_DIM < size,
                "the tier answers {size} px at {logical_w} logical / {scale}x, which a \
                 {PROXY_COVER_DIM} px proxy would read as current"
            );
        }
    }
}

/// The window-less boot and a backend that answers nonsense both arrive here as a scale the tier
/// cannot use. Without the guard a zero or negative one clamps to `MIN_CARD_W`, and a `NaN` is
/// the `as u32` saturating to zero.
#[test]
fn a_scale_the_display_cannot_have_falls_back_to_one() {
    let sane = super::cover_size(1280, 1.0);
    for nonsense in [0.0, -2.0, f64::NAN] {
        assert_eq!(super::cover_size(1280, nonsense), sane, "scale {nonsense}");
    }
}
