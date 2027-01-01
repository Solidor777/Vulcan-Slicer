// SPDX-License-Identifier: AGPL-3.0-only
//! The commands on the saved profiles of machines and resins.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Map, Value as Json};
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::PLATE;
use vulcan_graph::{
    KindId, Message, ObjectId, ParamDef, ParamName, ParamType, ParamValues, QualifiedName, Value,
};
use vulcan_profile::{
    Kind, Library, MachineValues, Profile, ProfileError, file_endings, start_values,
};
use vulcan_resin::print::{Moves, PrintFile};

pub(crate) use crate::command::{command_id, schema};
use crate::command::{plain, setting};
use crate::plate::{self, PlateProfile, slice_step};
use crate::problems::message;
use crate::slice::NO_MACHINE;
use crate::steps::register_messages;
use crate::{CommandContext, CommandDef, CommandError, Mod, Registrar, RegistryError};

#[cfg(test)]
pub(crate) mod tests;

/// The saved profiles, shared by the commands that use them.
pub(crate) type SharedLibrary = Arc<Mutex<Library>>;

/// The library, also after a thread stopped on a fault while it held it.
pub(crate) fn lock(library: &SharedLibrary) -> MutexGuard<'_, Library> {
    library.lock().unwrap_or_else(PoisonError::into_inner)
}

const RENAME_STAYS: &str = "profile.rename_stays";

const PLATE_KEEPS: &str = "profile.plate_keeps";

const TEXTS: [(&str, &str); 2] = [
    (RENAME_STAYS, "Renaming a profile cannot be undone."),
    (
        PLATE_KEEPS,
        "{machine} has no {setting}, so the plate keeps the earlier values.",
    ),
];

/// The most characters of the settings that one change of a profile gives.
const VALUES_CHARS: usize = 1 << 20;

/// Registers the `profile` commands.
pub(crate) struct ProfileMod {
    /// The saved profiles.
    pub(crate) library: SharedLibrary,
}

