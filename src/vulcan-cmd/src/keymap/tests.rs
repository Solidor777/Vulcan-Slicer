// SPDX-License-Identifier: GPL-3.0-only
//! Tests for the keymap: defaults from the registry, conflicts, edits and platform folding.

use super::*;
use crate::fixtures::{ClashMod, GeoMod, cmd};
use crate::{CommandDef, Mod, PanelId, Registrar, RegistryError};

/// Registers a command whose default shortcut holds the Control key.
struct ControlMod;

impl Mod for ControlMod {
    fn namespace(&self) -> &str {
        "control"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        registrar.command(
            CommandDef::new(
                cmd("control.add"),
                "Control add",
                |_context, _params| Ok(()),
            )
            .with_shortcut(KeyChord::parse("Ctrl+Shift+N").unwrap()),
        )
    }
}

/// A command's default shortcut is bound in the keymap built from the registry.
#[test]
fn defaults_come_from_registered_shortcuts() {
    let registry = Registry::from_mods([&GeoMod as &dyn Mod]).unwrap();
    let (keymap, conflicts) = Keymap::from_registry(&registry, Platform::current());
    let chord = KeyChord::parse("Mod+Shift+N").unwrap();
    assert_eq!(
        keymap.lookup(&chord, None, None),
        Some(&Action::Command(cmd("geo.add_note")))
    );
    assert!(conflicts.is_empty());
    assert_eq!(keymap.platform(), Platform::current());
}

/// Of two defaults on one chord the first registered keeps it, and the other is reported.
#[test]
fn conflicting_defaults_keep_the_first_and_are_reported() {
    let registry = Registry::from_mods([&GeoMod as &dyn Mod, &ClashMod]).unwrap();
    let (keymap, conflicts) = Keymap::from_registry(&registry, Platform::current());
    let chord = KeyChord::parse("Mod+Shift+N").unwrap();
    assert_eq!(
        keymap.lookup(&chord, None, None),
        Some(&Action::Command(cmd("geo.add_note")))
    );
    assert_eq!(
        conflicts,
        vec![KeymapConflict {
            chord,
            kept: Action::Command(cmd("geo.add_note")),
            dropped: Action::Command(cmd("clash.add"))
        }]
    );
}

/// Binding replaces what a chord starts, and unbinding leaves the chord free.
#[test]
fn bind_and_unbind_override_defaults() {
    let mut keymap = Keymap::default();
    let chord = KeyChord::parse("Mod+K").unwrap();
    assert_eq!(
        keymap.bind(chord, Action::Command(cmd("geo.add_note"))),
        None
    );
    assert_eq!(
        keymap.bind(chord, Action::Command(cmd("geo.never"))),
        Some(Action::Command(cmd("geo.add_note")))
    );
    assert_eq!(
        keymap.chords_for(&Action::Command(cmd("geo.never"))),
        vec![chord]
    );
    assert!(keymap.unbind(&chord, &Action::Command(cmd("geo.never"))));
    assert!(!keymap.unbind(&chord, &Action::Command(cmd("geo.never"))));
    assert_eq!(keymap.lookup(&chord, None, None), None);
}

/// A Control chord and the same main-key chord are two bindings on macOS and one elsewhere.
#[test]
fn control_chords_are_one_binding_with_command_chords_on_windows_and_linux() {
    let registry = Registry::from_mods([&GeoMod as &dyn Mod, &ControlMod]).unwrap();
    let ctrl = KeyChord::parse("Ctrl+Shift+N").unwrap();
    let command = KeyChord::parse("Mod+Shift+N").unwrap();
    let (mac, mac_conflicts) = Keymap::from_registry(&registry, Platform::MacOs);
    assert!(mac_conflicts.is_empty());
    assert_eq!(
        mac.lookup(&ctrl, None, None),
        Some(&Action::Command(cmd("control.add")))
    );
    assert_eq!(
        mac.lookup(&command, None, None),
        Some(&Action::Command(cmd("geo.add_note")))
    );
    for platform in [Platform::Windows, Platform::Linux] {
        let (keymap, conflicts) = Keymap::from_registry(&registry, platform);
        assert_eq!(
            conflicts,
            vec![KeymapConflict {
                chord: command,
                kept: Action::Command(cmd("geo.add_note")),
                dropped: Action::Command(cmd("control.add"))
            }]
        );
        assert_eq!(
            keymap.lookup(&ctrl, None, None),
            Some(&Action::Command(cmd("geo.add_note")))
        );
        assert_eq!(
            keymap.chords_for(&Action::Command(cmd("geo.add_note"))),
            vec![command]
        );
        let mut edited = keymap.clone();
        assert!(edited.unbind(&ctrl, &Action::Command(cmd("geo.add_note"))));
        assert_eq!(edited.lookup(&command, None, None), None);
    }
}

