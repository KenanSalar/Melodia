#![expect(
    clippy::unreadable_literal,
    reason = "the hex literals are 0xRRGGBB colours, written as each theme publishes them"
)]

use super::*;
use crate::themes::palette::{LUMA_B, LUMA_G, LUMA_R, LUMA_THRESHOLD, on_accent_hex};

#[test]
fn registry_lists_seven_themes_in_display_order() {
    let ids: Vec<_> = registry().iter().map(|t| t.id).collect();
    assert_eq!(
        ids,
        vec![
            "catppuccin",
            "gnome-adwaita",
            "kde-breeze",
            "macos",
            "material3",
            "tunebirch",
            "windows-fluent",
        ],
    );
}

#[test]
fn unknown_theme_id_falls_back_to_catppuccin() {
    assert_eq!(get("not-a-theme").id, "catppuccin");
}

#[test]
fn catppuccin_mauve_matches_the_published_hex() {
    let theme = get("catppuccin");
    assert_eq!(theme.accent_hex("mauve", "mocha"), Some(0xcba6f7));
    assert_eq!(theme.accent_hex("mauve", "latte"), Some(0x8839ef));
    assert_eq!(theme.accent_hex("mauve", "frappe"), Some(0xca9ee6));
}

#[test]
fn unknown_accent_or_variant_returns_none_or_first_variant() {
    let theme = get("catppuccin");
    assert_eq!(theme.accent_hex("not-an-accent", "mocha"), None);
    // Unknown variant on a known accent: falls back to the first variant
    // listed for that accent (latte for Catppuccin).
    assert_eq!(theme.accent_hex("mauve", "not-a-variant"), Some(0x8839ef));
}

#[test]
fn gnome_dark_semantics_match_adwaita_tokens() {
    // Adwaita's error / warning / success tokens.
    let gnome = get("gnome-adwaita");
    let dark = gnome.variant("dark");
    assert!(dark.is_some(), "gnome dark variant must exist");
    let Some(dark) = dark else { return };
    let p = &dark.palette;
    assert_eq!(p.red, 0xc01c28);
    assert_eq!(p.green, 0x57e389);
    assert_eq!(p.yellow, 0xf6d32d);
}

#[test]
fn every_variant_defines_three_distinct_semantic_colours() {
    // The regression guard for the grey traffic lights: `red` / `green` /
    // `yellow` drive the macOS-style titlebar cluster, the success / warning
    // toasts and the star rating, so a palette that leaves one sitting on a
    // neutral from the surface ramp turns those signals grey. There is no
    // struct-update fallback left to make that happen silently, but a
    // hand-written table can still paste the wrong hex in.
    for theme in registry() {
        for variant in theme.variants {
            let p = &variant.palette;
            let where_ = format!("{}/{}", theme.id, variant.id);
            for (name, semantic) in [("red", p.red), ("green", p.green), ("yellow", p.yellow)] {
                for (neutral_name, neutral) in
                    [("overlay0", p.overlay0), ("overlay1", p.overlay1), ("overlay2", p.overlay2)]
                {
                    assert_ne!(
                        semantic, neutral,
                        "{where_}: {name} must not be the {neutral_name} neutral",
                    );
                }
            }
            assert_ne!(p.red, p.green, "{where_}: red and green must differ");
            assert_ne!(p.red, p.yellow, "{where_}: red and yellow must differ");
            assert_ne!(p.green, p.yellow, "{where_}: green and yellow must differ");
        }
    }
}

fn luma(rgb: u32) -> f64 {
    let [_, r, g, b] = rgb.to_be_bytes();
    LUMA_R * f64::from(r) + LUMA_G * f64::from(g) + LUMA_B * f64::from(b)
}

/// The reason the two slots exist: most palettes keep `surface1` all but level with the card, so a
/// control filled with it disappeared into the card it sat on.
#[test]
fn every_card_control_stands_further_off_its_card_than_surface1() {
    for theme in registry() {
        for variant in theme.variants {
            let p = &variant.palette;
            let off_the_card = |fill: u32| (luma(fill) - luma(p.surface0)).abs();

            assert!(
                off_the_card(p.card_control) > off_the_card(p.surface1),
                "{}/{}: card_control sits no further off the card than surface1",
                theme.id,
                variant.id,
            );
        }
    }
}

/// Lifted on a dark card and sunk on a light one, with the hover a step further the same way. A
/// table may tune either slot, but not turn it back toward the card.
#[test]
fn every_card_control_runs_from_its_card_toward_its_text() {
    for theme in registry() {
        for variant in theme.variants {
            let p = &variant.palette;
            let ramp = [p.surface0, p.card_control, p.card_control_hover, p.text].map(luma);

            assert!(
                ramp.is_sorted_by(|a, b| a < b) || ramp.is_sorted_by(|a, b| a > b),
                "{}/{}: card, control, hover and text don't run one way: {ramp:?}",
                theme.id,
                variant.id,
            );
        }
    }
}

