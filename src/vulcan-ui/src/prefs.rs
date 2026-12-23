// SPDX-License-Identifier: GPL-3.0-only
//! Preferences: the user's choices that hold across documents and runs.

use std::collections::BTreeSet;

use vulcan_cmd::{Action, KeyChord, Keymap, Registry};
use vulcan_graph::ParamType;

use crate::NavigationMap;

mod json;
#[cfg(test)]
mod tests;

pub(crate) use json::{PREFERENCES_FILE, PREFERENCES_TAG, from_json, to_json};

/// The frame rate cap of new preferences, in frames per second.
pub(crate) const DEFAULT_FRAME_RATE_CAP: u32 = 60;

/// The lowest and the highest frame rate cap, in frames per second.
pub(crate) const FRAME_RATE_CAP_RANGE: std::ops::RangeInclusive<u32> = 10..=1000;

/// Which colours the interface uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemeChoice {
    /// Light or dark, as the operating system is set.
    #[default]
    System,
    /// Dark text on light surfaces.
    Light,
    /// Light text on dark surfaces.
    Dark,
}

/// The user's changes to the default keymap.
///
/// The chords are as a keymap stores them: normalized for the keymap's platform.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeymapOverrides {
    /// Each chord the user bound, with its action, in chord order.
    pub bound: Vec<(KeyChord, Action)>,
    /// Each default binding the user removed, as a chord and the one action taken off it, in
    /// chord order.
    pub unbound: Vec<(KeyChord, Action)>,
}

impl KeymapOverrides {
    /// The changes that turn the keymap `defaults` into `current`.
    ///
    /// For every chord, `unbound` lists each action `defaults` binds on it that `current` does
    /// not, and `bound` lists each action `current` binds on it that `defaults` does not. An
    /// action both keymaps bind on the chord is in neither list.
    pub fn diff(defaults: &Keymap, current: &Keymap) -> KeymapOverrides {
        let on = |keymap: &Keymap, chord: &KeyChord| -> BTreeSet<Action> {
            let bound = keymap.bindings().filter(|(other, _)| *other == chord);
            bound.map(|(_, action)| action.clone()).collect()
        };
        let chords: BTreeSet<KeyChord> = defaults
            .bindings()
            .chain(current.bindings())
            .map(|(chord, _)| *chord)
            .collect();
        let mut overrides = KeymapOverrides::default();
        for chord in chords {
            let now = on(current, &chord);
            let before = on(defaults, &chord);
            let removed = before.difference(&now).cloned();
            overrides
                .unbound
                .extend(removed.map(|action| (chord, action)));
            let added = now.difference(&before).cloned();
            overrides.bound.extend(added.map(|action| (chord, action)));
        }
        overrides
    }

    /// Applies the changes to `keymap`: removes each `unbound` action from its chord, then binds
    /// every `bound` chord whose command, and option if it names one, `registry` holds.
    ///
    /// A chord bound to an action no mod registered is skipped and logged, so the preferences
    /// of a mod that is not loaded do no harm.
    pub fn apply(&self, keymap: &mut Keymap, registry: &Registry) {
        for (chord, action) in &self.unbound {
            keymap.unbind(chord, action);
        }
        for (chord, action) in &self.bound {
            let registered = match action {
                Action::Command(id) => registry.command(id).is_some(),
                Action::Choice { command, option } => {
                    let defs = registry.command(command).map(|def| def.params.defs());
                    defs.into_iter().flatten().any(|def| match &def.ty {
                        ParamType::Choice { options } => {
                            options.iter().any(|known| known.id == *option)
                        }
                        _ => false,
                    })
                }
            };
            if registered {
                keymap.bind(*chord, action.clone());
            } else {
                tracing::warn!(%chord, ?action, "a key binding names an action no mod registered");
            }
        }
    }

    /// Whether there are no changes.
    pub fn is_empty(&self) -> bool {
        self.bound.is_empty() && self.unbound.is_empty()
    }
}

/// The user's choices about remote control: whether other programs may drive the application, and
/// the access key they must give.
///
/// The key is kept so that a program that was given it works again after a restart. It is a
/// secret: it is written to the preferences file and shown on the preferences page, and nowhere
/// else.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemotePreferences {
    /// Whether remote control is on now.
    pub on: bool,
    /// Whether remote control starts again when the application starts.
    pub keep_on: bool,
    /// The access key, once remote control has been turned on.
    pub key: Option<String>,
}

/// The user's preferences.
#[derive(Clone, Debug, PartialEq)]
pub struct Preferences {
    /// Which colours the interface uses.
    pub theme: ThemeChoice,
    /// The changes to the default keymap.
    pub keymap: KeymapOverrides,
    /// The gestures that move a view.
    pub navigation: NavigationMap,
    /// The choices about remote control.
    pub remote: RemotePreferences,
    /// The most frames the window draws in a second, from 10 to 1000. The window reads a value
    /// outside that range as the nearest end of it; a preferences file that holds one is refused.
    pub frame_rate_cap: u32,
    /// The most memory results are kept in, in bytes; `None` means a quarter of the computer's
    /// memory.
    pub memory_limit_bytes: Option<u64>,
}

impl Default for Preferences {
    /// The system theme, the default keymap and the default navigation, remote control off, at
    /// most 60 frames a second and a quarter of the computer's memory for results.
    fn default() -> Preferences {
        Preferences {
            theme: ThemeChoice::default(),
            keymap: KeymapOverrides::default(),
            navigation: NavigationMap::default(),
            remote: RemotePreferences::default(),
            frame_rate_cap: DEFAULT_FRAME_RATE_CAP,
            memory_limit_bytes: None,
        }
    }
}