/// The body of one profile command.
type Run = fn(&mut CommandContext<'_>, &SharedLibrary, &ParamValues) -> Result<(), CommandError>;

impl Mod for ProfileMod {
    fn namespace(&self) -> &str {
        "profile"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        register_messages(registrar, &TEXTS)?;
        let to = || line("to", "New name", None, "The name the profile gets.");
        // A Prusa file is not read for its resin.
        let imported: Vec<&str> = std::iter::once("json")
            .chain(file_endings())
            .filter(|ending| !matches!(*ending, "sl1" | "sl1s"))
            .collect();
        let commands: [(&str, &str, Run, Vec<ParamDef>); 9] = [
            (
                "profile.new",
                "New profile",
                new,
                vec![
                    kind_setting(None),
                    name_setting(None),
                    line(
                        "from",
                        "Start from",
                        Some(Value::Text(String::new())),
                        "The profile of the same kind to copy; empty for none.",
                    ),
                ],
            ),
            (
                "profile.new_from_start",
                "Start values",
                new_from_start,
                vec![name_setting(None)],
            ),
            (
                "profile.set",
                "Save profile",
                set,
                vec![kind_setting(None), name_setting(None), values_setting()],
            ),
            (
                "profile.rename",
                "Rename profile",
                rename,
                vec![kind_setting(None), name_setting(None), to()],
            ),
            (
                "profile.copy_to",
                "Copy to printer",
                copy_to,
                vec![
                    kind_setting(None),
                    name_setting(None),
                    to(),
                    line("machine", "Printer", None, "The printer the copy is for."),
                    picking_plate_setting(),
                ],
            ),
            (
                "profile.import",
                "Import profile",
                import,
                vec![
                    kind_setting(Some(Value::Choice("resin".to_owned()))),
                    line(
                        "name",
                        "Name",
                        Some(Value::Text(String::new())),
                        "For a print file, the new resin's name; empty for the one in the file, or else \
                         the file's.",
                    ),
                    path_setting(false, &imported, "A profile file or a print file."),
                ],
            ),
            (
                "profile.export",
                "Export profile",
                export,
                vec![
                    kind_setting(None),
                    name_setting(None),
                    path_setting(
                        true,
                        &["json"],
                        "The file. An existing file is overwritten.",
                    ),
                ],
            ),
            (
                "profile.delete",
                "Delete profile",
                delete,
                vec![kind_setting(None), name_setting(None)],
            ),
            (
                "profile.save_from_project",
                "Save to profile",
                save_from_project,
                vec![kind_setting(None), name_setting(None), plate_setting()],
            ),
        ];
        for (id, label, run, settings) in commands {
            let library = Arc::clone(&self.library);
            let command = CommandDef::new(command_id(id), label, move |context, params| {
                run(context, &library, params)
            });
            registrar.command(command.with_params(schema(settings)).internal())?;
        }
        Ok(())
    }
}

/// A line of text.
fn line(id: &str, label: &str, default: Option<Value>, help: &str) -> ParamDef {
    let ty = ParamType::Text {
        multiline: false,
        max_chars: 255,
    };
    setting(id, label, ty, default, help)
}

/// The `name` setting: the profile a command acts on.
pub(crate) fn name_setting(default: Option<Value>) -> ParamDef {
    line("name", "Name", default, "The profile's name.")
}

/// The `plate` setting.
pub(crate) fn plate_setting() -> ParamDef {
    let ty = ParamType::Ref {
        kinds: vec![KindId::parse(PLATE).expect("a built-in kind id is valid")],
        optional: false,
    };
    setting("plate", "Plate", ty, None, "The plate of the project.")
}

/// The `plate` setting of a command that may give what it makes to a plate.
fn picking_plate_setting() -> ParamDef {
    let ty = ParamType::Ref {
        kinds: vec![KindId::parse(PLATE).expect("a built-in kind id is valid")],
        optional: true,
    };
    let help = "The plate that gets the copy; empty for none.";
    setting("plate", "Plate", ty, Some(Value::Ref(None)), help)
}

fn kind_setting(default: Option<Value>) -> ParamDef {
    let options = [
        ("machine", "Printer"),
        ("resin", "Resin"),
        ("support_type", "Support type"),
        ("support_rules", "Rule list"),
    ]
    .map(|(id, label)| vulcan_graph::ChoiceOption {
        id: id.to_owned(),
        label: label.to_owned(),
    })
    .to_vec();
    let ty = ParamType::Choice { options };
    let help = "A printer, a resin, a support type or a rule list.";
    setting("kind", "Kind", ty, default, help)
}

fn values_setting() -> ParamDef {
    let ty = ParamType::Text {
        multiline: true,
        max_chars: VALUES_CHARS,
    };
    setting(
        "values",
        "Values",
        ty,
        None,
        "The settings to change, as the \"values\" object of a profile file.",
    )
}

fn path_setting(save: bool, extensions: &[&str], help: &str) -> ParamDef {
    let ty = ParamType::FilePath {
        save,
        extensions: extensions.iter().map(|text| (*text).to_owned()).collect(),
    };
    setting("path", "File", ty, None, help)
}

/// The text the run gives as `setting`.
pub(crate) fn text<'a>(params: &'a ParamValues, setting: &str) -> &'a str {
    match params.get(&name(setting)) {
        Some(Value::Text(text) | Value::Choice(text)) => text,
        _ => "",
    }
}

/// The plate the run names.
pub(crate) fn plate_of(params: &ParamValues) -> Result<ObjectId, CommandError> {
    match params.get(&name("plate")) {
        Some(&Value::Ref(Some(plate))) => Ok(plate),
        _ => Err(refusal("Choose a plate.".to_owned())),
    }
}

fn kind_of(params: &ParamValues) -> Kind {
    match text(params, "kind") {
        "machine" => Kind::Machine,
        "support_type" => Kind::SupportType,
        "support_rules" => Kind::SupportRules,
        _ => Kind::Resin,
    }
}

