use super::{ICON_SVG, METAINFO_XML};

#[test]
fn icon_svg_is_non_empty() {
    // Against an `include_bytes!` resolving to a moved or unreadable asset.
    assert!(!ICON_SVG.is_empty(), "compiled-in icon payload must not be empty");
    assert_eq!(ICON_SVG.first(), Some(&b'<'), "compiled-in icon must look like an SVG");
}

#[test]
fn metainfo_declares_expected_component() {
    // The identity fields software centres key on, plus the `launchable` that
    // must match the installed desktop-id: drift there breaks the entry ↔
    // component merge, and the app lists with no name, developer or licence.
    for needle in &[
        "<id>io.github.kenansalar.Tunebirch</id>",
        "<name>Tunebirch</name>",
        "<project_license>AGPL-3.0-or-later</project_license>",
        "<launchable type=\"desktop-id\">io.github.kenansalar.Tunebirch.desktop</launchable>",
        "<developer id=\"io.github.kenansalar\">",
    ] {
        assert!(METAINFO_XML.contains(needle), "metainfo missing `{needle}`; got:\n{METAINFO_XML}");
    }
}
