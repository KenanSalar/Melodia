//! Which root a boot lands on: the environment override, and the two the build's shape picks
//! between when there isn't one. Then how an artwork file under it is stored and found again, the
//! spelling being what only Windows can get wrong.
//!
//! Everything under the root is [`Paths::rooted_at`], which `crates/tunebirch/tests/headless.rs`
//! covers by handing it a tempdir. The choice above it decides which database opens.

use super::*;
use tunebirch_testkit::with_env_var;

/// The override and the path it is spelled as. Joined rather than written out, so the separator
/// is the platform's; a working directory that can't be rendered back is worth reporting rather
/// than quietly passing.
fn override_root(name: &str) -> AppResult<(PathBuf, String)> {
    let path = std::env::current_dir()?.join(name);
    let spelled = path
        .to_str()
        .ok_or_else(|| AppError::settings_msg("test needs a UTF-8 working directory"))?
        .to_owned();
    Ok((path, spelled))
}

/// The override exists to point a dev build at real data, so it has to beat the shape rather than
/// merely stand in when there is none.
#[test]
fn the_override_wins_over_either_build_shape() -> AppResult<()> {
    let (root, spelled) = override_root("override-root")?;

    for is_dev in [true, false] {
        let resolved = with_env_var(DATA_DIR_ENV, Some(&spelled), || Paths::data_root_for(is_dev))?;

        assert_eq!(resolved, root, "the override should decide it, is_dev = {is_dev}");
    }
    Ok(())
}

/// `single_instance` hashes the resolved root for its socket name, so a value left relative keys
/// two working directories onto one socket and two spellings of one directory onto two.
#[test]
fn a_relative_override_comes_back_absolute() -> AppResult<()> {
    let resolved =
        with_env_var(DATA_DIR_ENV, Some("relative-root"), || Paths::data_root_for(true))?;

    assert_eq!(resolved, std::env::current_dir()?.join("relative-root"));
    Ok(())
}

/// The spelling `absolute` keeps rather than closes. Asserted on the bytes because that is what
/// `single_instance` hashes; `Path` compares by component, so both forms pass `assert_eq!` already.
#[test]
fn a_trailing_separator_spells_the_same_root() -> AppResult<()> {
    let (root, spelled) = override_root("trailing-root")?;
    let slashed = format!("{spelled}{}", std::path::MAIN_SEPARATOR_STR);

    let resolved = with_env_var(DATA_DIR_ENV, Some(&slashed), || Paths::data_root_for(true))?;

    assert_eq!(resolved.as_os_str(), root.as_os_str());
    Ok(())
}

/// An exported-but-empty variable is the shape a shell leaves behind, and it means the same as
/// unset everywhere else in the tree.
#[test]
fn an_empty_override_falls_through_to_the_build_shape() -> AppResult<()> {
    let resolved = with_env_var(DATA_DIR_ENV, Some(""), || Paths::data_root_for(true))?;

    assert_eq!(resolved.file_name().and_then(|name| name.to_str()), Some(DEV_DATA_DIR_NAME));
    Ok(())
}

/// Siblings, not one inside the other: a sweep that retires the dev tree must not be able to
/// reach the installed one, and the single-instance claim only separates them if the two roots
/// differ.
#[test]
fn each_build_shape_lands_on_its_own_root() -> AppResult<()> {
    let (installed, dev) = with_env_var(DATA_DIR_ENV, None, || {
        Ok::<_, AppError>((Paths::data_root_for(false)?, Paths::data_root_for(true)?))
    })?;

    assert_eq!(installed.file_name().and_then(|name| name.to_str()), Some(DATA_DIR_NAME));
    assert_eq!(dev.file_name().and_then(|name| name.to_str()), Some(DEV_DATA_DIR_NAME));
    assert_eq!(installed.parent(), dev.parent());
    Ok(())
}

/// Stored relative to the data folder, a row keeps naming its file once the folder moves.
#[test]
fn a_stored_artwork_path_follows_the_data_folder_it_is_read_under() -> AppResult<()> {
    let cwd = std::env::current_dir()?;
    let before = Paths::rooted_at(cwd.join("old-root"));
    let after = Paths::rooted_at(cwd.join("new-root"));
    let file = "0123456789abcdef.jpg";
    let stores = [
        (&before.artwork_dir, &after.artwork_dir),
        (&before.artists_dir, &after.artists_dir),
        (&before.radio_logos_dir, &after.radio_logos_dir),
    ];

    for (written_in, found_in) in stores {
        let stored = stored_artwork_path(&written_in.join(file));

        assert_eq!(after.artwork_file(&stored), found_in.join(file), "stored as {stored}");
    }
    Ok(())
}

/// The migration leaves a file outside every store absolute, and the data folder has no say in
/// where that file is.
#[test]
fn an_artwork_path_outside_the_data_folder_resolves_to_itself() -> AppResult<()> {
    let cwd = std::env::current_dir()?;
    let paths = Paths::rooted_at(cwd.join("data-root"));
    let outside = cwd.join("music").join("Album").join("cover.jpg");

    assert_eq!(paths.artwork_file(&outside), outside);
    Ok(())
}

/// [`Paths::artwork_file`] argues the backslashes. On the bytes, `Path` comparing by component.
#[cfg(target_os = "windows")]
#[test]
fn a_stored_artwork_path_resolves_in_backslashes() -> AppResult<()> {
    let paths = Paths::rooted_at(std::env::current_dir()?.join("data-root"));

    let resolved = paths.artwork_file("artwork/0123456789abcdef.jpg");

    assert_eq!(resolved.as_os_str(), paths.artwork_dir.join("0123456789abcdef.jpg").as_os_str());
    Ok(())
}

/// The migration spells each store file a Windows install left with a `/`, so a writer joining with
/// the platform's separator would split one file's rows across two spellings.
#[cfg(target_os = "windows")]
#[test]
fn a_store_file_is_stored_with_a_forward_slash() -> AppResult<()> {
    let paths = Paths::rooted_at(std::env::current_dir()?.join("data-root"));

    let stored = stored_artwork_path(&paths.artwork_dir.join("0123456789abcdef.jpg"));

    assert_eq!(stored, "artwork/0123456789abcdef.jpg");
    Ok(())
}