/// The path the run names.
fn path_of(params: &ParamValues) -> &Path {
    match params.get(&name("path")) {
        Some(Value::Path(path)) => path,
        _ => Path::new(""),
    }
}

/// The name the run gives as `setting` for a profile to be.
fn new_name<'a>(params: &'a ParamValues, setting: &str) -> Result<&'a str, CommandError> {
    let new = text(params, setting);
    if new.is_empty() {
        return Err(refusal("A profile needs a name.".to_owned()));
    }
    Ok(new)
}

pub(crate) fn refusal(sentence: String) -> CommandError {
    CommandError::Failed(plain(sentence))
}

fn failure(error: ProfileError) -> CommandError {
    refusal(error.to_string())
}

/// The saved or built-in profile of `kind` called `wanted`.
pub(crate) fn found(library: &Library, kind: Kind, wanted: &str) -> Result<Profile, CommandError> {
    library.get(kind, wanted).cloned().ok_or_else(|| {
        let what = match kind {
            Kind::Machine => "machine",
            Kind::Resin => "resin",
            Kind::SupportType => "support type",
            Kind::SupportRules => "rule list",
        };
        refusal(format!("There is no {what} called {wanted}."))
    })
}

/// Saves a profile under a name that no profile of its kind has.
fn save_new(library: &mut Library, profile: Profile) -> Result<(), CommandError> {
    if library.get(profile.kind, &profile.name).is_some() {
        return Err(failure(ProfileError::NameTaken { name: profile.name }));
    }
    library.save(profile).map_err(failure)
}

fn new(
    _context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let (kind, name) = (kind_of(params), new_name(params, "name")?);
    let mut saved = lock(library);
    let from = text(params, "from");
    let profile = if from.is_empty() {
        Profile::new(kind, name)
    } else {
        let mut copy = found(&saved, kind, from)?;
        name.clone_into(&mut copy.name);
        copy
    };
    save_new(&mut saved, profile)
}

/// Changes the settings given, each of which loses its check mark, and takes the profile to the
/// plates that use it. A change of the built-in machine goes to a copy of it, which is then also
/// the printer of new projects when a plate moves to it.
fn set(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let (kind, old) = (kind_of(params), text(params, "name"));
    let given: Map<String, Json> = serde_json::from_str(text(params, "values"))
        .map_err(|_| refusal("The values are not a JSON object.".to_owned()))?;
    let mut saved = lock(library);
    let mut profile = found(&saved, kind, old)?;
    let forked = saved.is_built_in(kind, old);
    if forked {
        profile.name = saved.free_name(kind, &format!("My {old}"));
    }
    change(&mut profile, given)?;
    saved.save(profile.clone()).map_err(failure)?;
    drop(saved);
    let document = context.session().editor().document();
    let in_use = kind == Kind::Machine
        && document.objects().any(|object| {
            object.kind().to_string() == PLATE
                && plate::machine(document, object.id()).is_some_and(|used| used.name == old)
        });
    context.edit(|edit| plate::update(edit, old, &profile))?;
    if in_use {
        match plate::lacking(&profile) {
            Some(field) => {
                let key =
                    QualifiedName::parse(PLATE_KEEPS).expect("a built-in message key is valid");
                let machine = Value::Text(profile.name.clone());
                let why = Message::new(key)
                    .with_arg(name("machine"), machine)
                    .with_arg(name("setting"), Value::Text(plate::called(field)));
                context.say(why);
            }
            None if forked => {
                plate::keep_picked(context, library, PlateProfile::Machine, &profile.name);
            }
            None => {}
        }
    }
    Ok(())
}

/// Sets the settings of `given`, read as the `values` of a profile file are.
fn change(profile: &mut Profile, given: Map<String, Json>) -> Result<(), CommandError> {
    let names: Vec<String> = given.keys().cloned().collect();
    let mut file: Json =
        serde_json::from_str(&profile.to_text()).expect("a profile's text is JSON");
    file["values"] = Json::Object(given);
    let read = Profile::from_text(&file.to_string()).map_err(failure)?;
    for (field, value) in &read.values {
        if names.iter().any(|name| name == field.as_str()) {
            profile.set(field, value.clone()).map_err(failure)?;
        }
    }
    Ok(())
}

