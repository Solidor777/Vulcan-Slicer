// SPDX-License-Identifier: AGPL-3.0-only
//! The machine and resin of a plate: what the project holds of them, and the commands that pick
//! them.

use std::sync::Arc;

use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{self, PLATE, SLICE};
use vulcan_graph::{
    Document, Message, Object, ObjectId, ParamName, ParamValues, QualifiedName, Transaction, Value,
};
use vulcan_profile::{Kind, MachineValues, Profile};
use vulcan_resin::print::{
    FileKind, Format, LeftOut, MoveSetting, Moves, PrintSettings, Travel, narrowed,
};
use vulcan_resin::raster::{Edges, Screen};

use crate::objects::arrange_command;
use crate::profiles::{
    SharedLibrary, command_id, found, lock, name_setting, plate_of, plate_setting, refusal, schema,
    text,
};
use crate::steps::register_messages;
use crate::{CommandContext, CommandDef, CommandError, Mod, Registrar, RegistryError};

#[cfg(test)]
mod tests;

const DROPPED_ONE: &str = "plate.change_dropped";
const DROPPED: &str = "plate.changes_dropped";

const TEXTS: [(&str, &str); 2] = [
    (DROPPED_ONE, "{count} change to {resin} was dropped."),
    (DROPPED, "{count} changes to {resin} were dropped."),
];

/// The resin picked for `plate`, with the values it had when picked. None when none is.
pub fn picked_resin(document: &Document, plate: ObjectId) -> Option<Profile> {
    held(document, plate, "resin")
}

/// The machine of `plate`.
pub fn machine(document: &Document, plate: ObjectId) -> Option<Profile> {
    held(document, plate, "machine")
}

/// The profile whose file text `plate` holds as `setting`.
fn held(document: &Document, plate: ObjectId, setting: &str) -> Option<Profile> {
    match document.object(plate)?.value(&name(setting))? {
        Value::Text(text) => Profile::from_text(text).ok(),
        _ => None,
    }
}

/// The Slice step of `plate`.
pub(crate) fn slice_step(document: &Document, plate: ObjectId) -> Option<&Object> {
    scene::steps_of(document, plate)
        .into_iter()
        .filter_map(|step| document.object(step))
        .find(|step| step.kind().to_string() == SLICE)
}

/// The settings whose value in use for `plate` differs from that of the picked resin.
pub fn changes(document: &Document, plate: ObjectId) -> Vec<ParamName> {
    let (Some(resin), Some(step)) = (picked_resin(document, plate), slice_step(document, plate))
    else {
        return Vec::new();
    };
    resin
        .values
        .into_iter()
        .filter(|(field, value)| step.value(field).is_some_and(|used| used != value))
        .map(|(field, _)| field)
        .collect()
}

/// The layer height of the plate that `model` stands on, mm; 0 on a plate without a resin.
pub(crate) fn layer_mm(document: &Document, model: ObjectId) -> f64 {
    let on = document
        .object(model)
        .and_then(|model| model.value(&name("plate")));
    let Some(&Value::Ref(Some(on))) = on else {
        return 0.0;
    };
    print_settings(document, on).map_or(0.0, |print| print.layer_mm)
}

/// What a print file of `plate` states: its machine, the name of the picked resin and the values
/// in use. None until the plate has a machine and a resin.
pub fn print_settings(document: &Document, plate: ObjectId) -> Option<PrintSettings> {
    let machine = machine(document, plate)?;
    let resin = picked_resin(document, plate)?;
    let step = slice_step(document, plate)?;
    settings_of(&machine, resin.name, |setting| step.value(&name(setting)))
}

/// The resin settings in use on `plate` that the files of its machine cannot hold as they are, in
/// the order of the settings. None until the plate has a machine and a resin.
pub fn left_out(document: &Document, plate: ObjectId) -> Vec<ParamName> {
    print_settings(document, plate).map_or_else(Vec::new, |settings| names_left_out(&settings))
}

/// The settings of `resin`, as it is saved, that the files of `machine` cannot hold as they are, in
/// the order of the settings.
pub fn left_out_of(machine: &Profile, resin: &Profile) -> Vec<ParamName> {
    let value = |setting: &str| resin.values.get(&name(setting));
    settings_of(machine, resin.name.clone(), value)
        .map_or_else(Vec::new, |settings| names_left_out(&settings))
}

/// The names of the resin settings that give way when `settings` are written to their file.
pub(crate) fn names_left_out(settings: &PrintSettings) -> Vec<ParamName> {
    let left_out = narrowed(settings).left_out.into_iter();
    left_out
        .map(|gone| match gone {
            LeftOut::BottomLayers => name("bottom_layers"),
            LeftOut::Move { bottom, setting } => {
                let prefix = if bottom { "bottom" } else { "normal" };
                let setting = match setting {
                    MoveSetting::Lift1 => "lift_1",
                    MoveSetting::Lift1Speed => "lift_1_speed",
                    MoveSetting::Lift2 => "lift_2",
                    MoveSetting::Lift2Speed => "lift_2_speed",
                    MoveSetting::Return1Speed => "return_1_speed",
                    MoveSetting::Return2Speed => "return_2_speed",
                    MoveSetting::RestBeforeExposure => "rest_before_exposure",
                    MoveSetting::RestBeforeLift => "rest_before_lift",
                    MoveSetting::RestAfterLift => "rest_after_lift",
                };
                name(&format!("{prefix}_{setting}"))
            }
        })
        .collect()
}

