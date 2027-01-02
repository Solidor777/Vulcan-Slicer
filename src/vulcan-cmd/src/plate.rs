// SPDX-License-Identifier: AGPL-3.0-only
//! The machine and resin of a plate: what the project holds of them, and the commands that pick
//! them.

use std::sync::Arc;

use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{self, PLATE, SLICE};
use vulcan_graph::{
    Document, KindId, Message, Object, ObjectId, ParamName, ParamType, ParamValues, QualifiedName,
    Transaction, Value,
};
use vulcan_profile::{Field, Kind, MachineValues, Profile, fields, photon_p1_max};
use vulcan_resin::print::{
    Exposures, FileKind, Format, LeftOut, MoveSetting, Moves, PrintSettings, TimesWay, Travel,
    joined, narrowed, plan_times, ways_of, without_place,
};
use vulcan_resin::raster::{Edges, Screen};

use crate::objects::{arrange_command, shift_on_plate};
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

const INCOMPLETE: &str = "plate.incomplete";

const TEXTS: [(&str, &str); 3] = [
    (DROPPED_ONE, "{count} change to {resin} was dropped."),
    (DROPPED, "{count} changes to {resin} were dropped."),
    (INCOMPLETE, "{machine} has no {setting}."),
];

/// The first plate of the project.
pub fn first_plate(document: &Document) -> ObjectId {
    let kind = KindId::parse(PLATE).expect("a built-in kind id is valid");
    let plate = document.objects_of_kind(&kind).next();
    plate.expect("a project has a plate").id()
}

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

/// The grey that cures as much as white does in half the time, as the Slice step `step` holds it.
pub(crate) fn half_grey(step: &Object) -> Option<u8> {
    match step.value(&name("half_grey"))? {
        &Value::Int(grey) => u8::try_from(grey).ok(),
        _ => None,
    }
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

/// Whether the files of `machine` light the supports of `resin`, as it is saved, as long as its
/// model, the two times being different and the file holding too few greys.
pub fn supports_come_out_same(machine: &Profile, resin: &Profile) -> bool {
    let value = |setting: &str| resin.values.get(&name(setting));
    let half_grey = match value("half_grey") {
        Some(&Value::Int(grey)) => u8::try_from(grey).ok(),
        _ => None,
    };
    let settings = settings_of(machine, resin.name.clone(), value);
    let Some((settings, half_grey)) = settings.zip(half_grey) else {
        return false;
    };
    let Some(support_s) = settings.support_exposure_s else {
        return false;
    };
    let parts_s = [support_s, settings.exposure_s];
    let mut plan = plan_times(settings.exposures.way, settings.exposure_s, &parts_s);
    plan.hold_greys(half_grey, &settings.file);
    plan.joined(&parts_s, 0)
}

/// The grey, of 255, that the files of `machine` raise the faintest grey of `resin` to, as it is
/// saved; none when they hold it as it is.
pub fn raised_grey(machine: &Profile, resin: &Profile) -> Option<u8> {
    let value = |setting: &str| resin.values.get(&name(setting));
    let settings = settings_of(machine, resin.name.clone(), value)?;
    let narrowed = narrowed(&settings);
    let raised = narrowed.left_out.contains(&LeftOut::FaintestGrey);
    raised.then_some(narrowed.settings.edges.faintest_grey)
}

/// The settings of `resin` that have to be filled in for `machine` and are not. Those the files of
/// the machine have no place for are not among them. Without a machine, all that a resin needs is.
pub fn missing(machine: Option<&Profile>, resin: &Profile) -> Vec<&'static Field> {
    let mut missing = resin.missing();
    if let Some(machine) = machine {
        missing.retain(|field| !no_place_for(machine, field.def.name.as_str()));
    }
    missing
}

/// Whether the files of `machine` have no place for the resin setting called `setting`. Half-time
/// grey has one only where parts get their times by darker grey.
pub fn no_place_for(machine: &Profile, setting: &str) -> bool {
    let machine = MachineValues::of(machine);
    names_without(&file_kind(&machine), times_way_of(&machine))
        .iter()
        .any(|without| without.as_str() == setting)
}

/// Whether the resin setting called `setting` is shown for `machine`, `left_out` being the
/// settings that its file writes with another value or adds to another. One that the files have no
/// place for is shown while its value takes part in what is written, or while the second light of
/// a layer uses it.
pub fn shown(machine: &Profile, setting: &str, left_out: &[ParamName]) -> bool {
    !no_place_for(machine, setting)
        || left_out.iter().any(|name| name.as_str() == setting)
        || second_light_uses(machine, setting)
}

/// Whether lighting a layer again on `machine` uses the resin setting called `setting` though its
/// files have no place for it on its own.
pub fn second_light_uses(machine: &Profile, setting: &str) -> bool {
    no_place_for(machine, setting) && used_by_second_light(times_way(machine), setting)
}

