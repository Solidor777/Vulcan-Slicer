// SPDX-License-Identifier: AGPL-3.0-only
//! The commands over the themes, and what `read_themes` answers.
//!
//! The commands change the themes the window shares with them; the window takes each change in
//! the frame that made it. A theme is no part of a project, so they make no history entry.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use vulcan_cmd::control::{ThemeInfo, ThemesInfo};
use vulcan_cmd::{CommandDef, CommandError, CommandId, MessageDef, Mod, Registrar, RegistryError};
use vulcan_graph::{
    Message, ParamDef, ParamName, ParamSchema, ParamType, ParamValues, QualifiedName, Value,
};

#[cfg(test)]
mod tests;

use super::files::{Theme, Themes, base_id, colour_from, colour_text};
use super::roles::{Base, Role};
use super::stock::stock;
use crate::ThemeChoice;

/// The command that chooses a theme.
pub(crate) const CMD_CHOOSE: &str = "theme.choose";

/// The command that makes an own theme out of another theme.
pub(crate) const CMD_COPY: &str = "theme.copy";

/// The command that renames an own theme.
pub(crate) const CMD_RENAME: &str = "theme.rename";

/// The command that deletes an own theme.
pub(crate) const CMD_DELETE: &str = "theme.delete";

/// The command that gives a role of an own theme a colour.
pub(crate) const CMD_SET_COLOUR: &str = "theme.set_colour";

/// The command that puts a role, or every role, back to the colour of the base.
pub(crate) const CMD_RESET: &str = "theme.reset";

/// The names the commands know the choice of the system's look and the stock themes by.
const SYSTEM: &str = "System";
const DARK: &str = "Dark";
const LIGHT: &str = "Light";

/// The most characters of a theme's name.
const MAX_NAME_CHARS: usize = 100;

/// The keys of the messages that say why a command is refused, with their sentences.
const NAME_EMPTY: (&str, &str) = ("theme.name_empty", "Type a name.");
const NAME_TAKEN: (&str, &str) = ("theme.name_taken", "A theme named {name} already exists.");
const STOCK: (&str, &str) = ("theme.stock", "Copy this theme first.");
const UNKNOWN: (&str, &str) = ("theme.unknown", "No theme is named {name}.");
const UNKNOWN_ROLE: (&str, &str) = ("theme.unknown_role", "No role is named {role}.");
const BAD_COLOUR: (&str, &str) = ("theme.bad_colour", "A colour is written as #rrggbb.");
const FILE: (&str, &str) = (
    "theme.file",
    "The theme file could not be changed: {reason}.",
);

/// The themes, shared by the window and the commands.
pub(crate) type SharedThemes = Arc<Mutex<Themes>>;

/// The themes, locked.
pub(crate) fn lock(themes: &SharedThemes) -> MutexGuard<'_, Themes> {
    themes.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The name of `choice` as the commands take it.
fn choice_name(choice: &ThemeChoice) -> &str {
    match choice {
        ThemeChoice::System => SYSTEM,
        ThemeChoice::Dark => DARK,
        ThemeChoice::Light => LIGHT,
        ThemeChoice::Own(name) => name,
    }
}

/// The stock theme the commands know as `name`.
fn stock_named(name: &str) -> Option<Base> {
    match name {
        DARK => Some(Base::Dark),
        LIGHT => Some(Base::Light),
        _ => None,
    }
}

/// What `read_themes` answers: the chosen theme, and every theme with all its colours.
pub(crate) fn themes_info(themes: &Themes) -> ThemesInfo {
    let info = |name: &str, stock: bool, theme: &Theme| ThemeInfo {
        name: name.to_owned(),
        stock,
        base: base_id(theme.base).to_owned(),
        colours: Role::ALL
            .iter()
            .map(|&role| (role.id().to_owned(), colour_text(theme.colour(role))))
            .collect::<BTreeMap<_, _>>(),
        changed: theme.own.keys().map(|role| role.id().to_owned()).collect(),
    };
    let stocks = [(DARK, Base::Dark), (LIGHT, Base::Light)];
    let mut list: Vec<ThemeInfo> = stocks
        .iter()
        .map(|&(name, base)| info(name, true, &Theme::stock(base)))
        .collect();
    list.extend(themes.own().map(|theme| info(&theme.name, false, theme)));
    ThemesInfo {
        chosen: choice_name(themes.chosen()).to_owned(),
        themes: list,
    }
}

