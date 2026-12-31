// SPDX-License-Identifier: GPL-3.0-only
//! Tests for preferences: the JSON body, refused fields and keymap overrides.

use vulcan_cmd::{CommandId, Key, Modifiers, Platform};

use super::json::{PREFERENCES_FILE, PREFERENCES_TAG, from_json, to_json};
use super::*;
use crate::fixtures::{say_registry, scratch_dir};
use crate::settings_file::{SETTINGS_VERSION, SettingsFile, SettingsLoad};
use crate::theme::{Base, Role, Themes, apply_theme, colour, stock};
use crate::{DragGesture, PointerButton, WheelAction};

/// The chord `text`.
fn chord(text: &str) -> KeyChord {
    KeyChord::parse(text).unwrap()
}

/// The action that runs the command `id`.
fn command(id: &str) -> Action {
    Action::Command(CommandId::parse(id).unwrap())
}

/// The action that runs `say.word` with `option` chosen.
fn say(option: &str) -> Action {
    Action::Choice {
        command: CommandId::parse("say.word").unwrap(),
        option: option.to_owned(),
    }
}

/// Preferences with every field away from its default, saved to their file, load back the same.
#[test]
fn preferences_save_to_their_file_and_load_back() {
    let zoom = DragGesture {
        button: PointerButton::Primary,
        modifiers: Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        held_key: Some(Key::Space),
    };
    let preferences = Preferences {
        theme: ThemeChoice::Own("Night".into()),
        own_base: Base::Light,
        keymap: KeymapOverrides {
            bound: vec![(chord("Mod+K"), say("soft"))],
            unbound: vec![(chord("Mod+S"), command("say.word"))],
        },
        navigation: NavigationMap {
            zoom: Some(zoom),
            wheel: WheelAction::Pan,
            orbit_side_switches_free: true,
            ..NavigationMap::default()
        },
        remote: RemotePreferences {
            on: true,
            key: Some("k1".into()),
        },
        memory_limit_bytes: Some(1 << 30),
        auto_slice: false,
    };
    let scratch = scratch_dir();
    let path = scratch.join(PREFERENCES_FILE);
    let mut file = SettingsFile::new(path, PREFERENCES_TAG, SETTINGS_VERSION);
    assert!(file.save(to_json(&preferences)).unwrap());
    assert!(matches!(
        file.load(from_json),
        SettingsLoad::Loaded(ref loaded) if *loaded == preferences
    ));
}

/// Preferences that name a theme whose file is gone load, and show the stock theme it started
/// from.
#[test]
fn a_lost_theme_falls_back_to_its_base() {
    let mut body = to_json(&Preferences::default());
    body.insert("theme".to_owned(), serde_json::json!("light"));
    body.insert("own_theme".to_owned(), serde_json::json!("Gone"));
    let preferences = from_json(&body).unwrap();
    let themes = Themes::load(&scratch_dir(), preferences.own_base);
    let ctx = egui::Context::default();
    apply_theme(&ctx, &preferences.theme, &themes);
    assert_eq!(colour(&ctx, Role::Panel), stock(Base::Light, Role::Panel));
}

/// The body of the default preferences has the documented fields and values.
#[test]
fn the_default_body_has_the_documented_shape() {
    let drag = |button: &str| {
        serde_json::json!({
            "button": button, "command": false, "control": false, "alt": false,
            "shift": false, "held_key": null
        })
    };
    let expected = serde_json::json!({
        "theme": "system",
        "keymap": { "bound": [], "unbound": [] },
        "navigation": {
            "pan": drag("middle"),
            "zoom": null,
            "orbit": drag("secondary"),
            "wheel": "zoom",
            "orbit_side_switches_free": false
        },
        "remote": { "on": false, "key": null },
        "memory_limit_bytes": null,
        "auto_slice": true
    });
    assert_eq!(
        serde_json::Value::Object(to_json(&Preferences::default())),
        expected
    );
}

/// A field with a value outside its set is refused with an error that names the field.
#[test]
fn bad_fields_are_refused_by_name() {
    let unknown_action = serde_json::json!({
        "bound": [{ "chord": "Mod+K", "action": "verb:say.word" }], "unbound": []
    });
    for (field, value) in [
        ("theme", serde_json::json!("purple")),
        ("keymap", unknown_action),
        ("navigation", serde_json::json!({})),
        ("remote", serde_json::json!("yes")),
        ("memory_limit_bytes", serde_json::json!(-1)),
        ("auto_slice", serde_json::json!("yes")),
    ] {
        let mut body = to_json(&Preferences::default());
        body.insert(field.to_owned(), value);
        assert!(from_json(&body).unwrap_err().contains(field), "{field}");
    }
}

/// A file without the field slices by itself.
#[test]
fn a_file_without_auto_slice_has_it_on() {
    let mut body = to_json(&Preferences::default());
    body.remove("auto_slice");
    assert!(from_json(&body).unwrap().auto_slice);
}

/// The overrides hold only what differs from the defaults, applying them to the defaults gives
/// the changed keymap back, and a binding of an option no command has binds nothing.
#[test]
fn keymap_overrides_record_only_differences_and_reapply_them() {
    let registry = say_registry();
    let defaults = Keymap::from_registry(&registry, Platform::current()).0;
    let mut current = defaults.clone();
    current.unbind(&chord("Mod+S"), &command("say.word"));
    current.bind(chord("Mod+K"), say("loud"));
    let mut overrides = KeymapOverrides::diff(&defaults, &current);
    assert_eq!(overrides.unbound.len(), 1);
    assert_eq!(overrides.bound.len(), 1);
    overrides.bound.push((chord("Mod+J"), say("shouted")));
    let mut rebuilt = defaults.clone();
    overrides.apply(&mut rebuilt, &registry);
    assert_eq!(
        rebuilt.bindings().collect::<Vec<_>>(),
        current.bindings().collect::<Vec<_>>()
    );
    assert!(KeymapOverrides::diff(&defaults, &defaults).is_empty());
}
