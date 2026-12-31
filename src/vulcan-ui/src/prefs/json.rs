// SPDX-License-Identifier: GPL-3.0-only
//! The preferences as the body of a settings file.
//!
//! The body holds `theme`, `keymap`, `navigation`, `remote`, `memory_limit_bytes` and
//! `auto_slice`, which is on where it is absent. With an own theme, `own_theme` holds its name and
//! `theme` the stock theme it starts from. A chord is written as `KeyChord`'s canonical text, and
//! an action as `command:<id>` or `choice:<id>:<option>`.

use serde_json::json;
use serde_json::{Map, Value as Json};
use vulcan_cmd::{Action, CommandId, Key, KeyChord, Modifiers};

use super::{KeymapOverrides, Preferences, RemotePreferences, ThemeChoice};
use crate::theme::{Base, base_from, base_id};
use crate::{DragGesture, NavigationMap, PointerButton, WheelAction};

/// The name of the preferences file in the config folder.
pub(crate) const PREFERENCES_FILE: &str = "preferences.json";

/// The `format` field of the preferences file.
pub(crate) const PREFERENCES_TAG: &str = "vulcan-preferences";

/// Every theme choice but an own theme.
const THEMES: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];

/// Every pointer button.
const BUTTONS: [PointerButton; 3] = [
    PointerButton::Primary,
    PointerButton::Middle,
    PointerButton::Secondary,
];

/// Every wheel action.
const WHEELS: [WheelAction; 2] = [WheelAction::Zoom, WheelAction::Pan];

/// The name of `theme` in the file; an own theme goes by the stock theme `own_base` it starts
/// from.
fn theme_id(theme: &ThemeChoice, own_base: Base) -> &'static str {
    match theme {
        ThemeChoice::System => "system",
        ThemeChoice::Light => "light",
        ThemeChoice::Dark => "dark",
        ThemeChoice::Own(_) => base_id(own_base),
    }
}

/// The name of `button` in the file.
fn button_id(button: PointerButton) -> &'static str {
    match button {
        PointerButton::Primary => "primary",
        PointerButton::Middle => "middle",
        PointerButton::Secondary => "secondary",
    }
}

/// The name of `wheel` in the file.
fn wheel_id(wheel: WheelAction) -> &'static str {
    match wheel {
        WheelAction::Zoom => "zoom",
        WheelAction::Pan => "pan",
    }
}

/// `action` as `command:<id>` or `choice:<id>:<option>`.
fn action_text(action: &Action) -> String {
    match action {
        Action::Command(id) => format!("command:{id}"),
        Action::Choice { command, option } => format!("choice:{command}:{option}"),
    }
}

/// The action written as `text`.
fn action_from(text: &str) -> Option<Action> {
    match text.split_once(':')? {
        ("command", id) => CommandId::parse(id).ok().map(Action::Command),
        ("choice", rest) => {
            let (id, option) = rest.split_once(':')?;
            Some(Action::Choice {
                command: CommandId::parse(id).ok()?,
                option: option.to_owned(),
            })
        }
        _ => None,
    }
}

/// `gesture` as an object of its button, its four modifiers and its held key, or null.
fn gesture_json(gesture: Option<&DragGesture>) -> Json {
    let Some(gesture) = gesture else {
        return Json::Null;
    };
    // A held key is written as the text of the chord of that key alone, which is the one
    // public spelling of a key.
    let held_key = gesture.held_key.map(|key| {
        let alone = KeyChord {
            key,
            modifiers: Modifiers::default(),
        };
        alone.to_string()
    });
    json!({
        "button": button_id(gesture.button),
        "command": gesture.modifiers.command,
        "control": gesture.modifiers.control,
        "alt": gesture.modifiers.alt,
        "shift": gesture.modifiers.shift,
        "held_key": held_key,
    })
}

/// The gesture in the field `field` of `navigation`: `Some(None)` for null, and `None` when
/// the field is absent or has a value outside its set.
fn gesture_from(navigation: &Map<String, Json>, field: &str) -> Option<Option<DragGesture>> {
    let json = navigation.get(field)?;
    if json.is_null() {
        return Some(None);
    }
    let button = json.get("button")?.as_str()?;
    let held = |modifier: &str| json.get(modifier)?.as_bool();
    let held_key = match json.get("held_key")? {
        Json::Null => None,
        key => Some(key_from(key.as_str()?)?),
    };
    Some(Some(DragGesture {
        button: BUTTONS.into_iter().find(|b| button_id(*b) == button)?,
        modifiers: Modifiers {
            command: held("command")?,
            control: held("control")?,
            alt: held("alt")?,
            shift: held("shift")?,
        },
        held_key,
    }))
}

/// The key written as `text`: the text of a chord with no modifiers.
fn key_from(text: &str) -> Option<Key> {
    let chord = KeyChord::parse(text).ok()?;
    (chord.modifiers == Modifiers::default()).then_some(chord.key)
}

