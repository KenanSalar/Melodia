const GLOBAL: &str = include_str!("../../../../../tunebirch-ui/ui/globals/onboarding.slint");
const OVERLAY: &str =
    include_str!("../../../../../tunebirch-ui/ui/components/onboarding/onboarding-overlay.slint");
const CALLBACKS: &str = include_str!("../callbacks/mod.rs");

/// The panel count Slint declares today. Kept local so a change to `Onboarding.step-count` doesn't
/// silently rewrite what these assert.
const PANELS: usize = 3;

/// `Onboarding.step-count` is the sole definition of how many panels there are — the footer's
/// Next/Done split and Rust's `advance` clamp both read it — but the step dots and the body
/// branches are spelled out, Slint having no way to iterate an integer.
///
/// So three numbers have to agree and nothing in the build notices when they don't: a fourth panel
/// without a bump is unreachable past the third, a bump without a branch shows an empty card with
/// a live Done button, and a dot array left behind just miscounts the progress the user sees.
#[test]
fn the_step_count_matches_the_panels_and_the_dots() {
    let declared = GLOBAL
        .split_once("out property <int> step-count:")
        .and_then(|(_, rest)| rest.split_once(';'))
        .and_then(|(digits, _)| digits.trim().parse::<usize>().ok());
    assert_eq!(declared, Some(PANELS), "Onboarding.step-count is not the {PANELS} spelled here");

    let branches = OVERLAY.matches("if Onboarding.step ==").count();
    assert_eq!(branches, PANELS, "the overlay mounts {branches} panel branches, not {PANELS}");

    // `for i in [0, 1, 2]:` — the element list, not a `name: [...];` binding, so
    // `tunebirch_testkit::array_body` doesn't reach it.
    let dots = OVERLAY
        .split_once("for i in [")
        .and_then(|(_, rest)| rest.split_once(']'))
        .map(|(body, _)| body.split(',').count());
    assert_eq!(dots, Some(PANELS), "the step-dot array is not {PANELS} long: {dots:?}");
}

/// Every way out of the card means the same thing, and the flag is spent on the way rather than on
/// reaching the last panel: the backdrop, Escape, Skip and Done all reach `dismiss`.
///
/// The guard is what keeps that idempotent — `dismiss` is an `Fn`, and a second Escape inside the
/// fade would otherwise queue a second persist and a second unmount timer.
#[test]
fn a_second_dismiss_inside_the_fade_is_a_no_op() {
    assert!(
        CALLBACKS.contains("if !onboarding.get_open() {"),
        "dismiss must early-out once `open` is already false"
    );
}

/// The three inputs `install` decides on, and the one that is easy to get backwards.
///
/// `None` is a `settings.json` that exists and won't read — a missing or corrupt one defaults, so
/// a fresh install is the `Some`-at-`0` case below. Treating `None` as "already seen" reads as the
/// cautious choice and fails the wrong way: the install least able to answer for itself loses the
/// one surface that would.
#[test]
fn the_card_is_owed_on_a_fresh_or_unreadable_install_and_not_on_a_settled_one() {
    use tunebirch_app::services::settings::{ONBOARDING_VERSION, OnboardingFlags, SettingsData};

    let fresh = SettingsData { onboarding: OnboardingFlags::default(), ..default_settings() };
    let seen = SettingsData {
        onboarding: OnboardingFlags { onboarding_version: ONBOARDING_VERSION },
        ..default_settings()
    };

    assert!(super::card_is_owed(None), "an unreadable settings.json must still show the card");
    assert!(super::card_is_owed(Some(&fresh)), "a revision of 0 is owed the card");
    assert!(!super::card_is_owed(Some(&seen)), "a settled install must not be shown the card");
}

/// `dismiss` is an `Fn`, so a second Escape inside the fade re-enters it, and the About row can
/// dismiss a re-opened card again in the same session. Running the held work twice spawns a second
/// daily updater task against the same event channel.
#[test]
fn the_deferred_work_runs_once_however_many_times_it_is_asked() {
    let runs = std::rc::Rc::new(std::cell::Cell::new(0_u32));
    let counted = std::rc::Rc::clone(&runs);
    let deferred = super::DeferredOnce::new(move || counted.set(counted.get() + 1));

    deferred.run();
    deferred.run();
    deferred.run();

    assert_eq!(runs.get(), 1, "the deferred surfaces must not stack up on repeated dismissals");
}

/// A launch that opens no card still owes the deferred work immediately — which is every launch
/// after the first, so a regression here silently retires the update check for settled installs.
#[test]
fn a_settled_install_is_still_owed_its_deferred_work() {
    let ran = std::rc::Rc::new(std::cell::Cell::new(false));
    let flag = std::rc::Rc::clone(&ran);
    let deferred = super::DeferredOnce::new(move || flag.set(true));

    assert!(!ran.get(), "nothing runs before it is asked for");
    deferred.run();

    assert!(ran.get());
}

/// `SettingsData::default()` reaches the desktop and locale environment variables through its
/// serde defaults, so it is read under the shared lock like every other deliberate reader.
fn default_settings() -> tunebirch_app::services::settings::SettingsData {
    tunebirch_testkit::reading_env(tunebirch_app::services::settings::SettingsData::default)
}