/// The ending of the print files of the machine of `plate`, without the point; none while it is
/// not filled in.
pub fn file_ending(document: &Document, plate: ObjectId) -> Option<String> {
    let machine = machine(document, plate)?;
    Some(MachineValues::of(&machine).file_ending).filter(|ending| !ending.is_empty())
}

/// Whether print files for `machine` have been compared with those of its maker's program: those
/// of the newer Anycubic format with the ending `pp1m`.
pub fn tried(machine: &Profile) -> bool {
    let values = MachineValues::of(machine);
    values.file_type == "pwsz" && values.file_ending == "pp1m"
}

/// What a print file for `machine` states of the resin called `resin`, whose settings `value`
/// looks up. None when a setting is not there.
fn settings_of<'a>(
    machine: &Profile,
    resin: String,
    value: impl Fn(&str) -> Option<&'a Value>,
) -> Option<PrintSettings> {
    let machine = MachineValues::of(machine);
    let format = match machine.file_type.as_str() {
        "anycubic" => Format::Anycubic {
            version: machine.file_version,
        },
        "goo" => Format::Goo,
        "ctb" => Format::Ctb,
        "sl1" => Format::Sl1,
        _ => Format::Pwsz,
    };
    let number = |setting: &str| match value(setting)? {
        Value::Number { value, .. } => Some(*value),
        _ => None,
    };
    let whole = |setting: &str| match value(setting)? {
        Value::Int(int) => u32::try_from(*int).ok(),
        _ => None,
    };
    let words = |setting: &str| match value(setting)? {
        Value::Text(text) | Value::Choice(text) => Some(text.clone()),
        _ => None,
    };
    let travel = |stage: String| {
        Some(Travel {
            height_mm: number(&stage)?,
            speed_mm_s: number(&format!("{stage}_speed"))?,
        })
    };
    let moves = |prefix: &str| {
        let down = |stage: u32| number(&format!("{prefix}_return_{stage}_speed"));
        Some(Moves {
            lift: [
                travel(format!("{prefix}_lift_1"))?,
                travel(format!("{prefix}_lift_2"))?,
            ],
            down_speed_mm_s: [down(1)?, down(2)?],
            rest_before_exposure_s: number(&format!("{prefix}_rest_before_exposure"))?,
            rest_before_lift_s: number(&format!("{prefix}_rest_before_lift"))?,
            rest_after_lift_s: number(&format!("{prefix}_rest_after_lift"))?,
        })
    };
    Some(PrintSettings {
        screen: Screen {
            pixels: machine.pixels,
            size_mm: [machine.size_mm.x, machine.size_mm.y],
            mirrored: machine.mirrored,
        },
        build_height_mm: machine.size_mm.z,
        machine: machine.print_name,
        layer_mm: number("layer_height")?,
        exposure_s: number("exposure")?,
        bottom_exposure_s: number("bottom_exposure")?,
        bottom_layers: whole("bottom_layers")?,
        transition_layers: whole("transition_layers")?,
        bottom: moves("bottom")?,
        normal: moves("normal")?,
        edges: Edges {
            smooth: words("edges")? == "smooth",
            faintest_grey: u8::try_from(whole("faintest_grey")?).ok()?,
            blur_mm: number("blur")?,
        },
        smooth_between_layers: matches!(value("smooth_between_layers")?, Value::Bool(true)),
        resin,
        resin_maker: words("maker")?,
        resin_type: words("resin_type")?,
        film: words("film")?,
        density_g_ml: number("density")?,
        vat_celsius: number("vat_temperature")?,
        file: FileKind {
            format,
            ending: machine.file_ending,
        },
    })
}

/// Gives `plate` the machine or resin `profile`: its text, and the plate size of a machine or
/// every value of a resin.
pub(crate) fn pick(
    edit: &mut Transaction<'_>,
    plate: ObjectId,
    profile: &Profile,
) -> Result<(), CommandError> {
    write(edit, plate, profile, &[])
}

/// Gives `plate` the `copy` of a resin. Where the plate uses the resin that was copied, the
/// values the project has changed stay changed.
pub(crate) fn pick_copy(
    edit: &mut Transaction<'_>,
    plate: ObjectId,
    copy: &Profile,
) -> Result<(), CommandError> {
    let document = edit.document();
    let same = picked_resin(document, plate)
        .is_some_and(|used| copy.copied_from.as_ref() == Some(&used.name));
    let kept = if same {
        changes(document, plate)
    } else {
        Vec::new()
    };
    write(edit, plate, copy, &kept)
}