/// A refusal with the sentence of `key`, its placeholder `arg` filled.
fn refused(key: (&str, &str), arg: Option<(&str, &str)>) -> CommandError {
    let mut message = Message::new(message_key(key.0));
    if let Some((name, value)) = arg {
        message = message.with_arg(param_name(name), Value::Text(value.to_owned()));
    }
    CommandError::Failed(message)
}

fn message_key(key: &str) -> QualifiedName {
    QualifiedName::parse(key).expect("a built-in message key is valid")
}

fn param_name(name: &str) -> ParamName {
    ParamName::new(name).expect("a built-in name is valid")
}

/// The text of the setting `name`, which the command's schema gives a value.
fn text<'a>(params: &'a ParamValues, name: &str) -> &'a str {
    match params.get(&param_name(name)) {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

/// The own theme `name`, for a command that changes it.
fn own_theme(themes: &Themes, name: &str) -> Result<Theme, CommandError> {
    if stock_named(name).is_some() || name == SYSTEM {
        return Err(refused(STOCK, None));
    }
    let theme = themes.get(name).cloned();
    theme.ok_or_else(|| refused(UNKNOWN, Some(("name", name))))
}

/// `name` without outer spaces, when a new theme can have it.
fn free_name<'a>(themes: &Themes, name: &'a str) -> Result<&'a str, CommandError> {
    let name = name.trim();
    if name.is_empty() {
        Err(refused(NAME_EMPTY, None))
    } else if [SYSTEM, DARK, LIGHT].contains(&name) || themes.get(name).is_some() {
        Err(refused(NAME_TAKEN, Some(("name", name))))
    } else {
        Ok(name)
    }
}

/// The role with the id `id`.
fn role_of(id: &str) -> Result<Role, CommandError> {
    let role = Role::ALL.iter().copied().find(|role| role.id() == id);
    role.ok_or_else(|| refused(UNKNOWN_ROLE, Some(("role", id))))
}

fn file_refused(reason: impl ToString) -> CommandError {
    refused(FILE, Some(("reason", &reason.to_string())))
}

fn choose(themes: &mut Themes, params: &ParamValues) -> Result<(), CommandError> {
    let name = text(params, "name");
    let choice = match name {
        SYSTEM => ThemeChoice::System,
        DARK => ThemeChoice::Dark,
        LIGHT => ThemeChoice::Light,
        _ if themes.get(name).is_some() => ThemeChoice::Own(name.to_owned()),
        _ => return Err(refused(UNKNOWN, Some(("name", name)))),
    };
    themes.choose(choice);
    Ok(())
}

/// Makes the copy and chooses it.
fn copy(themes: &mut Themes, params: &ParamValues) -> Result<(), CommandError> {
    let from = text(params, "from");
    let mut theme = match stock_named(from) {
        Some(base) => Theme::stock(base),
        None => {
            let own = themes.get(from).cloned();
            own.ok_or_else(|| refused(UNKNOWN, Some(("name", from))))?
        }
    };
    let name = free_name(themes, text(params, "name"))?;
    name.clone_into(&mut theme.name);
    themes.save(&theme).map_err(file_refused)?;
    themes.choose(ThemeChoice::Own(theme.name));
    Ok(())
}

fn rename(themes: &mut Themes, params: &ParamValues) -> Result<(), CommandError> {
    let from = own_theme(themes, text(params, "theme"))?.name;
    if text(params, "name").trim() == from {
        return Ok(());
    }
    let to = free_name(themes, text(params, "name"))?;
    themes.rename(&from, to).map_err(file_refused)
}

