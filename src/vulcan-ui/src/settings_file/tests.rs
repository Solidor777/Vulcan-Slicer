// SPDX-License-Identifier: GPL-3.0-only
//! Tests for settings files: the round trip, and files that must never be overwritten.

use super::*;
use crate::fixtures::scratch_dir;

/// A saved body loads back, the parent folders are made, and no temporary file is left.
#[test]
fn saved_settings_load_back_and_a_missing_file_is_writable() {
    let scratch = scratch_dir();
    let path = scratch.join("nested").join("settings.json");
    let mut file = SettingsFile::new(path.clone(), "vulcan-test", SETTINGS_VERSION);
    assert!(matches!(file.load(|_| Ok(())), SettingsLoad::Missing));
    assert!(file.is_writable());
    let body = serde_json::json!({ "colour": "red" })
        .as_object()
        .unwrap()
        .clone();
    assert!(file.save(body).unwrap());
    let loaded = file.load(|m| {
        let colour = m.get("colour").and_then(|v| v.as_str());
        colour.map(str::to_string).ok_or("colour".to_string())
    });
    assert!(matches!(loaded, SettingsLoad::Loaded(ref c) if c == "red"));
    let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["settings.json"]);
    assert_eq!(file.path(), path);
}

/// A file that is not JSON, not an object, of a newer version, of another format or too large
/// is unusable, and a save after that leaves its bytes as they are.
#[test]
fn unreadable_file_is_kept_and_never_overwritten() {
    let cases: Vec<Vec<u8>> = vec![
        b"{not json".to_vec(),
        br#"["a list"]"#.to_vec(),
        br#"{"format":"vulcan-test","version":2}"#.to_vec(),
        br#"{"format":"vulcan-test","version":0}"#.to_vec(),
        br#"{"format":"other","version":1}"#.to_vec(),
        vec![b' '; usize::try_from(MAX_SETTINGS_BYTES + 1).unwrap()],
    ];
    for bytes in cases {
        let scratch = scratch_dir();
        let path = scratch.join("settings.json");
        std::fs::write(&path, &bytes).unwrap();
        let mut file = SettingsFile::new(path.clone(), "vulcan-test", SETTINGS_VERSION);
        assert!(matches!(
            file.load(|_| Ok(())),
            SettingsLoad::Unusable { .. }
        ));
        assert!(!file.is_writable());
        assert!(!file.save(serde_json::Map::new()).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

/// A file reads every version from 1 to its own, refuses a later one, and writes its own.
#[test]
fn a_settings_file_reads_versions_up_to_its_own() {
    let scratch = scratch_dir();
    let path = scratch.join("settings.json");
    let write = |version: u32| {
        let text = format!(r#"{{"format":"vulcan-test","version":{version}}}"#);
        std::fs::write(&path, text).unwrap();
    };
    for version in [1, 2] {
        write(version);
        let mut file = SettingsFile::new(path.clone(), "vulcan-test", 2);
        assert!(matches!(file.load(|_| Ok(())), SettingsLoad::Loaded(())));
    }
    write(3);
    let mut file = SettingsFile::new(path.clone(), "vulcan-test", 2);
    assert!(matches!(
        file.load(|_| Ok(())),
        SettingsLoad::Unusable { .. }
    ));
    write(1);
    let mut file = SettingsFile::new(path.clone(), "vulcan-test", 2);
    assert!(matches!(file.load(|_| Ok(())), SettingsLoad::Loaded(())));
    assert!(file.save(serde_json::Map::new()).unwrap());
    let saved: Json = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["version"], 2);
}

/// A body the caller's parser refuses makes the file unusable, with the parser's message.
#[test]
fn a_body_the_parser_refuses_makes_the_file_unusable() {
    let scratch = scratch_dir();
    let path = scratch.join("settings.json");
    std::fs::write(&path, br#"{"format":"vulcan-test","version":1,"colour":5}"#).unwrap();
    let mut file = SettingsFile::new(path, "vulcan-test", SETTINGS_VERSION);
    assert!(matches!(
        file.load(|_| Err::<(), _>("colour".to_string())),
        SettingsLoad::Unusable { ref message } if message.contains("colour")
    ));
    assert!(!file.is_writable());
}

/// On macOS and Linux a saved file is readable and writable by its owner only, also when it
/// replaces an older file, or a leftover temporary file, with wider access.
#[cfg(unix)]
#[test]
fn a_saved_file_is_for_its_owner_only_even_over_a_wider_one() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = scratch_dir();
    let path = scratch.join("settings.json");
    let temporary = scratch.join("settings.json.tmp");
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let file = SettingsFile::new(path.clone(), "vulcan-test", SETTINGS_VERSION);
    assert!(file.save(Map::new()).unwrap());
    assert_eq!(mode(&path), 0o600);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::write(&temporary, b"left over").unwrap();
    std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o666)).unwrap();
    assert!(file.save(Map::new()).unwrap());
    assert_eq!(mode(&path), 0o600);
}
