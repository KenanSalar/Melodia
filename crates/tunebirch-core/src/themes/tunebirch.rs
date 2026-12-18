//! Tunebirch theme: 2 variants (Dark / Light), 6 accents, drawn from the app's logo.

#![expect(
    clippy::unreadable_literal,
    reason = "the hex literals are 0xRRGGBB colours, written as each theme publishes them"
)]

use super::{AccentDef, Palette, ThemeDef, Variant};

const DARK: Palette = Palette {
    base: 0x0d2423,
    mantle: 0x0a1d1c,
    crust: 0x071615,
    surface0: 0x153331,
    surface1: 0x1d403e,
    surface2: 0x274d4a,
    overlay0: 0x3d625e,
    overlay1: 0x5f817c,
    overlay2: 0x84a19b,
    text: 0xfff4e2,
    subtext0: 0xbfb29c,
    subtext1: 0xd9c7a8,
    border: 0x153331,
    card_control: 0x445a54,
    card_control_hover: 0x5b6d66,
    red: 0xf2787a,
    green: 0x8fd4a4,
    yellow: 0xf2cd6b,
};

const LIGHT: Palette = Palette {
    base: 0xfffaf1,
    mantle: 0xf6ecda,
    crust: 0xefe2cc,
    surface0: 0xebdcc3,
    surface1: 0xe0cfb2,
    surface2: 0xd4c1a2,
    overlay0: 0xc0ad8e,
    overlay1: 0x96887a,
    overlay2: 0x6f6a60,
    text: 0x0b2e2c,
    subtext0: 0x55625e,
    subtext1: 0x2f4a47,
    border: 0xe0cfb2,
    card_control: 0xcdbb9c,
    card_control_hover: 0xbfac8b,
    red: 0xc4362f,
    green: 0x2f8a4e,
    yellow: 0xc88a12,
};

const VARIANTS: &[Variant] = &[
    Variant { id: "dark", name: "Dark", palette: DARK, mantle_unfocused: None },
    Variant { id: "light", name: "Light", palette: LIGHT, mantle_unfocused: None },
];

const ACCENTS: &[AccentDef] = &[
    AccentDef {
        id: "apricot",
        name: "Apricot",
        per_variant: &[("dark", 0xf79a62), ("light", 0xb8561c)],
    },
    AccentDef {
        id: "petrol",
        name: "Petrol",
        per_variant: &[("dark", 0x5fb6ad), ("light", 0x0f5e5a)],
    },
    AccentDef { id: "sand", name: "Sand", per_variant: &[("dark", 0xd9c7a8), ("light", 0x7d6748)] },
    AccentDef {
        id: "coral",
        name: "Coral",
        per_variant: &[("dark", 0xf48a7f), ("light", 0xc0473d)],
    },
    AccentDef { id: "sage", name: "Sage", per_variant: &[("dark", 0xa3c99a), ("light", 0x4d7a45)] },
    AccentDef { id: "sky", name: "Sky", per_variant: &[("dark", 0x8cc4e8), ("light", 0x2c6e9a)] },
];

pub static TUNEBIRCH: ThemeDef = ThemeDef {
    id: "tunebirch",
    name: "Tunebirch",
    variants: VARIANTS,
    accents: ACCENTS,
    default_variant: "dark",
    default_accent: "apricot",
    supports_system_mode: true,
    system_dark_variant: "dark",
    system_light_variant: "light",
};