#[test]
fn toward_at_zero_percent_stays_on_the_start() {
    assert_eq!(toward(0x102030, 0xa0b0c0, 0), 0x102030);
}

#[test]
fn toward_at_a_hundred_percent_lands_on_the_target() {
    assert_eq!(toward(0x102030, 0xa0b0c0, 100), 0xa0b0c0);
}

/// Unclamped, `100 - percent` underflows.
#[test]
fn toward_past_a_hundred_percent_stays_on_the_target() {
    assert_eq!(toward(0x102030, 0xa0b0c0, 101), 0xa0b0c0, "one past");
    assert_eq!(toward(0x102030, 0xa0b0c0, u32::MAX), 0xa0b0c0, "the far end");
}

/// Red rises to 2.7 and green sinks to 5.9, where truncating would land each a step off; blue
/// holds. A channel read from its neighbour shows too, each moving its own way.
#[test]
fn toward_rounds_each_channel_to_its_nearest_step() {
    assert_eq!(toward(0x000840, 0x090140, 30), 0x030640);
}

#[test]
fn theme_index_matches_registry_order() {
    assert_eq!(theme_index("catppuccin"), 0);
    assert_eq!(theme_index("gnome-adwaita"), 1);
    assert_eq!(theme_index("kde-breeze"), 2);
    assert_eq!(theme_index("macos"), 3);
    assert_eq!(theme_index("material3"), 4);
    assert_eq!(theme_index("tunebirch"), 5);
    assert_eq!(theme_index("windows-fluent"), 6);
    // Unknown id falls back to 0.
    assert_eq!(theme_index("not-a-theme"), 0);
}

#[test]
fn variant_and_accent_index_lookups_round_trip() {
    let theme = get("catppuccin");
    assert_eq!(variant_index(theme, "mocha"), 3);
    assert_eq!(variant_index(theme, "latte"), 0);
    assert_eq!(variant_index(theme, "not-a-variant"), 0);

    assert_eq!(accent_index(theme, "mauve"), 3);
    assert_eq!(accent_index(theme, "rosewater"), 0);
    assert_eq!(accent_index(theme, "not-an-accent"), 0);
}

#[test]
fn on_accent_picks_dark_text_for_light_accent() {
    // Light accent (Catppuccin Mocha mauve = #cba6f7) → dark text.
    assert_eq!(on_accent_hex(0xcba6f7), 0x001e1e2e);
    // Dark accent (Catppuccin Latte mauve = #8839ef) → light text.
    assert_eq!(on_accent_hex(0x8839ef), 0x00ffffff);
    // Pure white → dark text; pure black → light text.
    assert_eq!(on_accent_hex(0x00ffffff), 0x001e1e2e);
    assert_eq!(on_accent_hex(0x00000000), 0x00ffffff);
}

const THEME_SLINT: &str = include_str!("../../../../tunebirch-ui/ui/theme.slint");