/// A chord bound with the Control key is stored as the main-key chord on Linux.
#[test]
fn stored_chords_are_normalized_for_the_platform() {
    let mut keymap = Keymap::new(Platform::Linux);
    let choice = Action::Choice {
        command: cmd("geo.never"),
        option: "move".to_owned(),
    };
    let chord = KeyChord::parse("Ctrl+L").unwrap();
    assert_eq!(keymap.bind(chord, choice.clone()), None);
    let stored: Vec<_> = keymap.bindings().collect();
    assert_eq!(stored, [(&KeyChord::parse("Mod+L").unwrap(), &choice)]);
}

/// A mod of commands with an optional shortcut W and an optional panel limit, in namespace `lim`.
struct LimitMod(Vec<(&'static str, bool, Option<&'static str>)>);

impl Mod for LimitMod {
    fn namespace(&self) -> &str {
        "lim"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        for (id, shortcut, limit) in &self.0 {
            let mut command = CommandDef::new(cmd(id), id, |_context, _params| Ok(()));
            if *shortcut {
                command = command.with_shortcut(KeyChord::parse("W").unwrap());
            }
            if let Some(limit) = limit {
                command = command.with_shortcut_panel(PanelId::parse(limit).unwrap());
            }
            registrar.command(command)?;
        }
        Ok(())
    }
}

/// The action that runs the command `id`.
fn act(id: &str) -> Action {
    Action::Command(cmd(id))
}

/// A registry of the commands of `LimitMod` named by `names`, taken from this table: `near` and
/// `far` have W (limited to `lim.view` and unlimited), `near2` and `far2` have no shortcut (limited
/// and unlimited), `elsewhere` has none and is limited to `lim.other`.
fn lim_registry(names: &[&str]) -> Registry {
    let table = [
        ("lim.near", true, Some("lim.view")),
        ("lim.far", true, None),
        ("lim.near2", false, Some("lim.view")),
        ("lim.far2", false, None),
        ("lim.elsewhere", false, Some("lim.other")),
    ];
    let chosen = table.into_iter().filter(|row| names.contains(&row.0));
    Registry::from_mods([&LimitMod(chosen.collect()) as &dyn Mod]).unwrap()
}

/// The names of every command of `lim_registry`.
const ALL: [&str; 5] = [
    "lim.near",
    "lim.far",
    "lim.near2",
    "lim.far2",
    "lim.elsewhere",
];

/// A limited binding wins over an unlimited one on its panel and is not seen elsewhere.
#[test]
fn a_limited_binding_wins_in_its_panel_only() {
    let (keymap, conflicts) = Keymap::from_registry(&lim_registry(&ALL), Platform::Linux);
    assert!(conflicts.is_empty());
    let w = KeyChord::parse("W").unwrap();
    let view = PanelId::parse("lim.view").unwrap();
    let other = PanelId::parse("lim.other").unwrap();
    assert_eq!(keymap.lookup(&w, Some(&view), None), Some(&act("lim.near")));
    assert_eq!(keymap.lookup(&w, Some(&other), None), Some(&act("lim.far")));
    assert_eq!(keymap.lookup(&w, None, None), Some(&act("lim.far")));
    assert_eq!(
        keymap.limit_of(&act("lim.near")),
        Some(&KeyLimit::Panel(view))
    );
    assert_eq!(keymap.limit_of(&act("lim.far")), None);
}