/// Whether lighting a layer again, as `way` says, uses the resin setting called `setting` though
/// no file states it on its own: the rests round the lift.
fn used_by_second_light(way: TimesWay, setting: &str) -> bool {
    way == TimesWay::Again
        && (setting.ends_with("_rest_before_lift") || setting.ends_with("_rest_after_lift"))
}

/// The resin settings that files of the kind `file` have no place for, where parts get their times
/// `way`.
fn names_without(file: &FileKind, way: TimesWay) -> Vec<ParamName> {
    let mut names: Vec<ParamName> = without_place(file).into_iter().map(setting_name).collect();
    if way != TimesWay::Grey {
        names.push(name("half_grey"));
    }
    names
}

/// The settings of `resin` that are marked to be checked and are shown for `machine`.
pub fn to_check(machine: Option<&Profile>, resin: &Profile) -> Vec<ParamName> {
    let left_out = machine.map_or_else(Vec::new, |machine| left_out_of(machine, resin));
    (resin.to_check.iter())
        .filter(|setting| machine.is_none_or(|machine| shown(machine, setting.as_str(), &left_out)))
        .cloned()
        .collect()
}

/// The values that a print file of `plate` states for the resin settings in use, by name.
pub fn written(document: &Document, plate: ObjectId) -> Vec<(ParamName, Value)> {
    let Some((settings, step)) = print_settings(document, plate).zip(slice_step(document, plate))
    else {
        return Vec::new();
    };
    stated(&settings, |setting| step.value(setting))
}

/// The values that a file of `machine` states for the settings of `resin`, as it is saved.
pub fn written_of(machine: &Profile, resin: &Profile) -> Vec<(ParamName, Value)> {
    let value = |setting: &str| resin.values.get(&name(setting));
    settings_of(machine, resin.name.clone(), value).map_or_else(Vec::new, |settings| {
        stated(&settings, |setting| resin.values.get(setting))
    })
}

/// What the file of `settings` states, each number in the unit of the value that `held` has for it.
fn stated<'a>(
    settings: &PrintSettings,
    held: impl Fn(&ParamName) -> Option<&'a Value>,
) -> Vec<(ParamName, Value)> {
    by_name(&narrowed(settings).settings)
        .into_iter()
        .filter_map(|(setting, value)| {
            let value = match (value, held(&setting)?) {
                (Value::Number { value, .. }, &Value::Number { unit, .. }) => {
                    Value::Number { value, unit }
                }
                (value, _) => value,
            };
            Some((setting, value))
        })
        .collect()
}

/// The resin settings that describe the exposures, layers and movement of `settings`.
fn by_name(settings: &PrintSettings) -> Vec<(ParamName, Value)> {
    let mut values = vec![
        ("exposure".to_owned(), Value::number(settings.exposure_s)),
        (
            "bottom_exposure".to_owned(),
            Value::number(settings.bottom_exposure_s),
        ),
        (
            "bottom_layers".to_owned(),
            Value::Int(settings.bottom_layers.into()),
        ),
        (
            "transition_layers".to_owned(),
            Value::Int(settings.transition_layers.into()),
        ),
        (
            "faintest_grey".to_owned(),
            Value::Int(settings.edges.faintest_grey.into()),
        ),
    ];
    for (prefix, moves) in [("bottom", &settings.bottom), ("normal", &settings.normal)] {
        values.extend(crate::profiles::movement(prefix, moves));
    }
    values
        .into_iter()
        .map(|(setting, value)| (name(&setting), value))
        .collect()
}

/// Moves each value of `resin` that the files of `machine` add to another, or take the place of
/// another with, into the setting they hold, and marks what changes there to be checked.
pub(crate) fn join_for(machine: &Profile, resin: &mut Profile) {
    let value = |setting: &str| resin.values.get(&name(setting));
    let Some(settings) = settings_of(machine, resin.name.clone(), value) else {
        return;
    };
    for (setting, value) in by_name(&joined(&settings)) {
        let field = (fields(Kind::Resin).iter())
            .find(|field| field.def.name == setting)
            .expect("a resin has every setting of the movement");
        let Some(held) = resin.values.get(&field.def.name) else {
            continue;
        };
        // A sum can pass the most the setting takes.
        let value = match (value, held, &field.def.ty) {
            (
                Value::Number { value, .. },
                &Value::Number { unit, .. },
                &ParamType::Number { max, .. },
            ) => Value::Number {
                value: value.min(max),
                unit,
            },
            (Value::Int(value), _, &ParamType::Int { max, .. }) => Value::Int(value.min(max)),
            (value, _, _) => value,
        };
        if *held != value {
            resin.values.insert(field.def.name.clone(), value);
            if !no_place_for(machine, setting.as_str()) {
                resin.to_check.insert(field.def.name.clone());
            }
        }
    }
}