/// Whitespace-normalized, so re-wrapping a Slint expression doesn't fail a pin.
fn theme_slint_flat() -> String {
    THEME_SLINT.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `theme.slint`'s `Theme.is-light` is a hand-copy of the luma test inside
/// `on_accent_hex`. Nothing links the two, so pin the copy — a silent
/// divergence here is exactly the bug that put `accent-text` on the destructive
/// confirm button.
#[test]
fn theme_slint_is_light_matches_on_accent_hex() {
    // The weights and threshold come off the Rust consts, so the pin holds in
    // both directions rather than only catching an edit to the Slint copy.
    let expected = format!(
        "return ({LUMA_R} * fill.red + {LUMA_G} * fill.green + {LUMA_B} * fill.blue) \
         / 255 > {LUMA_THRESHOLD};"
    );

    assert!(
        theme_slint_flat().contains(&expected),
        "theme.slint's `is-light` drifted from `on_accent_hex` — update both or neither"
    );
}

/// The other half: `ink-on` picks the same two inks `on_accent_hex` returns.
#[test]
fn theme_slint_ink_on_picks_the_same_inks_as_on_accent_hex() {
    let dark_ink = on_accent_hex(0x00ffffff);
    let light_ink = on_accent_hex(0x00000000);
    let expected = format!("return root.is-light(fill) ? #{dark_ink:06x} : #{light_ink:06x};");

    assert!(
        theme_slint_flat().contains(&expected),
        "theme.slint's `ink-on` drifted from `on_accent_hex` — update both or neither"
    );
}

/// `accent_hex` has cases and this ladder over it had none, which is the wrong way round:
/// `ui::appearance::theme_apply` calls the resolver twice and the raw lookup never. A first
/// rung that fell through would repaint every theme in its default accent, and every existing
/// case here would still pass.
#[test]
fn a_listed_accent_resolves_to_its_own_hex_and_not_the_defaults() {
    let m3 = get("material3");
    assert_ne!(m3.default_accent, "red", "the fixture needs an accent that is not the default");
    assert_eq!(m3.resolved_accent_hex("red", "dark"), 0xffb4ab);
}

/// `MATERIAL_YOU_ACCENT_ID` is deliberately in no theme's `accents` list, so this rung is not
/// a defensive arm: it is what paints while the accent is set to Material You and no dynamic
/// palette exists yet, which is every launch before the first track's artwork lands.
///
/// Both variants, because the fallback has to pick the default accent **in the variant it was
/// asked about** — one that answered out of `default_variant` instead would paint a dark
/// accent onto a light theme and read as a theming bug rather than a resolver one.
#[test]
fn an_accent_no_theme_lists_falls_back_to_the_default_in_the_same_variant() {
    let m3 = get("material3");
    assert!(
        m3.accent(MATERIAL_YOU_ACCENT_ID).is_none(),
        "the dynamic accent is resolved at paint time and must stay out of the static list"
    );
    assert_eq!(m3.resolved_accent_hex(MATERIAL_YOU_ACCENT_ID, "dark"), 0xd0bcff);
    assert_eq!(m3.resolved_accent_hex(MATERIAL_YOU_ACCENT_ID, "light"), 0x6750a4);
}

#[test]
fn resolve_system_variant_picks_dark_or_light_pair() {
    // Catppuccin maps System → Mocha (dark) / Latte (light).
    let cat = get("catppuccin");
    assert!(cat.supports_system_mode);
    assert_eq!(cat.resolve_system_variant("dark").id, "mocha");
    assert_eq!(cat.resolve_system_variant("light").id, "latte");
    // Unknown OS theme strings are treated as dark — same as the XDG
    // portal's "no preference" value.
    assert_eq!(cat.resolve_system_variant("").id, "mocha");

    // Two-variant themes (KDE, GNOME, …) reuse their canonical ids.
    let kde = get("kde-breeze");
    assert_eq!(kde.resolve_system_variant("dark").id, "dark");
    assert_eq!(kde.resolve_system_variant("light").id, "light");
}

#[test]
fn the_system_shade_follows_the_os_theme() {
    let cat = get("catppuccin");
    assert_eq!(cat.shade_for(SYSTEM_VARIANT_ID, "light").id, "latte");
    assert_eq!(cat.shade_for(SYSTEM_VARIANT_ID, "dark").id, "mocha");
}

#[test]
fn a_named_shade_ignores_the_os_theme() {
    assert_eq!(get("catppuccin").shade_for("latte", "dark").id, "latte");
}

/// A variant id a later build dropped, or a hand edit mistyped, paints the theme's default. Every
/// swatch and brush reads its shade through here, so none of them can fall back somewhere else.
#[test]
fn an_unknown_shade_paints_the_default_variant() {
    let cat = get("catppuccin");
    assert_eq!(cat.shade_for("bogus", "light").id, cat.default_variant);
    assert_eq!(cat.shade_for("", "light").id, cat.default_variant);
}

#[test]
fn every_theme_default_variant_and_accent_resolve() {
    for theme in registry() {
        assert!(
            theme.variant(theme.default_variant).is_some(),
            "{}: default_variant {:?} not in variants",
            theme.id,
            theme.default_variant,
        );
        assert!(
            theme.accent(theme.default_accent).is_some(),
            "{}: default_accent {:?} not in accents",
            theme.id,
            theme.default_accent,
        );
        // The default accent must have a hex defined for the default variant.
        assert!(
            theme.accent_hex(theme.default_accent, theme.default_variant).is_some(),
            "{}: default accent hex missing for default variant",
            theme.id,
        );
    }
}

/// `hex_in` answers a variant the accent has no colour for with its first colour, so a mistyped
/// key paints one shade's accent on another with nothing failing.
#[test]
fn every_accent_has_a_colour_in_every_variant() {
    for theme in registry() {
        let mut variants: Vec<&str> = theme.variants.iter().map(|variant| variant.id).collect();
        variants.sort_unstable();
        for accent in theme.accents {
            let mut keyed: Vec<&str> =
                accent.per_variant.iter().map(|&(variant, _)| variant).collect();
            keyed.sort_unstable();

            assert_eq!(keyed, variants, "{}: accent {:?}", theme.id, accent.id);
        }
    }
}

/// A System half naming no variant paints the default one, whichever way the desktop leans.
#[test]
fn every_system_chip_maps_to_variants_the_theme_has() {
    for theme in registry().iter().filter(|theme| theme.supports_system_mode) {
        for (half, variant) in
            [("dark", theme.system_dark_variant), ("light", theme.system_light_variant)]
        {
            assert!(
                theme.variant(variant).is_some(),
                "{}: system {half} names {variant:?}, which is not one of its variants",
                theme.id,
            );
        }
    }
}