/// A limited binding with no unlimited one on the chord acts in its panel alone.
#[test]
fn a_limited_binding_alone_acts_only_in_its_panel() {
    let registry = lim_registry(&["lim.near"]);
    let (keymap, _) = Keymap::from_registry(&registry, Platform::Linux);
    let w = KeyChord::parse("W").unwrap();
    let view = PanelId::parse("lim.view").unwrap();
    let other = PanelId::parse("lim.other").unwrap();
    assert_eq!(keymap.lookup(&w, Some(&view), None), Some(&act("lim.near")));
    assert_eq!(keymap.lookup(&w, Some(&other), None), None);
    assert_eq!(keymap.lookup(&w, None, None), None);
}

/// Two actions clash only on one chord with one limit.
#[test]
fn clash_needs_the_same_chord_and_the_same_limit() {
    let (keymap, _) = Keymap::from_registry(&lim_registry(&ALL), Platform::Linux);
    let w = KeyChord::parse("W").unwrap();
    assert_eq!(keymap.clash(&w, &act("lim.near2")), Some(&act("lim.near")));
    assert_eq!(keymap.clash(&w, &act("lim.far2")), Some(&act("lim.far")));
    assert_eq!(keymap.clash(&w, &act("lim.elsewhere")), None);
    assert_eq!(keymap.clash(&w, &act("lim.near")), None);
}

/// Two defaults on one chord and one limit are a conflict; the first registered keeps the chord.
#[test]
fn two_defaults_on_one_chord_and_one_limit_are_a_conflict() {
    let rows = vec![
        ("lim.first", true, Some("lim.view")),
        ("lim.second", true, Some("lim.view")),
    ];
    let registry = Registry::from_mods([&LimitMod(rows) as &dyn Mod]).unwrap();
    let (_, conflicts) = Keymap::from_registry(&registry, Platform::Linux);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].kept, act("lim.first"));
    assert_eq!(conflicts[0].dropped, act("lim.second"));
}

/// Binding replaces, and unbinding removes, only the action with the same limit.
#[test]
fn bind_and_unbind_touch_one_limit_only() {
    let (mut keymap, _) = Keymap::from_registry(&lim_registry(&ALL), Platform::Linux);
    let w = KeyChord::parse("W").unwrap();
    let view = PanelId::parse("lim.view").unwrap();
    assert_eq!(keymap.bind(w, act("lim.near2")), Some(act("lim.near")));
    assert_eq!(keymap.lookup(&w, None, None), Some(&act("lim.far")));
    assert!(keymap.unbind(&w, &act("lim.far")));
    assert!(!keymap.unbind(&w, &act("lim.far")));
    assert_eq!(
        keymap.lookup(&w, Some(&view), None),
        Some(&act("lim.near2"))
    );
    assert_eq!(keymap.lookup(&w, None, None), None);
}

/// Three commands on W: one with no limit, one limited to the panel `ws.view` and one limited
/// to the workspace `support`.
struct WorkspaceMod;

impl Mod for WorkspaceMod {
    fn namespace(&self) -> &str {
        "ws"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let w = KeyChord::parse("W").unwrap();
        let command =
            |id| CommandDef::new(cmd(id), id, |_context, _params| Ok(())).with_shortcut(w);
        registrar.command(command("ws.everywhere"))?;
        let view = PanelId::parse("ws.view").unwrap();
        registrar.command(command("ws.in_view").with_shortcut_panel(view))?;
        registrar.command(command("ws.in_support").with_shortcut_workspace("support"))
    }
}

#[test]
fn a_key_limited_to_a_workspace_wins_only_there() {
    let registry = Registry::from_mods([&WorkspaceMod as &dyn Mod]).unwrap();
    let (keymap, conflicts) = Keymap::from_registry(&registry, Platform::Linux);
    assert!(conflicts.is_empty());
    let w = KeyChord::parse("W").unwrap();
    let view = PanelId::parse("ws.view").unwrap();
    let found = |panel, workspace| keymap.lookup(&w, panel, workspace);
    assert_eq!(
        found(Some(&view), Some("support")),
        Some(&act("ws.in_support"))
    );
    assert_eq!(found(None, Some("support")), Some(&act("ws.in_support")));
    assert_eq!(
        found(Some(&view), Some("prepare")),
        Some(&act("ws.in_view"))
    );
    assert_eq!(found(None, Some("prepare")), Some(&act("ws.everywhere")));
}