/// Renames the profile, here and in every state of the project's history, so that no undo brings
/// back a name that the library no longer has.
fn rename(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let (kind, old) = (kind_of(params), text(params, "name"));
    let to = new_name(params, "to")?;
    let left = lock(library).rename(kind, old, to).map_err(failure)?;
    context
        .editor_mut()
        .rewrite(|setting, value| renamed(kind, old, to, setting, value));
    let key = QualifiedName::parse(RENAME_STAYS).expect("a built-in message key is valid");
    context.say(Message::new(key));
    recycle_file(left)
}

/// Moves the file of a profile that left the library to the recycle bin.
fn recycle_file(file: Option<PathBuf>) -> Result<(), CommandError> {
    let Some(file) = file else {
        return Ok(());
    };
    vulcan_io::recycle(&file).map_err(|error| {
        failure(ProfileError::Io {
            reason: error.to_string(),
        })
    })
}

/// `value`, held as `setting`, with the profile of `kind` called `old` given the name `new`, or
/// none when it does not name that profile. A plate holds the text of its machine and resin, a
/// Slice step the name of its machine, and a resin names its machine as well.
fn renamed(kind: Kind, old: &str, new: &str, setting: &ParamName, value: &Value) -> Option<Value> {
    let Value::Text(held) = value else {
        return None;
    };
    if !matches!(setting.as_str(), "machine" | "resin") {
        return None;
    }
    let Ok(mut profile) = Profile::from_text(held) else {
        return (kind == Kind::Machine && held == old).then(|| Value::Text(new.to_owned()));
    };
    let of = ParamName::new("machine").expect("a built-in setting name is valid");
    if profile.kind == kind && profile.name == old {
        new.clone_into(&mut profile.name);
    } else if kind == Kind::Machine && profile.values.get(&of) == Some(&Value::Text(old.to_owned()))
    {
        profile.values.insert(of, Value::Text(new.to_owned()));
    } else {
        return None;
    }
    Some(Value::Text(profile.to_text()))
}

