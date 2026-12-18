//! Pluggable theme registry of static `ThemeDef`s, hand-kept hex except Material 3's variants,
//! generated as [`material3`] describes. Nothing here names a Slint type: `ui::appearance` writes
//! the brushes, so a crate wanting a palette needn't carry `tunebirch-ui`.

pub mod catppuccin;
pub mod gnome;
pub mod kde;
pub mod macos;
pub mod material3;
pub mod tunebirch;
pub mod windows;

pub mod palette;
pub mod system_color_state;

pub use palette::{
    AccentDef, CARD_CONTROL_HOVER_PERCENT, CARD_CONTROL_PERCENT, MATERIAL_YOU_ACCENT_ID, Palette,
    SYSTEM_VARIANT_ID, ThemeDef, Variant, is_light_hex, on_accent_hex, toward,
};
pub use system_color_state::SystemColorState;

static REGISTRY: &[&ThemeDef] = &[
    &catppuccin::CATPPUCCIN,
    &gnome::GNOME,
    &kde::KDE,
    &macos::MACOS,
    &material3::MATERIAL3,
    &tunebirch::TUNEBIRCH,
    &windows::WINDOWS,
];

/// All registered themes in display order.
pub fn registry() -> &'static [&'static ThemeDef] {
    REGISTRY
}

/// Find a theme by id; falls back to Catppuccin if the id is unknown.
pub fn get(id: &str) -> &'static ThemeDef {
    registry().iter().copied().find(|t| t.id == id).unwrap_or(&catppuccin::CATPPUCCIN)
}

/// Index of `theme_id` in [`registry`], or 0 (Catppuccin) on miss.
pub fn theme_index(theme_id: &str) -> usize {
    registry().iter().position(|t| t.id == theme_id).unwrap_or(0)
}

/// Index of `variant_id` in `theme.variants`, or 0 on miss.
pub fn variant_index(theme: &ThemeDef, variant_id: &str) -> usize {
    theme.variants.iter().position(|v| v.id == variant_id).unwrap_or(0)
}

/// Index of `accent_id` in `theme.accents`, or 0 on miss.
pub fn accent_index(theme: &ThemeDef, accent_id: &str) -> usize {
    theme.accents.iter().position(|a| a.id == accent_id).unwrap_or(0)
}

#[cfg(test)]
#[path = "tests/registry_tests.rs"]
mod tests;
