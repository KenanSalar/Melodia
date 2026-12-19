//! The `.desktop` entry every Linux package ships, rendered to run the binary at a given path: the
//! launcher a tarball install deploys and the entry that starts Tunebirch at login.

use std::path::Path;

use super::launch::HIDDEN_FLAG;

const DESKTOP_ENTRY: &str =
    include_str!(concat!("../../../../../packaging/", tunebirch_core::brand_app_id!(), ".desktop"));

/// The command a package puts on `$PATH` and its field code, which each render replaces.
const PACKAGED_EXEC: &str = concat!("Exec=", tunebirch_core::brand_slug!(), " %F");

/// Hands the binary the files it opens, by its path: a tarball install isn't on `$PATH`.
pub(super) fn for_launcher(exe: &Path) -> String {
    let command = quote_exec(&exe.display().to_string());
    DESKTOP_ENTRY.replace(PACKAGED_EXEC, &format!("Exec={command} %F"))
}

/// Starts the binary hidden in the tray. `TryExec=` has the session skip the entry once the binary
/// is gone, which no package's uninstall can clear out of a user's config.
pub(super) fn for_login(exe: &Path) -> String {
    let path = exe.display().to_string();
    let command = quote_exec(&path);
    // A plain string, so a literal backslash takes only the string type's escape.
    let try_exec = path.replace('\\', r"\\");
    DESKTOP_ENTRY
        .replace(PACKAGED_EXEC, &format!("Exec={command} {HIDDEN_FLAG}\nTryExec={try_exec}"))
}

/// `Exec=` is parsed with shell-like quoting, so a home directory with a space would split in two.
/// Quoted only when needed, an unquoted command being what the packaged entry ships;
/// `install-linux.sh` makes the same call.
fn quote_exec(command: &str) -> String {
    const RESERVED: &[char] = &[
        ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(',
        ')', '`',
    ];

    if !command.contains(RESERVED) {
        return command.to_owned();
    }

    let mut quoted = String::with_capacity(command.len() + 2);
    quoted.push('"');
    for ch in command.chars() {
        match ch {
            // Two layers unescape this, the desktop-entry string type before the shell-like
            // quoting, so a literal backslash owes an escape to each and lands as four.
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '$' | '`' => {
                quoted.push('\\');
                quoted.push(ch);
            }
            _ => quoted.push(ch),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
#[path = "tests/desktop_entry_tests.rs"]
mod tests;