/// The first setting that `machine` lacks to stand on a plate. A missing ending only keeps a
/// print file from being saved.
pub(crate) fn lacking(machine: &Profile) -> Option<&'static Field> {
    machine
        .missing()
        .into_iter()
        .find(|field| field.def.name.as_str() != "file_ending")
}

/// The names of the resin settings that give way when `settings` are written to their file.
pub(crate) fn names_left_out(settings: &PrintSettings) -> Vec<ParamName> {
    let left_out = narrowed(settings).left_out.into_iter();
    left_out.map(setting_name).collect()
}

/// The resin settings that a file written with `settings` has no place for and that are not shown.
pub(crate) fn names_not_used(settings: &PrintSettings) -> Vec<ParamName> {
    let way = settings.exposures.way;
    let left_out = names_left_out(settings);
    (names_without(&settings.file, way).into_iter())
        .filter(|setting| {
            !left_out.contains(setting) && !used_by_second_light(way, setting.as_str())
        })
        .collect()
}

/// The name of the resin setting that `of` stands for.
fn setting_name(of: LeftOut) -> ParamName {
    match of {
        LeftOut::Exposure => name("exposure"),
        LeftOut::BottomExposure => name("bottom_exposure"),
        LeftOut::SupportExposure => name("support_exposure"),
        LeftOut::BottomLayers => name("bottom_layers"),
        LeftOut::TransitionLayers => name("transition_layers"),
        LeftOut::FaintestGrey => name("faintest_grey"),
        LeftOut::LightPower => name("light_power"),
        LeftOut::BottomLightPower => name("bottom_light_power"),
        LeftOut::VatTemperature => name("vat_temperature"),
        LeftOut::Film => name("film"),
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
    }
}

/// The ending of the print files of the machine of `plate`, without the point; none while it is
/// not filled in.
pub fn file_ending(document: &Document, plate: ObjectId) -> Option<String> {
    let machine = machine(document, plate)?;
    Some(MachineValues::of(&machine).file_ending).filter(|ending| !ending.is_empty())
}

/// Whether print files for `machine` have been compared with those of its maker's program. Only
/// those of the built-in Anycubic Photon P1 Max have.
pub fn tried(machine: &Profile) -> bool {
    *machine == photon_p1_max()
}

/// The way the print files for `machine` give parts of a layer different times: the one the
/// machine names, where `automatic` picks by the form of its files. `One` where that form cannot
/// hold the choice.
pub fn times_way(machine: &Profile) -> TimesWay {
    times_way_of(&MachineValues::of(machine))
}

/// The ways the print files for `machine` can give parts of a layer different times.
pub fn ways(machine: &Profile) -> &'static [TimesWay] {
    ways_of(&file_kind(&MachineValues::of(machine)))
}

fn times_way_of(machine: &MachineValues) -> TimesWay {
    let file = file_kind(machine);
    let way = match machine.times_in_layer.as_str() {
        "automatic" => match file.format {
            Format::Ctb => TimesWay::Again,
            Format::Pwsz => TimesWay::Second,
            Format::Anycubic { .. }
            | Format::Cxdlp
            | Format::CxdlpV4 { .. }
            | Format::Goo
            | Format::Sl1 => TimesWay::One,
        },
        "again" => TimesWay::Again,
        "second" => TimesWay::Second,
        "grey" => TimesWay::Grey,
        _ => TimesWay::One,
    };
    if ways_of(&file).contains(&way) {
        way
    } else {
        TimesWay::One
    }
}

/// The kind of print file that `machine` reads.
fn file_kind(machine: &MachineValues) -> FileKind {
    let format = match machine.file_type.as_str() {
        "anycubic" => Format::Anycubic {
            version: machine.file_version,
        },
        "goo" => Format::Goo,
        "ctb" => Format::Ctb,
        "sl1" => Format::Sl1,
        "cxdlp" => Format::Cxdlp,
        // The screen of the HALOT-X1, which reads pairs of pixels.
        "cxdlpv4" => Format::CxdlpV4 {
            pairs: machine.pixels == [15120, 6230],
        },
        _ => Format::Pwsz,
    };
    FileKind {
        format,
        ending: machine.file_ending.clone(),
    }
}

/// How a sentence names the setting `field` of a machine.
pub(crate) fn called(field: &Field) -> String {
    match field.def.name.as_str() {
        // Its label stands under the heading that says what it is the type of.
        "file_type" => "print file type".to_owned(),
        _ => field.def.label.to_lowercase(),
    }
}