/// The body of a settings file that holds `preferences`.
pub(crate) fn to_json(preferences: &Preferences) -> Map<String, Json> {
    let Preferences {
        theme,
        own_base,
        keymap,
        navigation,
        remote,
        memory_limit_bytes,
        auto_slice,
    } = preferences;
    let bound = keymap.bound.iter().map(
        |(chord, action)| json!({ "chord": chord.to_string(), "action": action_text(action) }),
    );
    let unbound = keymap.unbound.iter().map(
        |(chord, action)| json!({ "chord": chord.to_string(), "action": action_text(action) }),
    );
    let mut body = Map::new();
    body.insert("theme".to_owned(), Json::from(theme_id(theme, *own_base)));
    if let ThemeChoice::Own(name) = theme {
        body.insert("own_theme".to_owned(), Json::from(name.clone()));
    }
    body.insert(
        "keymap".to_owned(),
        json!({
            "bound": bound.collect::<Vec<_>>(),
            "unbound": unbound.collect::<Vec<_>>(),
        }),
    );
    body.insert(
        "navigation".to_owned(),
        json!({
            "pan": gesture_json(navigation.pan.as_ref()),
            "zoom": gesture_json(navigation.zoom.as_ref()),
            "orbit": gesture_json(navigation.orbit.as_ref()),
            "wheel": wheel_id(navigation.wheel),
            "orbit_side_switches_free": navigation.orbit_side_switches_free,
        }),
    );
    body.insert(
        "remote".to_owned(),
        json!({ "on": remote.on, "key": remote.key }),
    );
    body.insert("memory_limit_bytes".to_owned(), json!(memory_limit_bytes));
    body.insert("auto_slice".to_owned(), Json::from(*auto_slice));
    body
}

/// The theme in `body`, and the stock theme an own theme starts from.
fn theme_from(body: &Map<String, Json>) -> Option<(ThemeChoice, Base)> {
    let id = body.get("theme")?.as_str()?;
    let base = Base::default();
    match body.get("own_theme") {
        Some(name) => Some((ThemeChoice::Own(name.as_str()?.to_owned()), base_from(id)?)),
        None => THEMES
            .into_iter()
            .find(|theme| theme_id(theme, base) == id)
            .map(|theme| (theme, base)),
    }
}

/// The keymap changes in `body`.
fn keymap_from(body: &Map<String, Json>) -> Option<KeymapOverrides> {
    let keymap = body.get("keymap")?;
    let chord = |json: &Json| KeyChord::parse(json.as_str()?).ok();
    let pair = |json: &Json| {
        let action = action_from(json.get("action")?.as_str()?)?;
        Some((chord(json.get("chord")?)?, action))
    };
    let list = |field: &str| {
        let entries = keymap.get(field)?.as_array()?.iter().map(pair);
        entries.collect::<Option<Vec<_>>>()
    };
    Some(KeymapOverrides {
        bound: list("bound")?,
        unbound: list("unbound")?,
    })
}

/// The navigation mapping in `body`.
fn navigation_from(body: &Map<String, Json>) -> Option<NavigationMap> {
    let navigation = body.get("navigation")?.as_object()?;
    let wheel = navigation.get("wheel")?.as_str()?;
    Some(NavigationMap {
        pan: gesture_from(navigation, "pan")?,
        zoom: gesture_from(navigation, "zoom")?,
        orbit: gesture_from(navigation, "orbit")?,
        wheel: WHEELS.into_iter().find(|w| wheel_id(*w) == wheel)?,
        orbit_side_switches_free: navigation.get("orbit_side_switches_free")?.as_bool()?,
    })
}

/// The remote-control choices in `body`.
fn remote_from(body: &Map<String, Json>) -> Option<RemotePreferences> {
    let remote = body.get("remote")?;
    let key = match remote.get("key")? {
        Json::Null => None,
        key => Some(key.as_str()?.to_owned()),
    };
    Some(RemotePreferences {
        on: remote.get("on")?.as_bool()?,
        key,
    })
}

/// The memory limit in `body`, in bytes: `Some(None)` for null, and `None` when it is absent or
/// not a whole number.
fn memory_limit_from(body: &Map<String, Json>) -> Option<Option<u64>> {
    match body.get("memory_limit_bytes")? {
        Json::Null => Some(None),
        limit => limit.as_u64().map(Some),
    }
}

/// Whether slicing by itself is on in `body`: on when the field is absent, and `None` when it
/// is not a true or false.
fn auto_slice_from(body: &Map<String, Json>) -> Option<bool> {
    body.get("auto_slice").map_or(Some(true), Json::as_bool)
}

/// The preferences in the body of a settings file.
///
/// A field that is absent or has a value outside its set is an error that names the field;
/// `auto_slice` may be absent.
pub(crate) fn from_json(body: &Map<String, Json>) -> Result<Preferences, String> {
    let refused = |field: &str| format!("the `{field}` field is absent or not a value it allows");
    let (theme, own_base) = theme_from(body).ok_or_else(|| refused("theme"))?;
    Ok(Preferences {
        theme,
        own_base,
        keymap: keymap_from(body).ok_or_else(|| refused("keymap"))?,
        navigation: navigation_from(body).ok_or_else(|| refused("navigation"))?,
        remote: remote_from(body).ok_or_else(|| refused("remote"))?,
        memory_limit_bytes: memory_limit_from(body).ok_or_else(|| refused("memory_limit_bytes"))?,
        auto_slice: auto_slice_from(body).ok_or_else(|| refused("auto_slice"))?,
    })
}
