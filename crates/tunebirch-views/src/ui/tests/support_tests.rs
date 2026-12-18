const ROUTER: &str = include_str!("../shell/notifications.rs");
const SECTION: &str =
    include_str!("../../../../tunebirch-ui/ui/views/settings/about-section.slint");

/// The toast's action is only worth having if it reaches the callback the About card's own
/// button reaches; otherwise the toast opens nothing.
#[test]
fn the_support_toast_and_the_card_open_the_same_page() {
    let (_, after_arm) =
        ROUTER.split_once("NotificationKind::SupportPrompt =>").unwrap_or_default();
    let arm = after_arm.split_once('\n').map_or_default(|(arm, _)| arm);

    assert!(
        arm.contains("invoke_open_kofi()"),
        "the support arm must call the same callback the card's button does"
    );
    assert!(
        SECTION.contains("Settings.open-kofi()"),
        "the About card no longer wires `open-kofi` — the toast now points somewhere \
         the card doesn't"
    );
}

/// The mark rides in the button rather than in the icon font, so it is the one control
/// in the card that can't be checked by reading a ligature name. `colorize` would
/// flatten a three-colour trade mark onto one brush, which is both the wrong rendering
/// and the wrong thing to do to someone else's logo.
#[test]
fn the_kofi_mark_is_an_unrecoloured_image() {
    let (_, kofi_button) = SECTION.split_once("label: root.kofi-label;").unwrap_or_default();
    let (_, after) = kofi_button.split_once("leading-image:").unwrap_or_default();
    let mount = after.split_once(';').map_or_default(|(value, _)| value);

    assert!(
        mount.contains("assets/icons/kofi-symbol.svg"),
        "the About card's support button no longer mounts the Ko-fi mark"
    );
    assert!(!SECTION.contains("colorize"), "the Ko-fi mark must keep its own colours");
}