fn delete(themes: &mut Themes, params: &ParamValues) -> Result<(), CommandError> {
    let name = own_theme(themes, text(params, "theme"))?.name;
    themes.delete(&name).map_err(file_refused)
}

fn set_colour(themes: &mut Themes, params: &ParamValues) -> Result<(), CommandError> {
    let mut theme = own_theme(themes, text(params, "theme"))?;
    let role = role_of(text(params, "role"))?;
    let colour = colour_from(text(params, "colour"));
    let colour = colour.ok_or_else(|| refused(BAD_COLOUR, None))?;
    if colour == stock(theme.base, role) {
        theme.own.remove(&role);
    } else {
        theme.own.insert(role, colour);
    }
    themes.save(&theme).map_err(file_refused)
}

fn reset(themes: &mut Themes, params: &ParamValues) -> Result<(), CommandError> {
    let mut theme = own_theme(themes, text(params, "theme"))?;
    match text(params, "role") {
        "" => theme.own.clear(),
        id => {
            theme.own.remove(&role_of(id)?);
        }
    }
    themes.save(&theme).map_err(file_refused)
}

/// A text setting. Without a default a run has to give it.
fn setting(name: &str, label: &str, default: Option<&str>, help: &str) -> ParamDef {
    ParamDef {
        name: param_name(name),
        label: label.to_owned(),
        help: help.to_owned(),
        ty: ParamType::Text {
            multiline: false,
            max_chars: MAX_NAME_CHARS,
        },
        default: default.map(|text| Value::Text(text.to_owned())),
    }
}

/// The engine mod of the theme commands.
pub(crate) struct ThemeMod(pub(crate) SharedThemes);

impl Mod for ThemeMod {
    fn namespace(&self) -> &str {
        "theme"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        for (key, english) in [
            NAME_EMPTY,
            NAME_TAKEN,
            STOCK,
            UNKNOWN,
            UNKNOWN_ROLE,
            BAD_COLOUR,
            FILE,
        ] {
            registrar.message(MessageDef::new(message_key(key), english))?;
        }
        let theme = || setting("theme", "Theme", None, "The theme to change.");
        let name = |help| setting("name", "Name", None, help);
        let role = |default| setting("role", "Role", default, "The thing that has the colour.");
        type Body = fn(&mut Themes, &ParamValues) -> Result<(), CommandError>;
        let commands: [(&str, &str, Body, Vec<ParamDef>); 6] = [
            (
                CMD_CHOOSE,
                "Choose theme",
                choose,
                vec![name("System, Dark, Light or an own theme.")],
            ),
            (
                CMD_COPY,
                "Copy theme",
                copy,
                vec![
                    setting("from", "From", None, "The theme to copy."),
                    name("The name of the copy."),
                ],
            ),
            (
                CMD_RENAME,
                "Rename theme",
                rename,
                vec![theme(), name("The new name.")],
            ),
            (CMD_DELETE, "Delete theme", delete, vec![theme()]),
            (
                CMD_SET_COLOUR,
                "Set theme colour",
                set_colour,
                vec![
                    theme(),
                    role(None),
                    setting("colour", "Colour", None, "The colour as #rrggbb."),
                ],
            ),
            (
                CMD_RESET,
                "Reset theme colour",
                reset,
                vec![theme(), role(Some(""))],
            ),
        ];
        for (id, label, body, params) in commands {
            let themes = Arc::clone(&self.0);
            let id = CommandId::parse(id).expect("a built-in command id is valid");
            let command =
                CommandDef::new(id, label, move |_, params| body(&mut lock(&themes), params));
            let schema = ParamSchema::new(params)
                .expect("a built-in command schema is valid")
                .grouped_as_options();
            registrar.command(command.with_params(schema).internal())?;
        }
        Ok(())
    }
}