/// Saves a copy of a resin for another machine, and gives it to the plate the run names.
fn copy_to(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    if kind_of(params) != Kind::Resin {
        return Err(refusal("Only a resin is copied to a printer.".to_owned()));
    }
    let to = new_name(params, "to")?;
    let mut saved = lock(library);
    let resin = found(&saved, Kind::Resin, text(params, "name"))?;
    let machine = found(&saved, Kind::Machine, text(params, "machine"))?;
    let mut copy = resin.for_machine(&machine, to);
    plate::join_for(&machine, &mut copy);
    save_new(&mut saved, copy.clone())?;
    drop(saved);
    match params.get(&name("plate")) {
        Some(&Value::Ref(Some(plate))) => {
            context.edit(|edit| plate::pick_copy(edit, plate, &copy))?;
            plate::keep_picked(context, library, PlateProfile::Resin, &copy.name);
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Makes a resin of start values for the printer of the first plate, saves it and picks it there.
fn new_from_start(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let wanted = new_name(params, "name")?;
    let document = context.session().editor().document();
    let at = plate::first_plate(document);
    let machine =
        plate::machine(document, at).ok_or_else(|| CommandError::Failed(message(NO_MACHINE)))?;
    let mut resin = start_values(&machine);
    wanted.clone_into(&mut resin.name);
    plate::join_for(&machine, &mut resin);
    save_new(&mut lock(library), resin)?;
    let mut picked = params.clone();
    picked.insert(name("plate"), Value::Ref(Some(at)));
    plate::set_profile(context, library, PlateProfile::Resin, &picked)
}

fn import(
    _context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let path = path_of(params);
    let profile_file = path
        .extension()
        .is_some_and(|end| end.eq_ignore_ascii_case("json"));
    if profile_file {
        return lock(library).import(path).map(drop).map_err(failure);
    }
    let mut resin = resin_from_print(path, text(params, "name")).map_err(CommandError::Failed)?;
    let mut saved = lock(library);
    resin.name = saved.free_name(Kind::Resin, &resin.name);
    name_known_machine(&mut resin, &saved).map_err(failure)?;
    saved.save(resin).map_err(failure)
}

/// Gives `resin` the name of the first machine of `library` whose name in print files is the one
/// its machine setting holds, when there is one.
fn name_known_machine(resin: &mut Profile, library: &Library) -> Result<(), ProfileError> {
    let of = name("machine");
    let Some(Value::Text(written)) = resin.values.get(&of) else {
        return Ok(());
    };
    let known = library
        .all(Kind::Machine)
        .iter()
        .find(|machine| MachineValues::of(machine).print_name == *written);
    match known {
        Some(machine) => resin.set(&of, Value::Text(machine.name.clone())),
        None => Ok(()),
    }
}

fn export(
    _context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    lock(library)
        .export(kind_of(params), text(params, "name"), path_of(params))
        .map_err(failure)
}

fn delete(
    _context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let left = lock(library)
        .delete(kind_of(params), text(params, "name"))
        .map_err(failure)?;
    recycle_file(left)
}

/// Saves what the plate holds as the profile of the name given, new or not, and picks it there.
/// A resin replaces no saved resin other than the one the plate uses.
fn save_from_project(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let (kind, wanted) = (kind_of(params), new_name(params, "name")?);
    let held_as = match kind {
        Kind::Machine => PlateProfile::Machine,
        Kind::Resin => PlateProfile::Resin,
        Kind::SupportType | Kind::SupportRules => {
            return Err(refusal(
                "A plate holds only a printer and a resin.".to_owned(),
            ));
        }
    };
    let at = plate_of(params)?;
    let document = context.session().editor().document();
    let held = match held_as {
        PlateProfile::Machine => plate::machine(document, at),
        PlateProfile::Resin => plate::picked_resin(document, at),
    };
    let profile = match held_as {
        PlateProfile::Machine => {
            let mut machine =
                held.ok_or_else(|| refusal("The plate has no printer.".to_owned()))?;
            machine.name = wanted.to_owned();
            machine
        }
        PlateProfile::Resin => {
            let step = slice_step(document, at)
                .ok_or_else(|| refusal("The plate has no Slice step.".to_owned()))?;
            let saved = lock(library).get(kind, wanted).cloned();
            match saved {
                // The saved resin that the plate uses takes only what the project changed.
                Some(mut resin) if held.as_ref().is_some_and(|held| held.name == wanted) => {
                    for field in plate::changes(document, at) {
                        if let Some(value) = step.value(&field) {
                            resin.set(&field, value.clone()).map_err(failure)?;
                        }
                    }
                    resin
                }
                Some(resin) => {
                    return Err(failure(ProfileError::NameTaken { name: resin.name }));
                }
                None => {
                    let mut resin = held.unwrap_or_else(|| Profile::new(kind, wanted));
                    resin.name = wanted.to_owned();
                    for (field, value) in step.values() {
                        if resin.values.get(field).is_some_and(|held| held != value) {
                            resin.set(field, value.clone()).map_err(failure)?;
                        }
                    }
                    let of = ParamName::new("machine").expect("a built-in setting name is valid");
                    if resin.values.get(&of) == Some(&Value::Text(String::new()))
                        && let Some(machine) = plate::machine(document, at)
                    {
                        resin.set(&of, Value::Text(machine.name)).map_err(failure)?;
                    }
                    resin
                }
            }
        }
    };
    lock(library).save(profile.clone()).map_err(failure)?;
    context.edit(|edit| {
        plate::update(edit, wanted, &profile)?;
        plate::pick(edit, at, &profile)
    })?;
    plate::keep_picked(context, library, held_as, wanted);
    Ok(())
}

/// The resin that the print file `file` was written with, called `name`; when that is empty, as the
/// file calls it, or else as the file is called.
pub(crate) fn resin_from_print(file: &Path, name: &str) -> Result<Profile, Message> {
    let print = PrintFile::open(file).map_err(|error| plain(error.to_string()))?;
    let held = print.settings();
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let name = [name, &held.resin]
        .into_iter()
        .find(|name| !name.is_empty())
        .unwrap_or(&stem);
    let mut resin = Profile::new(Kind::Resin, name);
    let file_name = vulcan_io::file_name(file);
    let text = |text: &str| Value::Text(text.to_owned());
    let mut values = vec![
        ("layer_height".to_owned(), Value::number(held.layer_mm)),
        ("exposure".to_owned(), Value::number(held.exposure_s)),
        (
            "bottom_exposure".to_owned(),
            Value::number(held.bottom_exposure_s),
        ),
        ("light_power".to_owned(), Value::number(held.light_power)),
        (
            "bottom_light_power".to_owned(),
            Value::number(held.bottom_light_power),
        ),
        (
            "bottom_layers".to_owned(),
            Value::Int(held.bottom_layers.into()),
        ),
        (
            "transition_layers".to_owned(),
            Value::Int(held.transition_layers.into()),
        ),
        (
            "values_from".to_owned(),
            text(&format!("read from {file_name}")),
        ),
        (
            "edges".to_owned(),
            Value::Choice(if held.edges.smooth { "smooth" } else { "off" }.to_owned()),
        ),
        (
            "faintest_grey".to_owned(),
            Value::Int(held.edges.faintest_grey.into()),
        ),
        ("blur".to_owned(), Value::number(held.edges.blur_mm)),
        (
            "smooth_between_layers".to_owned(),
            Value::Bool(held.smooth_between_layers),
        ),
        ("density".to_owned(), Value::number(held.density_g_ml)),
        (
            "vat_temperature".to_owned(),
            Value::number(held.vat_celsius),
        ),
        ("resin_type".to_owned(), text(&held.resin_type)),
        ("film".to_owned(), text(&held.film)),
        ("maker".to_owned(), text(&held.resin_maker)),
        ("machine".to_owned(), text(&held.machine)),
    ];
    // One later picture is read as that of the supports, lit for its time as well as the first.
    if let [added_s] = held.exposures.added_s[..] {
        let support_s = held.exposure_s + added_s;
        values.push(("support_exposure".to_owned(), Value::number(support_s)));
    }
    for (prefix, moves) in [("bottom", &held.bottom), ("normal", &held.normal)] {
        values.extend(movement(prefix, moves));
    }
    for (field, value) in values {
        let field = ParamName::new(&field).expect("a built-in setting name is valid");
        // A number takes the unit of the setting it goes into.
        let value = match (value, resin.values.get(&field)) {
            (Value::Number { value, .. }, Some(&Value::Number { unit, .. })) => {
                Value::Number { value, unit }
            }
            (value, _) => value,
        };
        resin
            .set(&field, value)
            .map_err(|error| plain(error.to_string()))?;
    }
    Ok(resin)
}

/// The movement settings, by name, that describe `moves`.
pub(crate) fn movement(prefix: &str, moves: &Moves) -> Vec<(String, Value)> {
    let mut values = Vec::new();
    for (stage, travel) in (1..).zip(&moves.lift) {
        let setting = format!("{prefix}_lift_{stage}");
        values.push((format!("{setting}_speed"), Value::number(travel.speed_mm_s)));
        values.push((setting, Value::number(travel.height_mm)));
    }
    for (stage, speed) in (1..).zip(moves.down_speed_mm_s) {
        let setting = format!("{prefix}_return_{stage}_speed");
        values.push((setting, Value::number(speed)));
    }
    for (rest, seconds) in [
        ("before_exposure", moves.rest_before_exposure_s),
        ("before_lift", moves.rest_before_lift_s),
        ("after_lift", moves.rest_after_lift_s),
    ] {
        values.push((format!("{prefix}_rest_{rest}"), Value::number(seconds)));
    }
    values
}
