// SPDX-License-Identifier: GPL-3.0-only
//! Tests for key chords: their text form, parsing, platform folding and labels.

use super::*;

/// The canonical text of a chord parses back to the same text.
#[test]
fn chord_text_round_trips() {
    for text in [
        "Mod+S",
        "Mod+Shift+Z",
        "Alt+F12",
        "Escape",
        "Mod+Alt+Shift+0",
        "Shift+Up",
        "Mod+OpenBracket",
        "F24",
        "Mod+Plus",
    ] {
        assert_eq!(
            KeyChord::parse(text).map(|c| c.to_string()),
            Ok(text.to_owned())
        );
    }
}

/// Every key has a name that parses back to the key.
#[test]
fn every_key_name_round_trips() {
    let functions = (1..=24).map(Key::Function);
    let named = NAMED_KEYS.iter().map(|(key, _)| *key);
    let mut count = 0;
    for key in named.chain(functions) {
        let chord = KeyChord::new(key, Modifiers::default()).unwrap();
        assert_eq!(KeyChord::parse(&chord.to_string()), Ok(chord));
        count += 1;
    }
    assert_eq!(count, 26 + 10 + 11 + 4 + 12 + 24);
}

/// Parsing ignores letter case and the order of the modifiers.
#[test]
fn parse_ignores_case_and_modifier_order() {
    assert_eq!(
        KeyChord::parse("shift+mod+s"),
        KeyChord::parse("Mod+Shift+S")
    );
    assert_eq!(
        KeyChord::parse("Mod+S").map(|c| c.modifiers),
        Ok(Modifiers {
            command: true,
            control: false,
            alt: false,
            shift: false
        })
    );
    assert_eq!(
        KeyChord::parse("shift+ctrl+mod+s").map(|c| c.to_string()),
        Ok("Mod+Ctrl+Shift+S".to_owned())
    );
    assert_eq!(
        KeyChord::parse("mod+pageup").map(|c| c.key),
        Ok(Key::PageUp)
    );
}

/// A function key is the letter F and its number with no leading zero.
#[test]
fn function_keys_parse_and_print_by_number() {
    let command = Modifiers {
        command: true,
        ..Modifiers::default()
    };
    for number in 1..=24 {
        let text = format!("Mod+F{number}");
        let chord = KeyChord::new(Key::Function(number), command);
        assert_eq!(KeyChord::parse(&text), chord);
        assert_eq!(chord.map(|c| c.to_string()), Ok(text));
    }
    for number in [0, 25] {
        let text = format!("F{number}");
        assert_eq!(
            KeyChord::parse(&text),
            Err(KeyParseError::UnknownKey(text.clone()))
        );
    }
    assert_eq!(
        KeyChord::parse("F01"),
        Err(KeyParseError::UnknownKey("F01".into()))
    );
    assert_eq!(
        KeyChord::parse("F+1"),
        Err(KeyParseError::UnknownModifier("F".into()))
    );
}

/// The Control key is a separate modifier on macOS and the main shortcut key elsewhere.
#[test]
fn control_is_its_own_key_on_macos_and_the_main_key_elsewhere() {
    let ctrl_tab = KeyChord::parse("Ctrl+Tab").unwrap();
    let mod_tab = KeyChord::parse("Mod+Tab").unwrap();
    assert_eq!(
        ctrl_tab.modifiers,
        Modifiers {
            command: false,
            control: true,
            alt: false,
            shift: false
        }
    );
    assert_eq!(ctrl_tab.to_string(), "Ctrl+Tab");
    assert_ne!(ctrl_tab, mod_tab);
    assert_eq!(ctrl_tab.normalized(Platform::MacOs), ctrl_tab);
    assert_eq!(ctrl_tab.label(Platform::MacOs), "⌃Tab");
    assert_eq!(
        KeyChord::parse("Mod+Ctrl+Alt+Shift+S")
            .unwrap()
            .label(Platform::MacOs),
        "⌃⌥⇧⌘S"
    );
    for platform in [Platform::Windows, Platform::Linux] {
        assert_eq!(ctrl_tab.normalized(platform), mod_tab);
        assert_eq!(
            KeyChord::parse("Mod+Ctrl+Tab")
                .unwrap()
                .normalized(platform),
            mod_tab
        );
        assert_eq!(ctrl_tab.label(platform), "Ctrl+Tab");
        assert_eq!(mod_tab.label(platform), "Ctrl+Tab");
    }
    assert_eq!(
        KeyChord::parse("Ctrl+ctrl+S"),
        Err(KeyParseError::DuplicateModifier("Ctrl".into()))
    );
    assert_eq!(
        KeyChord::parse("Control+S"),
        Err(KeyParseError::UnknownModifier("Control".into()))
    );
}

/// Each kind of bad chord text gives its own error.
#[test]
fn parse_rejects_bad_text() {
    assert_eq!(KeyChord::parse(""), Err(KeyParseError::Empty));
    assert_eq!(KeyChord::parse("Mod+"), Err(KeyParseError::MissingKey));
    assert_eq!(KeyChord::parse("Shift"), Err(KeyParseError::MissingKey));
    assert_eq!(
        KeyChord::parse("Hyper+S"),
        Err(KeyParseError::UnknownModifier("Hyper".into()))
    );
    assert_eq!(
        KeyChord::parse("Mod+Mod+S"),
        Err(KeyParseError::DuplicateModifier("Mod".into()))
    );
    assert_eq!(
        KeyChord::parse("F25"),
        Err(KeyParseError::UnknownKey("F25".into()))
    );
    assert_eq!(
        KeyChord::parse("Mod+Ünïcode"),
        Err(KeyParseError::UnknownKey("Ünïcode".into()))
    );
    assert_eq!(
        KeyChord::parse(" Mod+S"),
        Err(KeyParseError::UnknownModifier(" Mod".into()))
    );
    assert_eq!(
        KeyChord::parse("+S"),
        Err(KeyParseError::UnknownModifier(String::new()))
    );
    assert_eq!(KeyChord::parse("Mod++"), Err(KeyParseError::MissingKey));
    assert!(KeyChord::new(Key::Function(30), Modifiers::default()).is_err());
    assert!(KeyChord::new(Key::Function(0), Modifiers::default()).is_err());
}

/// A label uses the names and symbols of the platform it is shown on.
#[test]
fn labels_follow_platform_conventions() {
    let save_as = KeyChord::parse("Mod+Shift+S").unwrap();
    assert_eq!(save_as.label(Platform::Windows), "Ctrl+Shift+S");
    assert_eq!(save_as.label(Platform::Linux), "Ctrl+Shift+S");
    assert_eq!(save_as.label(Platform::MacOs), "⇧⌘S");
    assert_eq!(
        KeyChord::parse("Alt+F12").unwrap().label(Platform::MacOs),
        "⌥F12"
    );
    assert_eq!(
        KeyChord::parse("Alt+Left").unwrap().label(Platform::Linux),
        "Alt+Left"
    );
}

/// The current platform is one of the three, by the build target.
#[test]
fn current_platform_matches_the_build_target() {
    let expected = if cfg!(target_os = "windows") {
        Platform::Windows
    } else if cfg!(target_os = "macos") {
        Platform::MacOs
    } else {
        Platform::Linux
    };
    assert_eq!(Platform::current(), expected);
}
