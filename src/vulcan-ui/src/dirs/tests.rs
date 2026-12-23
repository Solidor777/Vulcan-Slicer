// SPDX-License-Identifier: GPL-3.0-only
//! Tests for the per-user folders on each platform.

use super::*;
use crate::fixtures::scratch_dir;

/// An environment that holds exactly `pairs`.
fn env(pairs: Vec<(&'static str, PathBuf)>) -> impl Fn(&str) -> Option<OsString> {
    move |name| {
        let found = pairs.iter().find(|(key, _)| *key == name);
        found.map(|(_, path)| path.clone().into_os_string())
    }
}

/// On Windows the config folder roams and the data folder stays on the machine.
#[test]
fn windows_keeps_config_roaming_and_data_local() {
    let base = scratch_dir();
    let dirs = AppDirs::from_env(
        Platform::Windows,
        env(vec![
            ("APPDATA", base.join("roaming")),
            ("LOCALAPPDATA", base.join("local")),
        ]),
    )
    .unwrap();
    assert_eq!(dirs.config, base.join("roaming").join("Vulcan Slicer"));
    assert_eq!(dirs.data, base.join("local").join("Vulcan Slicer"));
}

/// On macOS both folders are the program's application support folder.
#[test]
fn macos_uses_application_support_for_both() {
    let home = scratch_dir();
    let dirs = AppDirs::from_env(Platform::MacOs, env(vec![("HOME", home.to_path_buf())])).unwrap();
    let expected = home
        .join("Library")
        .join("Application Support")
        .join("Vulcan Slicer");
    assert_eq!((dirs.config, dirs.data), (expected.clone(), expected));
}

/// On Linux an absolute XDG folder is used, and a missing or relative one falls back to the
/// home folder.
#[test]
fn linux_prefers_absolute_xdg_folders_and_falls_back_to_home() {
    let home = scratch_dir();
    let dirs = AppDirs::from_env(
        Platform::Linux,
        env(vec![
            ("HOME", home.to_path_buf()),
            ("XDG_CONFIG_HOME", home.join("cfg")),
            ("XDG_DATA_HOME", home.join("dat")),
        ]),
    )
    .unwrap();
    assert_eq!(
        (dirs.config, dirs.data),
        (
            home.join("cfg").join("vulcan-slicer"),
            home.join("dat").join("vulcan-slicer")
        )
    );
    let dirs = AppDirs::from_env(
        Platform::Linux,
        env(vec![
            ("HOME", home.to_path_buf()),
            ("XDG_CONFIG_HOME", PathBuf::from("relative")),
        ]),
    )
    .unwrap();
    assert_eq!(dirs.config, home.join(".config").join("vulcan-slicer"));
    assert_eq!(
        dirs.data,
        home.join(".local").join("share").join("vulcan-slicer")
    );
}

/// The error names the first variable that was needed and missing.
#[test]
fn a_missing_variable_is_named() {
    assert_eq!(
        AppDirs::from_env(Platform::Windows, env(vec![])).err(),
        Some(DirsError::Missing("APPDATA"))
    );
    let base = scratch_dir();
    assert_eq!(
        AppDirs::from_env(
            Platform::Windows,
            env(vec![("APPDATA", base.to_path_buf())])
        )
        .err(),
        Some(DirsError::Missing("LOCALAPPDATA"))
    );
    assert_eq!(
        AppDirs::from_env(Platform::Linux, env(vec![])).err(),
        Some(DirsError::Missing("HOME"))
    );
    assert_eq!(
        AppDirs::from_env(Platform::MacOs, env(vec![])).err(),
        Some(DirsError::Missing("HOME"))
    );
}

/// `at` puts both folders under the root given.
#[test]
fn at_places_both_folders_under_one_root() {
    let root = scratch_dir();
    assert_eq!(
        AppDirs::at(&root),
        AppDirs {
            config: root.join("config"),
            data: root.join("data")
        }
    );
}
