// SPDX-License-Identifier: GPL-3.0-only
//! The keymap: which key chord starts which command.
//!
//! A keymap is built for one platform, and every chord in it is normalized for that platform.
//! On Windows and Linux the Control key is the main shortcut key, so `Ctrl+S` and `Mod+S` are
//! one binding there; on macOS they are two.

use std::collections::BTreeMap;

use vulcan_graph::{ParamType, ParamValues, Value};

use crate::{CommandId, KeyChord, PanelId, Platform, Registry};

#[cfg(test)]
mod tests;

/// What a key chord starts.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action {
    /// Runs a command with its default parameters.
    Command(CommandId),
    /// Runs a command with its one choice setting set to an option.
    Choice {
        /// The command.
        command: CommandId,
        /// The id of the option.
        option: String,
    },
}

impl Action {
    /// The command the action runs.
    pub fn command(&self) -> &CommandId {
        match self {
            Action::Command(command) | Action::Choice { command, .. } => command,
        }
    }

    /// The parameters the action runs its command with: none for `Command`, and the command's
    /// choice setting set to the option for `Choice`.
    pub fn params(&self, registry: &Registry) -> ParamValues {
        let Action::Choice { command, option } = self else {
            return ParamValues::new();
        };
        let defs = registry.command(command).map(|def| def.params.defs());
        let choice = defs.and_then(|defs| {
            defs.iter()
                .find(|def| matches!(def.ty, ParamType::Choice { .. }))
        });
        choice
            .map(|def| (def.name.clone(), Value::Choice(option.clone())))
            .into_iter()
            .collect()
    }
}

/// Where a shortcut works, for a command whose shortcuts do not work everywhere.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeyLimit {
    /// While the panel is the key panel.
    Panel(PanelId),
    /// While the workspace with this key, such as `support`, is shown.
    Workspace(String),
}

/// Two default shortcuts that are the same chord with the same limit on the keymap's platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeymapConflict {
    /// The chord, normalized for the keymap's platform.
    pub chord: KeyChord,
    /// The action registered first, which keeps the chord.
    pub kept: Action,
    /// The action registered later, which is left without this chord.
    pub dropped: Action,
}

/// The bindings from key chords to actions, for one platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    /// The platform every chord is normalized for.
    platform: Platform,
    /// The action of each bound chord and limit. Every chord is normalized for `platform`; the
    /// limit is `None` for an action that acts everywhere.
    bindings: BTreeMap<(KeyChord, Option<KeyLimit>), Action>,
    /// Where each limited command's shortcuts work.
    limits: BTreeMap<CommandId, KeyLimit>,
}

impl Default for Keymap {
    /// An empty keymap for the platform the program runs on.
    fn default() -> Keymap {
        Keymap::new(Platform::current())
    }
}

impl Keymap {
    /// An empty keymap for `platform`.
    pub fn new(platform: Platform) -> Keymap {
        Keymap {
            platform,
            bindings: BTreeMap::new(),
            limits: BTreeMap::new(),
        }
    }

    /// The platform the keymap is built for.
    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// The default shortcuts of `registry` on `platform`: every command's, in registration
    /// order, then every command's choice shortcuts.
    ///
    /// A chord that is already bound with the same limit keeps its first action, and the
    /// later one is reported as a conflict.
    pub fn from_registry(registry: &Registry, platform: Platform) -> (Keymap, Vec<KeymapConflict>) {
        let commands = registry.commands().filter_map(|command| {
            let action = Action::Command(command.id.clone());
            Some((command.default_shortcut?, action))
        });
        let choices = registry.commands().flat_map(|command| {
            command.choice_shortcuts.iter().map(|(option, chord)| {
                let action = Action::Choice {
                    command: command.id.clone(),
                    option: option.clone(),
                };
                (*chord, action)
            })
        });
        let mut keymap = Keymap::new(platform);
        for command in registry.commands() {
            if let Some(limit) = &command.shortcut_limit {
                keymap.limits.insert(command.id.clone(), limit.clone());
            }
        }
        let mut conflicts = Vec::new();
        for (chord, action) in commands.chain(choices) {
            let chord = chord.normalized(platform);
            let key = (chord, keymap.limit_of(&action).cloned());
            match keymap.bindings.get(&key) {
                Some(kept) => conflicts.push(KeymapConflict {
                    chord,
                    kept: kept.clone(),
                    dropped: action,
                }),
                None => {
                    keymap.bindings.insert(key, action);
                }
            }
        }
        (keymap, conflicts)
    }

    /// The action `chord` starts while `panel` is the key panel and `workspace` is the key of the
    /// workspace shown: the action bound to the chord with that workspace as its limit, else with
    /// that panel as its limit, else with no limit.
    pub fn lookup(
        &self,
        chord: &KeyChord,
        panel: Option<&PanelId>,
        workspace: Option<&str>,
    ) -> Option<&Action> {
        let chord = chord.normalized(self.platform);
        let in_workspace = workspace.map(|key| KeyLimit::Workspace(key.to_owned()));
        let in_panel = panel.map(|panel| KeyLimit::Panel(panel.clone()));
        [in_workspace, in_panel]
            .into_iter()
            .flatten()
            .map(Some)
            .chain([None])
            .find_map(|limit| self.bindings.get(&(chord, limit)))
    }

    /// Where `action`'s shortcuts work, or `None` when they work everywhere.
    pub fn limit_of(&self, action: &Action) -> Option<&KeyLimit> {
        self.limits.get(action.command())
    }

    /// The other action bound to `chord` with the same limit as `action`: the one a new
    /// binding of `chord` to `action` would replace.
    pub fn clash(&self, chord: &KeyChord, action: &Action) -> Option<&Action> {
        let key = (
            chord.normalized(self.platform),
            self.limit_of(action).cloned(),
        );
        self.bindings.get(&key).filter(|bound| *bound != action)
    }

    /// The chords that start `action`, in ascending order.
    pub fn chords_for(&self, action: &Action) -> Vec<KeyChord> {
        let bound = self.bindings.iter().filter(|(_, bound)| *bound == action);
        bound.map(|((chord, _), _)| *chord).collect()
    }

    /// Binds `chord` to `action` and returns the action the chord started before with the same
    /// limit as `action`.
    pub fn bind(&mut self, chord: KeyChord, action: Action) -> Option<Action> {
        let key = (
            chord.normalized(self.platform),
            self.limit_of(&action).cloned(),
        );
        self.bindings.insert(key, action)
    }

    /// Removes the binding of `chord` to `action` and returns whether it existed.
    pub fn unbind(&mut self, chord: &KeyChord, action: &Action) -> bool {
        let key = (
            chord.normalized(self.platform),
            self.limit_of(action).cloned(),
        );
        if self.bindings.get(&key) != Some(action) {
            return false;
        }
        self.bindings.remove(&key).is_some()
    }

    /// Every binding, in ascending chord order; a chord appears once for each action bound on it.
    pub fn bindings(&self) -> impl Iterator<Item = (&KeyChord, &Action)> {
        self.bindings
            .iter()
            .map(|((chord, _), action)| (chord, action))
    }
}
