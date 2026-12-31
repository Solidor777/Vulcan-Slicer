// SPDX-License-Identifier: AGPL-3.0-only
//! Themes and their files: one settings file for each own theme, in the folder `themes` beside
//! the preferences.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use egui::Color32;
use serde_json::{Map, Value as Json};

use super::roles::{Base, Role};
use super::stock::stock;
use crate::ThemeChoice;
use crate::settings_file::{SETTINGS_VERSION, SettingsError, SettingsFile, SettingsLoad};

/// The name of the folder of own themes in the config folder.
const THEMES_FOLDER: &str = "themes";

/// The `format` field of a theme file.
const THEME_TAG: &str = "vulcan-theme";

/// The extension of a theme file.
const EXTENSION: &str = "json";

/// The most bytes of a theme's name that go into its file name.
const MAX_STEM_BYTES: usize = 100;

/// The names Windows keeps for devices, which no file can have.
const DEVICES: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// A theme: a stock theme and the colours that differ from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Theme {
    /// The name a person gave it; empty for a stock theme.
    pub(crate) name: String,
    /// The stock theme it starts from.
    pub(crate) base: Base,
    /// The colours that differ from the stock theme's.
    pub(crate) own: BTreeMap<Role, Color32>,
}

impl Theme {
    /// The stock theme `base`.
    pub(crate) fn stock(base: Base) -> Theme {
        Theme {
            name: String::new(),
            base,
            own: BTreeMap::new(),
        }
    }

    /// The colour of `role` in this theme.
    pub(crate) fn colour(&self, role: Role) -> Color32 {
        let own = self.own.get(&role).copied();
        own.unwrap_or_else(|| stock(self.base, role))
    }
}

/// One own theme as its file holds it.
#[derive(Debug)]
struct Stored {
    /// The theme.
    theme: Theme,
    /// The colours of the file under ids this program has no role for.
    unknown: Map<String, Json>,
    /// The theme's file.
    path: PathBuf,
}

/// The own themes of the themes folder and the theme that is chosen.
#[derive(Debug)]
pub(crate) struct Themes {
    /// The themes folder.
    folder: PathBuf,
    /// The themes read, in the order of their file names.
    own: Vec<Stored>,
    /// The files that cannot be read, which stay as they are.
    unusable: Vec<PathBuf>,
    /// The look in use while the chosen own theme is not among the themes.
    fallback: Base,
    /// The chosen theme.
    chosen: ThemeChoice,
    /// Whether the chosen theme or a colour differs from what the window last took.
    changed: bool,
}

impl Themes {
    /// The themes in the folder `themes` of the config folder `config`, with `fallback` as
    /// the look of a chosen theme that is not there. A folder that does not exist holds none.
    pub(crate) fn load(config: &Path, fallback: Base) -> Themes {
        vulcan_prof::scope!(crate::prof::UI, "theme.load");
        let folder = config.join(THEMES_FOLDER);
        let mut paths: Vec<PathBuf> = match std::fs::read_dir(&folder) {
            Ok(entries) => entries
                .filter_map(|entry| Some(entry.ok()?.path()))
                .filter(|path| path.extension().is_some_and(|end| end == EXTENSION))
                .collect(),
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!(path = %folder.display(), %error, "the themes cannot be listed");
                }
                Vec::new()
            }
        };
        paths.sort();
        let mut themes = Themes {
            folder,
            own: Vec::new(),
            unusable: Vec::new(),
            fallback,
            chosen: ThemeChoice::System,
            changed: false,
        };
        for path in paths {
            let mut file = SettingsFile::new(path.clone(), THEME_TAG, SETTINGS_VERSION);
            match file.load(from_json) {
                SettingsLoad::Loaded((theme, unknown)) => themes.own.push(Stored {
                    theme,
                    unknown,
                    path,
                }),
                SettingsLoad::Unusable { .. } => themes.unusable.push(path),
                // The file went away after the folder was listed.
                SettingsLoad::Missing => {}
            }
        }
        themes
    }

    /// The own themes, in the order of their file names, new ones last.
    pub(crate) fn own(&self) -> impl Iterator<Item = &Theme> {
        self.own.iter().map(|stored| &stored.theme)
    }

    /// The chosen theme.
    pub(crate) fn chosen(&self) -> &ThemeChoice {
        &self.chosen
    }

    /// Chooses the theme `choice`.
    pub(crate) fn choose(&mut self, choice: ThemeChoice) {
        if let ThemeChoice::Own(name) = &choice
            && let Some(base) = self.get(name).map(|theme| theme.base)
        {
            self.fallback = base;
        }
        self.chosen = choice;
        self.changed = true;
    }

    /// Whether something changed since the last call.
    pub(crate) fn take_change(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Takes the colours of `theme` for the own theme of its name, without writing its file.
    pub(crate) fn preview(&mut self, theme: &Theme) {
        if let Some(stored) = self.own.iter_mut().find(|s| s.theme.name == theme.name) {
            stored.theme.clone_from(theme);
            self.changed = true;
        }
    }

    /// Gives the own theme `from` the name `to`, in the file it has.
    pub(crate) fn rename(&mut self, from: &str, to: &str) -> Result<(), SettingsError> {
        let Some(stored) = self.own.iter_mut().find(|s| s.theme.name == from) else {
            return Ok(());
        };
        let mut theme = stored.theme.clone();
        to.clone_into(&mut theme.name);
        let file = SettingsFile::new(stored.path.clone(), THEME_TAG, SETTINGS_VERSION);
        file.save(to_json(&theme, &stored.unknown))?;
        stored.theme = theme;
        if self.chosen == ThemeChoice::Own(from.to_owned()) {
            self.chosen = ThemeChoice::Own(to.to_owned());
        }
        self.changed = true;
        Ok(())
    }

    /// Puts the file of the own theme `name` into the recycle bin and drops the theme. The
    /// chosen theme gives way to the stock theme it starts from.
    pub(crate) fn delete(&mut self, name: &str) -> Result<(), String> {
        let Some(index) = self.own.iter().position(|s| s.theme.name == name) else {
            return Ok(());
        };
        vulcan_cmd::recycle(&self.own[index].path).map_err(|error| error.to_string())?;
        let gone = self.own.remove(index);
        if self.chosen == ThemeChoice::Own(gone.theme.name) {
            self.chosen = match gone.theme.base {
                Base::Dark => ThemeChoice::Dark,
                Base::Light => ThemeChoice::Light,
            };
        }
        self.changed = true;
        Ok(())
    }

    /// The own theme named `name`.
    pub(crate) fn get(&self, name: &str) -> Option<&Theme> {
        let mut themes = self.own.iter().map(|stored| &stored.theme);
        themes.find(|theme| theme.name == name)
    }

    /// The files of the themes folder that cannot be read.
    pub(crate) fn unusable(&self) -> &[PathBuf] {
        &self.unusable
    }

    /// The look in use while the chosen own theme is not among the themes.
    pub(crate) fn fallback(&self) -> Base {
        self.fallback
    }

    /// Writes `theme` to the file of the theme of its name, or to a new file when there is
    /// none, and keeps it among the themes.
    pub(crate) fn save(&mut self, theme: &Theme) -> Result<(), SettingsError> {
        let held = self.own.iter().position(|s| s.theme.name == theme.name);
        let (path, unknown) = match held {
            Some(index) => (
                self.own[index].path.clone(),
                self.own[index].unknown.clone(),
            ),
            None => (self.free_path(&theme.name), Map::new()),
        };
        let file = SettingsFile::new(path.clone(), THEME_TAG, SETTINGS_VERSION);
        file.save(to_json(theme, &unknown))?;
        let stored = Stored {
            theme: theme.clone(),
            unknown,
            path,
        };
        match held {
            Some(index) => self.own[index] = stored,
            None => self.own.push(stored),
        }
        self.changed = true;
        Ok(())
    }

    /// A path for a new theme named `name` that no file has: the name made safe for every
    /// system, with a number after it while that is taken.
    fn free_path(&self, name: &str) -> PathBuf {
        let stem = safe_stem(name);
        let at = |stem: &str| self.folder.join(format!("{stem}.{EXTENSION}"));
        let mut path = at(&stem);
        let mut number = 2;
        while path.exists() {
            path = at(&format!("{stem} {number}"));
            number += 1;
        }
        path
    }
}