/// The name of the machine that the plate's resin names, when it is not the plate's machine.
pub(crate) fn other_machine(
    document: &Document,
    plate: ObjectId,
) -> Option<(Profile, String, String)> {
    let resin = picked_resin(document, plate)?;
    let used = machine(document, plate)?.name;
    let own = match resin.values.get(&name("machine"))? {
        Value::Text(own) if !own.is_empty() && *own != used => own.clone(),
        _ => return None,
    };
    Some((resin, own, used))
}

/// Takes the changed `profile` to every plate that uses the one called `old`. Values that the
/// project has changed stay changed.
pub(crate) fn update(
    edit: &mut Transaction<'_>,
    old: &str,
    profile: &Profile,
) -> Result<(), CommandError> {
    let document = edit.document();
    let plates: Vec<(ObjectId, Vec<ParamName>)> = document
        .objects()
        .filter(|object| object.kind().to_string() == PLATE)
        .map(Object::id)
        .filter(|&plate| {
            let used = match profile.kind {
                Kind::Machine => machine(document, plate),
                Kind::Resin => picked_resin(document, plate),
                Kind::SupportType | Kind::SupportRules => None,
            };
            used.is_some_and(|used| used.name == old)
        })
        .map(|plate| {
            let kept = match profile.kind {
                Kind::Resin => changes(document, plate),
                Kind::Machine | Kind::SupportType | Kind::SupportRules => Vec::new(),
            };
            (plate, kept)
        })
        .collect();
    for (plate, kept) in plates {
        write(edit, plate, profile, &kept)?;
    }
    Ok(())
}

/// Writes `profile` into `plate`, leaving the values in use named in `kept`.
fn write(
    edit: &mut Transaction<'_>,
    plate: ObjectId,
    profile: &Profile,
    kept: &[ParamName],
) -> Result<(), CommandError> {
    let text = Value::Text(profile.to_text());
    match profile.kind {
        Kind::Machine => {
            edit.set(plate, &name("machine"), text)?;
            let size = MachineValues::of(profile).size_mm;
            edit.set(plate, &name("size"), Value::Point3(size))?;
        }
        Kind::Resin => {
            let step = slice_step(edit.document(), plate).map(Object::id);
            edit.set(plate, &name("resin"), text)?;
            if let Some(step) = step {
                for (field, value) in &profile.values {
                    if !kept.contains(field) {
                        edit.set(step, field, value.clone())?;
                    }
                }
            }
        }
        // A plate holds no profile of these kinds.
        Kind::SupportType | Kind::SupportRules => {}
    }
    Ok(())
}

/// The kinds of profile a plate holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlateProfile {
    /// The plate's printer.
    Machine,
    /// The plate's resin.
    Resin,
}

impl PlateProfile {
    /// The kind of the profile in the library.
    pub fn kind(self) -> Kind {
        match self {
            PlateProfile::Machine => Kind::Machine,
            PlateProfile::Resin => Kind::Resin,
        }
    }
}

/// Registers the `plate` commands that pick profiles.
pub(crate) struct PlateMod {
    /// The saved profiles.
    pub(crate) library: SharedLibrary,
}

impl Mod for PlateMod {
    fn namespace(&self) -> &str {
        "plate"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        register_messages(registrar, &TEXTS)?;
        for (id, label, kind) in [
            ("plate.set_machine", "Set machine", PlateProfile::Machine),
            ("plate.set_resin", "Set resin", PlateProfile::Resin),
        ] {
            let library = Arc::clone(&self.library);
            let command = CommandDef::new(command_id(id), label, move |context, params| {
                set_profile(context, &library, kind, params)
            });
            let settings = vec![plate_setting(), name_setting(None)];
            registrar.command(command.with_params(schema(settings)).internal())?;
        }
        registrar.command(arrange_command())
    }
}

/// Picks the profile of `kind` that the run names. Another resin drops the project's changes to
/// the one before it; picking the same one again keeps them.
fn set_profile(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    kind: PlateProfile,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let plate = plate_of(params)?;
    let profile = found(&lock(library), kind.kind(), text(params, "name"))?;
    let document = context.session().editor().document();
    if document
        .object(plate)
        .is_none_or(|object| object.kind().to_string() != PLATE)
    {
        return Err(refusal("There is no such plate.".to_owned()));
    }
    let mut kept = Vec::new();
    let mut dropped = None;
    if kind == PlateProfile::Resin
        && let Some(before) = picked_resin(document, plate)
    {
        let changed = changes(document, plate);
        if before.name == profile.name {
            kept = changed;
        } else if !changed.is_empty() {
            dropped = Some(dropped_message(changed.len(), before.name));
        }
    }
    context.edit(|edit| write(edit, plate, &profile, &kept))?;
    if let Some(message) = dropped {
        context.say(message);
    }
    Ok(())
}

/// The sentence that says how many changes to `resin` were dropped.
fn dropped_message(count: usize, resin: String) -> Message {
    let key = if count == 1 { DROPPED_ONE } else { DROPPED };
    let key = QualifiedName::parse(key).expect("a built-in message key is valid");
    Message::new(key)
        .with_arg(name("count"), Value::Int(count as i64))
        .with_arg(name("resin"), Value::Text(resin))
}