/// What a print file for `machine` states of the resin called `resin`, whose settings `value`
/// looks up. None when a setting is not there.
fn settings_of<'a>(
    machine: &Profile,
    resin: String,
    value: impl Fn(&str) -> Option<&'a Value>,
) -> Option<PrintSettings> {
    let machine = MachineValues::of(machine);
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
        machine: machine.print_name.clone(),
        layer_mm: number("layer_height")?,
        exposure_s: number("exposure")?,
        exposures: Exposures {
            way: times_way_of(&machine),
            added_s: Vec::new(),
            shades: Vec::new(),
        },
        // A resin that leaves it empty holds no value, or 0.
        support_exposure_s: number("support_exposure").filter(|&support_s| support_s > 0.0),
        bottom_exposure_s: number("bottom_exposure")?,
        light_power: number("light_power")?,
        bottom_light_power: number("bottom_light_power")?,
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
        file: file_kind(&machine),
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
    let own = printer_other_than(&resin, &used)?.to_owned();
    Some((resin, own, used))
}

/// The printer that `resin` names, when it is not the one called `used`. A resin that names none is
/// for any printer.
pub(crate) fn printer_other_than<'a>(resin: &'a Profile, used: &str) -> Option<&'a str> {
    match resin.values.get(&name("machine"))? {
        Value::Text(own) if !own.is_empty() && own != used => Some(own),
        _ => None,
    }
}

/// Takes the changed `profile` to every plate that uses the one called `old`. Values that the
/// project has changed stay changed. A plate keeps its machine when the changed one lacks a
/// setting a plate needs.
pub(crate) fn update(
    edit: &mut Transaction<'_>,
    old: &str,
    profile: &Profile,
) -> Result<(), CommandError> {
    if profile.kind == Kind::Machine && lacking(profile).is_some() {
        return Ok(());
    }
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
            ("plate.set_machine", "Set printer", PlateProfile::Machine),
            ("plate.set_resin", "Set resin", PlateProfile::Resin),
        ] {
            let library = Arc::clone(&self.library);
            let command = CommandDef::new(command_id(id), label, move |context, params| {
                set_profile(context, &library, kind, params)
            });
            let settings = vec![plate_setting(), name_setting(None)];
            registrar.command(command.with_params(schema(settings)).internal())?;
        }
        registrar.command(crate::objects::fill_command())?;
        registrar.command(crate::objects::exposure_test_command())?;
        registrar.command(arrange_command())
    }
}

/// Picks the profile of `kind` that the run names. Another resin drops the project's changes to
/// the one before it; picking the same one again keeps them. With the first machine of a plate,
/// what stands on it keeps its place relative to the middle of the plate.
pub(crate) fn set_profile(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    kind: PlateProfile,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let plate = plate_of(params)?;
    let profile = found(&lock(library), kind.kind(), text(params, "name"))?;
    let document = context.session().editor().document();
    let Some(object) = document
        .object(plate)
        .filter(|object| object.kind().to_string() == PLATE)
    else {
        return Err(refusal("There is no such plate.".to_owned()));
    };
    // How far the middle of the plate moves when it gets its first machine.
    let mut shift = None;
    if kind == PlateProfile::Machine {
        if let Some(field) = lacking(&profile) {
            let key = QualifiedName::parse(INCOMPLETE).expect("a built-in message key is valid");
            let why = Message::new(key)
                .with_arg(name("machine"), Value::Text(profile.name.clone()))
                .with_arg(name("setting"), Value::Text(called(field)));
            return Err(CommandError::Failed(why));
        }
        if machine(document, plate).is_none()
            && let Some(&Value::Point3(size)) = object.value(&name("size"))
        {
            let grown = MachineValues::of(&profile).size_mm - size;
            shift = Some((grown.truncate() / 2.0).extend(0.0));
        }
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
    if let Some(by) = shift {
        shift_on_plate(context, plate, by)?;
    }
    context.edit(|edit| write(edit, plate, &profile, &kept))?;
    keep_picked(context, library, kind, &profile.name);
    if let Some(message) = dropped {
        context.say(message);
    }
    Ok(())
}

/// Keeps the printer or resin called `picked` as the one new projects get. Where that cannot be
/// written, the person is told and goes on with the one chosen.
pub(crate) fn keep_picked(
    context: &mut CommandContext<'_>,
    library: &SharedLibrary,
    kind: PlateProfile,
    picked: &str,
) {
    let kept = match kind {
        PlateProfile::Machine => lock(library).pick_machine(picked),
        PlateProfile::Resin => lock(library).pick_resin(picked),
    };
    if let Err(error) = kept {
        context.say(crate::command::plain(error.to_string()));
    }
}

/// The sentence that says how many changes to `resin` were dropped.
fn dropped_message(count: usize, resin: String) -> Message {
    let key = if count == 1 { DROPPED_ONE } else { DROPPED };
    let key = QualifiedName::parse(key).expect("a built-in message key is valid");
    Message::new(key)
        .with_arg(name("count"), Value::Int(count as i64))
        .with_arg(name("resin"), Value::Text(resin))
}