/// `name` as the stem of a file name that Windows, macOS and Linux all take.
fn safe_stem(name: &str) -> String {
    let mut stem = String::new();
    for c in name.chars() {
        let kept = if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
            '_'
        } else {
            c
        };
        if stem.len() + kept.len_utf8() > MAX_STEM_BYTES {
            break;
        }
        stem.push(kept);
    }
    let stem = stem.trim_matches([' ', '.']);
    let first = stem.split('.').next().unwrap_or_default().trim_end();
    if stem.is_empty() {
        "theme".to_owned()
    } else if DEVICES
        .iter()
        .any(|device| first.eq_ignore_ascii_case(device))
    {
        format!("_{stem}")
    } else {
        stem.to_owned()
    }
}

/// The name of `base` in a settings file.
pub(crate) fn base_id(base: Base) -> &'static str {
    match base {
        Base::Dark => "dark",
        Base::Light => "light",
    }
}

/// The stock theme named `id`.
pub(crate) fn base_from(id: &str) -> Option<Base> {
    [Base::Dark, Base::Light]
        .into_iter()
        .find(|base| base_id(*base) == id)
}

/// The body of the file of `theme`, with the colours `unknown` written back.
fn to_json(theme: &Theme, unknown: &Map<String, Json>) -> Map<String, Json> {
    let mut colours = unknown.clone();
    for (role, colour) in &theme.own {
        colours.insert(role.id().to_owned(), Json::from(colour_text(*colour)));
    }
    let mut body = Map::new();
    body.insert("name".to_owned(), Json::from(theme.name.clone()));
    body.insert("base".to_owned(), Json::from(base_id(theme.base)));
    body.insert("colours".to_owned(), Json::Object(colours));
    body
}

/// The theme in the body of a theme file, and the colours of ids that no role has.
fn from_json(body: &Map<String, Json>) -> Result<(Theme, Map<String, Json>), String> {
    let refused = |field: &str| format!("the `{field}` field is absent or not a value it allows");
    let name = body.get("name").and_then(Json::as_str);
    let name = name.ok_or_else(|| refused("name"))?.to_owned();
    let base = body.get("base").and_then(Json::as_str).and_then(base_from);
    let base = base.ok_or_else(|| refused("base"))?;
    let colours = body.get("colours").and_then(Json::as_object);
    let mut unknown = colours.ok_or_else(|| refused("colours"))?.clone();
    let mut own = BTreeMap::new();
    for &role in Role::ALL {
        if let Some(value) = unknown.remove(role.id()) {
            let colour = value.as_str().and_then(colour_from);
            own.insert(role, colour.ok_or_else(|| refused(role.id()))?);
        }
    }
    Ok((Theme { name, base, own }, unknown))
}

/// `colour` written as `#rrggbb`.
pub(crate) fn colour_text(colour: Color32) -> String {
    let [red, green, blue, _] = colour.to_array();
    format!("#{red:02x}{green:02x}{blue:02x}")
}

/// The colour written as `#rrggbb`.
pub(crate) fn colour_from(text: &str) -> Option<Color32> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let [_, red, green, blue] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some(Color32::from_rgb(red, green, blue))
}
