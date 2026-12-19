use std::path::PathBuf;

use super::{DESKTOP_ENTRY, for_launcher};

#[test]
fn for_launcher_swaps_the_packaged_command_for_the_absolute_path() {
    let exec = PathBuf::from("/home/user/.local/share/Tunebirch/Tunebirch");
    let rendered = for_launcher(&exec);
    assert!(
        rendered.contains("Exec=/home/user/.local/share/Tunebirch/Tunebirch %F"),
        "Exec= line must carry the absolute path and keep its field code; got:\n{rendered}"
    );
    assert!(
        !rendered.contains("Exec=tunebirch "),
        "the packaged command must be swapped out; got:\n{rendered}"
    );
}

#[test]
fn for_launcher_preserves_mime_block() {
    let exec = PathBuf::from("/usr/bin/tunebirch");
    let rendered = for_launcher(&exec);
    assert!(rendered.contains("audio/flac"));
    assert!(rendered.contains("audio/mpeg"));
    assert!(rendered.contains("audio/mp4"));
    assert!(rendered.contains("audio/ogg"));
    // Same single-key invariant the spec mandates; mirrors the
    // assertion in `the_desktop_entry_declares_every_audio_type_once`.
    let mime_keys = rendered.match_indices("\nMimeType=").count();
    assert_eq!(
        mime_keys, 1,
        "rendered entry must have exactly one MimeType= key, found {mime_keys}; got:\n{rendered}"
    );
}

/// Shell-like quoting: an unquoted path with a space is two arguments and the
/// launcher runs neither.
#[test]
fn for_launcher_quotes_a_path_with_spaces() {
    let exec = PathBuf::from("/home/User Name/.local/share/Tunebirch/Tunebirch");
    let rendered = for_launcher(&exec);
    assert!(
        rendered.contains("Exec=\"/home/User Name/.local/share/Tunebirch/Tunebirch\" %F"),
        "a path with a space must be quoted with the field code left outside; got:\n{rendered}"
    );
}

/// The common case stays unquoted, as `install-linux.sh` writes it, or every
/// tarball install's first launch rewrites its entry.
#[test]
fn for_launcher_leaves_an_ordinary_path_unquoted() {
    let exec = PathBuf::from("/home/user/.local/share/Tunebirch/Tunebirch");
    let rendered = for_launcher(&exec);
    assert!(!rendered.contains('"'), "no quoting was called for; got:\n{rendered}");
}

/// The odd-looking count, pinned so it can't be "simplified" back to two: the
/// desktop-entry `string` unescape halves it before the shell-like quoting sees
/// it, so each layer needs its own.
#[test]
fn for_launcher_escapes_a_backslash_for_both_unescaping_layers() {
    let exec = PathBuf::from(r"/home/od\d/Tunebirch");
    let rendered = for_launcher(&exec);
    assert!(
        rendered.contains(r#"Exec="/home/od\\\\d/Tunebirch" %F"#),
        "a literal backslash must survive both layers as four; got:\n{rendered}"
    );
}

/// Every Linux format installs this one file, so a type it lacks is one no format offers Tunebirch
/// for under "Open with". Hand-maintained rather than derived from
/// `utils::audio_ext::AUDIO_EXTENSIONS`, because the two don't correspond: freedesktop maps `.oga`
/// to four types and `.caf` to none.
#[test]
fn the_desktop_entry_declares_every_audio_type_once() {
    const AUDIO_TYPES: &[&str] = &[
        "audio/mpeg",
        "audio/flac",
        "audio/x-flac",
        "audio/mp4",
        "audio/x-m4a",
        "audio/x-m4b",
        "audio/ogg",
        "audio/x-vorbis+ogg",
        "audio/x-flac+ogg",
        "audio/x-opus+ogg",
        "audio/wav",
        "audio/x-wav",
        "audio/aac",
        "audio/x-aac",
        "audio/aiff",
        "audio/x-aiff",
        "audio/x-aifc",
        "audio/x-matroska",
        "application/x-cue",
    ];

    let declared: Vec<&str> = DESKTOP_ENTRY
        .lines()
        .find_map(|line| line.strip_prefix("MimeType="))
        .map_or_default(|types| types.trim_suffix(';').split(';').collect());
    assert_eq!(
        declared, AUDIO_TYPES,
        "every Linux format offers Tunebirch for exactly the types this line lists"
    );

    // A key may appear at most once per group, and a copy-paste duplicating the
    // whole MIME line has shipped once. Anchored at a line start so a mention in
    // a header comment can't count.
    let mime_keys = DESKTOP_ENTRY.match_indices("\nMimeType=").count();
    assert_eq!(
        mime_keys, 1,
        "the desktop entry must have exactly one MimeType= key, found {mime_keys}; got:\n{DESKTOP_ENTRY}"
    );
}

/// A blanked or trimmed entry still installs, into a launcher tile that can't start Tunebirch or
/// group its window.
#[test]
fn the_desktop_entry_carries_the_keys_launchers_read() {
    for key in &[
        "Type=Application",
        "Name=Tunebirch",
        "Icon=tunebirch",
        "StartupWMClass=io.github.kenansalar.Tunebirch",
        "Keywords=",
        // The command every package installs, which `for_launcher` swaps out. `%F` is what
        // hands the app the files it was opened with: `%U` would need `file://` decoded, and
        // `%f` starts one process per file.
        "Exec=tunebirch %F",
    ] {
        assert!(
            DESKTOP_ENTRY.contains(key),
            "the desktop entry is missing `{key}`; got:\n{DESKTOP_ENTRY}"
        );
    }
}

/// `install-linux.sh` seds the `Exec=` of the *same file* every package ships, to
/// make the command absolute. Anchored at `.*` it ate the field code too, so `%F`
/// lived in the packages and died in the tarball with nothing able to tell.
#[test]
fn the_tarball_installer_rewrite_keeps_the_field_code() {
    const INSTALLER: &str = include_str!("../../../../../../packaging/install-linux.sh");

    assert!(
        INSTALLER.contains("s|^Exec=[^ ]*|"),
        "install-linux.sh must replace only the command token; got:\n{INSTALLER}"
    );
    assert!(
        !INSTALLER.contains("s|^Exec=.*|"),
        "install-linux.sh's `.*` swallows everything after the command, field code included"
    );
}
