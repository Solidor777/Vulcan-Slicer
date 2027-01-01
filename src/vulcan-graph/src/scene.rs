// SPDX-License-Identifier: AGPL-3.0-only
//! The records that make up a scene, and the links between them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::DVec3;

use crate::copies::{own_place, set_of, still_place};
use crate::step::{Carries, InputFrom, StepType, StepTypes};
use crate::{
    Catalog, CatalogError, Document, EditError, Editor, ItemKind, KindId, KindSchema, Message,
    Object, ObjectId, ParamDef, ParamName, ParamSchema, ParamType, ParamValues, Transaction, Unit,
    Value,
};

#[cfg(test)]
mod tests;

/// The kind of a model on a plate.
pub const MODEL: &str = "scene.model";
/// The kind of a group of models and groups.
pub const GROUP: &str = "scene.group";
/// The kind of a build plate.
pub const PLATE: &str = "scene.plate";
/// The kind of a named run of folded steps.
pub const FOLD: &str = "graph.fold";
/// The kind of the step that brings in a mesh.
pub const IMPORT: &str = "step.import";
/// The kind of the step that moves, turns and scales.
pub const PLACE: &str = "step.place";

/// The kind of the step that cuts a plate into layers.
pub const SLICE: &str = "step.slice";
/// The kind of the step that puts supports under a model by a list of rules.
pub const SUPPORTS: &str = "step.supports";
/// The kind of the step that changes supports by hand.
pub const EDIT_SUPPORTS: &str = "step.edit_supports";
/// The kind of the step that makes a model hollow.
pub const HOLLOW: &str = "step.hollow";
/// The kind of the step that drills drain holes.
pub const HOLES: &str = "step.holes";
/// The kind of the step that fills hollows of a model.
pub const FILL: &str = "step.fill";
/// The kind of the step that joins, subtracts or intersects another model.
pub const BOOLEAN: &str = "step.boolean";
/// The kind of the step that cuts a model at a plane.
pub const CUT: &str = "step.cut";
/// The kind of the step that takes the spare pieces as the model.
pub const OTHER_PIECE: &str = "step.other_piece";
/// The kind of the step that closes a broken mesh.
pub const REPAIR: &str = "step.repair";
/// The kind of the step that gives a model a skin.
pub const SKIN: &str = "step.skin";

/// How far, in millimetres, supports that hand edits alone add raise a model: the default lift of
/// a Supports step.
pub const HAND_LIFT_MM: f64 = 5.0;

/// The kinds of step that change the shape of a model, which all go before the supports.
const SHAPE_KINDS: [&str; 8] = [HOLLOW, HOLES, FILL, BOOLEAN, CUT, OTHER_PIECE, REPAIR, SKIN];

/// The English text of each message of this module, by key. `{name}` stands for an argument.
pub const TEXTS: [(&str, &str); 7] = [
    (
        IMPORT_FIRST,
        "Import must stay first: it has nothing before it.",
    ),
    (LOOP, "This link would form a loop."),
    (CARRIES, "{from} makes {made}, but {to} needs {needed}."),
    (SLICE_STAYS, "A plate needs its Slice step."),
    (
        SHAPE_FIRST,
        "Steps that change the shape go before the supports.",
    ),
    (
        PIECE_STAYS,
        "Other piece stays right behind the steps the two models share.",
    ),
    (
        OTHER_HALF,
        "The other half takes its shape from this one, so no step can move into or out of the \
         steps they share.",
    ),
];

const IMPORT_FIRST: &str = "graph.import_first";
const LOOP: &str = "graph.loop";
const CARRIES: &str = "graph.carries";
const SLICE_STAYS: &str = "graph.slice_stays";
const SHAPE_FIRST: &str = "graph.shape_first";
const PIECE_STAYS: &str = "graph.piece_stays";
const OTHER_HALF: &str = "graph.other_half";

/// The most characters of the text of a profile file that a plate holds.
const PROFILE_CHARS: usize = 1 << 20;

/// The most characters of the key of an issue that a plate holds.
const KEY_CHARS: usize = 100;

pub(crate) use crate::built_in_name as param;

/// A kind id written in this crate.
pub(crate) fn kind(text: &str) -> KindId {
    KindId::parse(text).expect("a built-in kind id is valid")
}

fn refusal(key: &str) -> Message {
    Message::parse(key).expect("a built-in message key is valid")
}

pub(crate) fn def(
    name: &str,
    label: &str,
    ty: ParamType,
    default: Option<Value>,
    help: &str,
) -> ParamDef {
    ParamDef {
        name: param(name),
        label: label.to_owned(),
        ty,
        default,
        help: help.to_owned(),
    }
}

pub(crate) fn text_def(name: &str, label: &str, max_chars: usize, help: &str) -> ParamDef {
    let ty = ParamType::Text {
        multiline: false,
        max_chars,
    };
    def(name, label, ty, Some(Value::Text(String::new())), help)
}

pub(crate) fn numbers_def(name: &str, label: &str, max_len: usize, help: &str) -> ParamDef {
    let ty = ParamType::List {
        item: Box::new(ParamType::Number {
            unit: Unit::Dimensionless,
            min: f64::MIN,
            max: f64::MAX,
        }),
        min_len: 0,
        max_len,
    };
    def(name, label, ty, Some(Value::List(Vec::new())), help)
}

pub(crate) fn colour_def() -> ParamDef {
    text_def("colour", "Colour", 7, "As #rrggbb; empty for none.")
}

pub(crate) fn node_def() -> ParamDef {
    numbers_def(
        "node",
        "Node position",
        2,
        "Where the node sits in the graph; empty for automatic.",
    )
}

/// An optional link to a record of one of `kinds`; any kind when empty.
pub(crate) fn link_def(name: &str, label: &str, kinds: &[&str], help: &str) -> ParamDef {
    let ty = ParamType::Ref {
        kinds: kinds.iter().map(|text| kind(text)).collect(),
        optional: true,
    };
    def(name, label, ty, Some(Value::Ref(None)), help)
}

/// The setting of a model that holds where it is attached to its parent.
fn attach_def() -> ParamDef {
    let spot = |name: &str, label: &str, help: &str| def(name, label, ParamType::Spot, None, help);
    let number = |name: &str, label: &str, unit, min, max, zero, help: &str| {
        let ty = ParamType::Number { unit, min, max };
        def(name, label, ty, Some(zero), help)
    };
    let params = vec![
        spot("here", "Place here", "The place on this model."),
        spot("there", "Place on parent", "The place on the parent."),
        number(
            "turn",
            "Rotate",
            Unit::Radian,
            f64::MIN,
            f64::MAX,
            Value::rad(0.0),
            "The rotation about the line through the two places.",
        ),
        number(
            "distance",
            "Distance",
            Unit::Millimetre,
            -100.0,
            100.0,
            Value::mm(0.0),
            "The gap between the two places.",
        ),
    ];
    let point = ItemKind {
        id: param("point"),
        label: "Point".to_owned(),
        params: ParamSchema::new(params).expect("the attachment schema is valid"),
    };
    let ty = ParamType::Items {
        kinds: vec![point],
        max_len: 1,
    };
    let help = "Where the model is held on its parent; empty for not attached.";
    def("attach", "Attach", ty, Some(Value::Items(Vec::new())), help)
}

/// Adds the model, group, plate and fold kinds.
pub fn add_scene_kinds(catalog: &mut Catalog) -> Result<(), CatalogError> {
    let name = || text_def("name", "Name", 255, "What it is called.");
    let required = |name: &str, label: &str, kinds: &[&str], help: &str| {
        let ty = ParamType::Ref {
            kinds: kinds.iter().map(|text| kind(text)).collect(),
            optional: false,
        };
        def(name, label, ty, None, help)
    };
    let point = |name: &str, label: &str, value: DVec3, help: &str| {
        def(
            name,
            label,
            ParamType::Point3,
            Some(Value::Point3(value)),
            help,
        )
    };
    let node_params = || {
        vec![
            name(),
            colour_def(),
            def(
                "visible",
                "Visible",
                ParamType::Bool,
                Some(Value::Bool(true)),
                "Whether it is drawn.",
            ),
            link_def(
                "parent",
                "Parent",
                &[MODEL, GROUP],
                "The model or group it moves with.",
            ),
            numbers_def(
                "offset",
                "Offset to parent",
                12,
                "A matrix by columns; empty for none.",
            ),
            required("plate", "Plate", &[PLATE], "The plate it stands on."),
            node_def(),
        ]
    };

    let mut model = node_params();
    // Any kind: the last step may be of a kind this program does not know.
    model.push(required("last", "Last step", &[], "The end of its steps."));
    model.push(link_def(
        "copy_of",
        "Copy of",
        &[MODEL],
        "The first model of its set of copies; empty for that one.",
    ));
    model.push(attach_def());
    let seconds = ParamType::Number {
        unit: Unit::Second,
        min: 0.0,
        max: 600.0,
    };
    model.push(def(
        "exposure",
        "Exposure",
        seconds,
        Some(Value::Number {
            value: 0.0,
            unit: Unit::Second,
        }),
        "How long this model is lit in each normal layer. Empty: the time of the resin.",
    ));

    let mut group = node_params();
    group.extend([
        point("move", "Move", DVec3::ZERO, "How far the group is moved."),
        def(
            "turn",
            "Rotate",
            ParamType::Rotation,
            Some(Value::Rotation(DVec3::ZERO)),
            "Rotates about X, then Y, then Z.",
        ),
        def(
            "scale",
            "Scale",
            ParamType::Number {
                unit: Unit::Dimensionless,
                min: 0.0001,
                max: 10000.0,
            },
            Some(Value::number(1.0)),
            "One number that resizes the group the same in every direction.",
        ),
        point(
            "pivot",
            "Pivot",
            DVec3::ZERO,
            "The point that stays still when you turn or resize.",
        ),
    ]);

    let profile = |name: &str, label: &str, help: &str| {
        let ty = ParamType::Text {
            multiline: true,
            max_chars: PROFILE_CHARS,
        };
        def(name, label, ty, Some(Value::Text(String::new())), help)
    };
    let plate = vec![
        name(),
        point(
            "size",
            "Size",
            DVec3::new(200.0, 200.0, 200.0),
            "Width, depth and height of the build volume.",
        ),
        link_def("last", "Last step", &[], "The end of its steps."),
        profile(
            "machine",
            "Printer",
            "The text of the printer's profile file.",
        ),
        profile(
            "resin",
            "Resin",
            "The text of the resin's profile file as picked; empty when none is.",
        ),
        def(
            "hidden",
            "Hidden issues",
            ParamType::List {
                item: Box::new(ParamType::Text {
                    multiline: false,
                    max_chars: KEY_CHARS,
                }),
                min_len: 0,
                max_len: usize::MAX,
            },
            Some(Value::List(Vec::new())),
            "The keys of the issues that are hidden.",
        ),
    ];

    for (id, label, params) in [
        (MODEL, "Model", model),
        (GROUP, "Group", group),
        (PLATE, "Plate", plate),
        (FOLD, "Fold", vec![name(), colour_def()]),
    ] {
        catalog.add_kind(KindSchema {
            id: kind(id),
            label: label.to_owned(),
            params: ParamSchema::new(params).expect("the scene schemas are valid"),
        })?;
    }
    Ok(())
}

/// A new document with one plate. `catalog` holds the scene kinds.
pub fn new_document(catalog: &Catalog) -> Document {
    made_document(catalog, |edit| {
        edit.insert(&kind(PLATE), plate_values(ParamValues::new()))?;
        Ok(())
    })
}

/// A new document as [`new_document`] makes it, whose plate has the settings `plate` and one step
/// of the kind `step` with `settings` on it. `catalog` holds the scene kinds and `step`.
pub fn new_document_with(
    catalog: &Catalog,
    plate: ParamValues,
    step: &KindId,
    settings: ParamValues,
) -> Document {
    made_document(catalog, |edit| {
        let step = edit.insert(step, settings)?;
        let mut values = plate_values(plate);
        values.insert(param("last"), Value::Ref(Some(step)));
        edit.insert(&kind(PLATE), values)?;
        Ok(())
    })
}

/// The settings `given` of a new plate, with its name unless they hold one.
fn plate_values(mut given: ParamValues) -> ParamValues {
    given
        .entry(param("name"))
        .or_insert_with(|| Value::Text("Plate".to_owned()));
    given
}

/// The document that `fill` makes of an empty one.
fn made_document(
    catalog: &Catalog,
    fill: impl FnOnce(&mut Transaction<'_>) -> Result<(), EditError>,
) -> Document {
    let mut editor = Editor::new(Arc::new(catalog.clone()));
    editor
        .edit(&refusal("graph.new_plate"), None, fill)
        .expect("the catalog holds the kinds of a new document");
    editor.document().clone()
}

/// The record a reference setting of `id` points to.
pub(crate) fn target(document: &Document, id: ObjectId, name: &ParamName) -> Option<ObjectId> {
    match document.object(id)?.value(name)? {
        Value::Ref(target) => *target,
        _ => None,
    }
}

/// The steps of a model or a plate, first to last, along the first input.
pub fn steps_of(document: &Document, model: ObjectId) -> Vec<ObjectId> {
    let input = param("input");
    let last = target(document, model, &param("last"));
    let mut steps: Vec<ObjectId> =
        std::iter::successors(last, |&step| target(document, step, &input)).collect();
    steps.reverse();
    steps
}

/// The `version` each of `step` and the steps it takes bodies from is to record, so that their
/// results are those of the versions of their types that `catalog` names.
pub fn current_versions(
    document: &Document,
    catalog: &Catalog,
    step: ObjectId,
) -> Vec<(ObjectId, Value)> {
    let version = param("version");
    let mut found = BTreeMap::new();
    let mut left = vec![step];
    while let Some(id) = left.pop() {
        let Some(object) = document.object(id) else {
            continue;
        };
        // Only steps have a version, so links to anything else end here.
        let current = catalog
            .kind(object.kind())
            .and_then(|kind| kind.params.get(&version))
            .and_then(|def| def.default.clone());
        let Some(current) = current else {
            continue;
        };
        if found.insert(id, current).is_none() {
            left.extend(object.values().values().filter_map(|value| match value {
                // A model that a step reads counts with the steps whose result is read.
                Value::Ref(Some(model)) if is_kind(document, *model, MODEL) => {
                    read_end(document, id, *model)
                }
                Value::Ref(target) => *target,
                _ => None,
            }));
        }
    }
    found.into_iter().collect()
}

/// Whether `step` is one that stands a model on supports: a Supports step, or an Edit supports step
/// that adds one by hand, which it does also where no Supports step is on.
pub fn stands_on_supports(document: &Document, step: ObjectId) -> bool {
    let Some(object) = document.object(step) else {
        return false;
    };
    let adds = || match object.value(&param("edits")) {
        Some(Value::Items(edits)) => edits
            .iter()
            .any(|edit| edit.on && edit.kind.as_str() == "add"),
        _ => false,
    };
    *object.kind() == kind(SUPPORTS) || (*object.kind() == kind(EDIT_SUPPORTS) && adds())
}

/// Whether a step that is on and stands `model` on supports comes before `step` in its chain.
pub fn follows_supports(document: &Document, model: ObjectId, step: ObjectId) -> bool {
    steps_of(document, model)
        .into_iter()
        .take_while(|&earlier| earlier != step)
        .any(|earlier| {
            stands_on_supports(document, earlier)
                && document
                    .object(earlier)
                    .and_then(|object| object.value(&param("on")))
                    != Some(&Value::Bool(false))
        })
}

/// The last step of `model` before the first one that stands it on supports or edits supports;
/// without such a step, its last step. `None` when there is no such step.
pub fn shape_end(document: &Document, model: ObjectId) -> Option<ObjectId> {
    steps_of(document, model)
        .into_iter()
        .take_while(|&step| !is_support_step(document, step))
        .last()
}

/// The step of `model` whose result `step`, a step that reads that model, takes: its
/// [`shape_end`]. A Boolean that subtracts takes the shape as it is before the Hollow and Drain
/// holes steps at the end of it, so that the whole room the model takes is cut and its drain holes
/// leave nothing standing. A Fill hollow step that comes after one of those Hollow steps is passed
/// over with them, whichever hollow it fills. Steps that are off and Places between them do not end
/// the way back.
pub fn read_end(document: &Document, step: ObjectId, model: ObjectId) -> Option<ObjectId> {
    let end = shape_end(document, model)?;
    let subtracts = is_kind(document, step, BOOLEAN)
        && !matches!(
            document.object(step).and_then(|step| step.value(&param("do"))),
            Some(Value::Choice(operation)) if operation == "join" || operation == "intersect"
        );
    if !subtracts {
        return Some(end);
    }
    // Whether a Hollow step was passed over since the last step that stays.
    let mut hollowed = false;
    let mut last = None;
    let steps = steps_of(document, model);
    for &id in steps.iter().take_while(|&&id| id != end).chain([&end]) {
        let off = document
            .object(id)
            .is_some_and(|step| step.value(&param("on")) == Some(&Value::Bool(false)));
        let hollow = !off && is_kind(document, id, HOLLOW);
        hollowed |= hollow;
        let passed = off
            || hollow
            || is_kind(document, id, HOLES)
            || is_kind(document, id, PLACE)
            || (hollowed && is_kind(document, id, FILL));
        if !passed {
            (last, hollowed) = (Some(id), false);
        }
    }
    last.or(Some(end))
}

fn is_kind(document: &Document, id: ObjectId, name: &str) -> bool {
    document
        .object(id)
        .is_some_and(|object| *object.kind() == kind(name))
}

/// Whether `step` stands a model on supports or edits supports.
fn is_support_step(document: &Document, step: ObjectId) -> bool {
    is_kind(document, step, EDIT_SUPPORTS) || stands_on_supports(document, step)
}

fn changes_shape(kind_id: &KindId) -> bool {
    SHAPE_KINDS.iter().any(|&name| *kind_id == kind(name))
}

/// How far, in millimetres, the supports of `model` raise it. The first step that is on and stands
/// it on supports sets it; the frames of a model leave it out.
pub fn lift_mm(document: &Document, model: ObjectId) -> f64 {
    let lifting = steps_of(document, model).into_iter().find_map(|step| {
        let object = document.object(step)?;
        let off = object.value(&param("on")) == Some(&Value::Bool(false));
        (!off && stands_on_supports(document, step)).then_some(object)
    });
    let Some(object) = lifting else {
        return 0.0;
    };
    if *object.kind() != kind(SUPPORTS) {
        return HAND_LIFT_MM;
    }
    match object.value(&param("lift")) {
        Some(Value::Number { value, .. }) => *value,
        _ => 0.0,
    }
}

/// The models whose Other piece takes from `step`.
pub fn other_models(document: &Document, step: ObjectId) -> Vec<ObjectId> {
    let takes = |&id: &ObjectId| {
        is_kind(document, id, OTHER_PIECE) && target(document, id, &param("input")) == Some(step)
    };
    document
        .objects_of_kind(&kind(MODEL))
        .map(|model| model.id())
        .filter(|&model| steps_of(document, model).iter().any(takes))
        .collect()
}

/// A new model called `name` that takes the spare pieces of `step`, a step of `model`: it shares
/// the steps of `model` up to `step`, then has an Other piece, copies of the Places that `model`
/// has behind `step`, so that it has that one's place, turn and size, and its own Place, which
/// moves it by `shift`, in millimetres. Its colour, parent, offset and plate are those of `model`.
pub fn split_off(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    step: ObjectId,
    name: &str,
    shift: DVec3,
) -> Result<ObjectId, EditError> {
    let object = edit.document().object(model);
    let original = object.ok_or(EditError::UnknownObject(model))?.values();
    let mut values: ParamValues = ["colour", "parent", "offset", "plate"]
        .into_iter()
        .filter_map(|id| {
            let value = original.get(&param(id))?;
            Some((param(id), value.clone()))
        })
        .collect();
    let mut place = still_place(edit.document(), model);
    let input = ParamValues::from([(param("input"), Value::Ref(Some(step)))]);
    let piece = edit.insert(&kind(OTHER_PIECE), input)?;
    let later: Vec<ObjectId> = steps_of(edit.document(), model)
        .into_iter()
        .skip_while(|&id| id != step)
        .skip(1)
        .filter(|&id| is_kind(edit.document(), id, PLACE))
        .collect();
    let mut last = piece;
    for original in later {
        let before = target(edit.document(), original, &param("input"));
        let copies = before.into_iter().map(|before| (before, last)).collect();
        last = copy_step(edit, original, &copies)?;
    }
    place.insert(param("input"), Value::Ref(Some(last)));
    place.insert(param("move"), Value::Point3(shift));
    let place = edit.insert(&kind(PLACE), place)?;
    values.insert(param("name"), Value::Text(name.to_owned()));
    values.insert(param("last"), Value::Ref(Some(place)));
    edit.insert(&kind(MODEL), values)
}

/// The models that the model inputs of `step` name.
fn read_models(document: &Document, types: &StepTypes, step: ObjectId) -> Vec<ObjectId> {
    let Some(object) = document.object(step) else {
        return Vec::new();
    };
    let Some(step_type) = types.get(object.kind()) else {
        return Vec::new();
    };
    step_type
        .inputs()
        .iter()
        .filter(|input| input.from == InputFrom::Model)
        .filter_map(|input| target(document, step, &input.name))
        .filter(|&model| {
            document
                .object(model)
                .is_some_and(|object| *object.kind() == kind(MODEL))
        })
        .collect()
}

/// The models that a Boolean that is on, in a model that exists, names.
pub fn tools(document: &Document, types: &StepTypes) -> BTreeSet<ObjectId> {
    let on = |step: &ObjectId| {
        document.object(*step).is_some_and(|object| {
            *object.kind() == kind(BOOLEAN)
                && object.value(&param("on")) != Some(&Value::Bool(false))
        })
    };
    document
        .objects_of_kind(&kind(MODEL))
        .flat_map(|model| steps_of(document, model.id()))
        .filter(on)
        .flat_map(|step| read_models(document, types, step))
        .collect()
}

/// Refuses a step of `model` that would read `other` when `other` is `model`, or reads it directly
/// or through others. A linked copy of `model` counts as `model`, since they share their steps.
pub fn check_reads(
    document: &Document,
    types: &StepTypes,
    model: ObjectId,
    other: ObjectId,
) -> Result<(), Message> {
    let reads = |step| read_models(document, types, step);
    check_reads_through(document, model, other, reads)
}

/// [`check_reads`], with `reads` giving the models a step reads.
fn check_reads_through(
    document: &Document,
    model: ObjectId,
    other: ObjectId,
    reads: impl Fn(ObjectId) -> Vec<ObjectId>,
) -> Result<(), Message> {
    let own = set_of(document, model);
    let mut waiting = vec![other];
    let mut seen = BTreeSet::new();
    while let Some(id) = waiting.pop() {
        if own.contains(&id) {
            return Err(refusal(LOOP));
        }
        if !seen.insert(id) {
            continue;
        }
        let end = shape_end(document, id);
        let steps = steps_of(document, id);
        let read = steps
            .iter()
            .take_while(|&&step| Some(step) != end)
            .chain(end.iter());
        waiting.extend(read.flat_map(|&step| reads(step)));
    }
    Ok(())
}

/// The models and groups directly under `parent`; with `None`, those without a parent.
pub fn members(document: &Document, parent: Option<ObjectId>) -> Vec<ObjectId> {
    let (model, group, name) = (kind(MODEL), kind(GROUP), param("parent"));
    document
        .objects()
        .filter(|object| *object.kind() == model || *object.kind() == group)
        .map(|object| object.id())
        .filter(|&id| target(document, id, &name) == parent)
        .collect()
}

/// Takes `step` out of every chain: what referred to it refers to the step before it.
fn detach(edit: &mut Transaction<'_>, step: ObjectId) -> Result<(), EditError> {
    let before = target(edit.document(), step, &param("input"));
    let links: Vec<(ObjectId, ParamName)> = edit
        .document()
        .objects()
        .flat_map(|object| {
            object
                .values()
                .iter()
                .filter(|(_, value)| **value == Value::Ref(Some(step)))
                .map(|(name, _)| (object.id(), name.clone()))
        })
        .collect();
    for (id, name) in links {
        edit.set(id, &name, Value::Ref(before))?;
    }
    Ok(())
}

/// Adds a copy of the step `original` that takes its input from the copy of its input, when
/// `copies` holds one.
pub(crate) fn copy_step(
    edit: &mut Transaction<'_>,
    original: ObjectId,
    copies: &BTreeMap<ObjectId, ObjectId>,
) -> Result<ObjectId, EditError> {
    let object = edit.document().object(original);
    let object = object.ok_or(EditError::UnknownObject(original))?;
    let (step_kind, mut values) = (object.kind().clone(), object.values().clone());
    values.insert(param("node"), Value::List(Vec::new()));
    if let Some(Value::Ref(Some(before))) = values.get_mut(&param("input"))
        && let Some(&copy) = copies.get(before)
    {
        *before = copy;
    }
    edit.insert(&step_kind, values)
}

/// The models of the set of `model`, and those an Other piece joins to one of them, from either
/// side, directly or through others.
fn joined_models(document: &Document, model: ObjectId) -> BTreeSet<ObjectId> {
    let input = param("input");
    let mut waiting = set_of(document, model);
    let mut joined = BTreeSet::new();
    while let Some(id) = waiting.pop() {
        if !joined.insert(id) {
            continue;
        }
        for step in steps_of(document, id) {
            waiting.extend(other_models(document, step));
            let source = target(document, step, &input);
            if let Some(source) = source
                && is_kind(document, step, OTHER_PIECE)
            {
                waiting.extend(
                    document
                        .objects_of_kind(&kind(MODEL))
                        .map(|model| model.id())
                        .filter(|&model| steps_of(document, model).contains(&source)),
                );
            }
        }
    }
    joined
}

/// Before `step` moves to behind `after` in the chain of `model`, gives the other models their own
/// copy of each step they share with it whose input the move changes, and of every shared step
/// that follows, so that their chains stay as they are. The models of the set of `model` and those
/// that an Other piece joins to it are not among the others: they change with it.
fn keep_other_chains(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    step: ObjectId,
    after: Option<ObjectId>,
) -> Result<(), EditError> {
    let document = edit.document();
    let old = steps_of(document, model);
    let mut new: Vec<ObjectId> = old.iter().copied().filter(|&id| id != step).collect();
    let index = match after {
        None => Some(0),
        Some(after) => new.iter().position(|&id| id == after).map(|at| at + 1),
    };
    // A step that is new to the model is not moved; an `after` outside the chain is refused later.
    let (true, Some(index)) = (old.contains(&step), index) else {
        return Ok(());
    };
    new.insert(index, step);
    let Some(first) = old.iter().zip(&new).position(|(old, new)| old != new) else {
        return Ok(());
    };
    let joined = joined_models(document, model);
    let others: Vec<(ObjectId, Vec<ObjectId>)> = document
        .objects()
        .filter(|object| *object.kind() == kind(MODEL) && !joined.contains(&object.id()))
        .map(|object| (object.id(), steps_of(document, object.id())))
        .collect();
    let input = param("input");
    let mut copies = BTreeMap::new();
    for &original in &old[first..] {
        if !others.iter().any(|(_, chain)| chain.contains(&original)) {
            continue;
        }
        let copy = copy_step(edit, original, &copies)?;
        copies.insert(original, copy);
    }
    for (other, chain) in others {
        let links = chain
            .iter()
            .filter(|id| !old.contains(id))
            .map(|&id| (id, input.clone()))
            .chain([(other, param("last"))]);
        for (id, name) in links {
            let copy = target(edit.document(), id, &name).and_then(|at| copies.get(&at));
            if let Some(&copy) = copy {
                edit.set(id, &name, Value::Ref(Some(copy)))?;
            }
        }
    }
    Ok(())
}

/// Puts `step` into the steps of the model or plate `model`, after `after` or first. A step that
/// is already linked is taken from its old place, so this also moves a step.
///
/// The own Place of a model (see [`own_place`]) stays last: it does not move, a step put after it
/// goes before it, and a step put before it goes before the own Place of every copy.
///
/// An Other piece stays on the step it takes from: a step put between the two in the chain of
/// `model` goes behind the Other piece, and an Other piece that takes from `step` follows it.
///
/// A step whose `mark` is 0 gets its own id as its mark.
pub fn insert_step(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    step: ObjectId,
    mut after: Option<ObjectId>,
) -> Result<(), EditError> {
    let document = edit.document();
    let own = own_place(document, model);
    let own_places: Vec<ObjectId> = set_of(document, model)
        .into_iter()
        .filter_map(|member| own_place(document, member))
        .collect();
    if let Some(own) = own {
        if step == own {
            return Ok(());
        }
        if after == Some(own) {
            let chain = steps_of(document, model);
            after = chain.into_iter().rfind(|&id| id != own && id != step);
        }
    }
    let input = param("input");
    if let Some(before) = after {
        let document = edit.document();
        let chain = steps_of(document, model);
        let next = chain
            .iter()
            .filter(|&&id| id != step)
            .skip_while(|&&id| id != before)
            .nth(1);
        if let Some(&next) = next
            && is_kind(document, next, OTHER_PIECE)
            && target(document, next, &input) == Some(before)
        {
            after = Some(next);
        }
    }
    let pieces: Vec<ObjectId> = edit
        .document()
        .objects_of_kind(&kind(OTHER_PIECE))
        .map(|piece| piece.id())
        .filter(|&piece| target(edit.document(), piece, &input) == Some(step))
        .collect();
    keep_other_chains(edit, model, step, after)?;
    detach(edit, step)?;
    let chain = steps_of(edit.document(), model);
    let index = match after {
        None => 0,
        Some(after) => {
            let found = chain.iter().position(|&id| id == after);
            found.ok_or(EditError::UnknownObject(after))? + 1
        }
    };
    let has_input = edit
        .document()
        .object(step)
        .is_some_and(|object| object.value(&input).is_some());
    if after.is_some() || has_input {
        edit.set(step, &input, Value::Ref(after))?;
    }
    match chain.get(index) {
        Some(&next) if own == Some(next) => {
            for place in own_places {
                edit.set(place, &input, Value::Ref(Some(step)))?;
            }
        }
        Some(&next) => edit.set(next, &input, Value::Ref(Some(step)))?,
        None => edit.set(model, &param("last"), Value::Ref(Some(step)))?,
    }
    for piece in pieces {
        edit.set(piece, &input, Value::Ref(Some(step)))?;
    }
    let mark = param("mark");
    let object = edit.document().object(step);
    if object.and_then(|object| object.value(&mark)) == Some(&Value::Int(0)) {
        // Ids count up from 1, so one never leaves the range of a whole number.
        edit.set(step, &mark, Value::Int(step.raw().cast_signed()))?;
    }
    Ok(())
}

/// Keeps the folds of `model` in one piece after `step` got a new place in its chain: between two
/// steps of one fold it joins that fold, and away from the other steps of its own it leaves it.
pub fn fit_fold(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    step: ObjectId,
) -> Result<(), EditError> {
    let name = param("fold");
    let document = edit.document();
    let chain = steps_of(document, model);
    let Some(at) = chain.iter().position(|&id| id == step) else {
        return Ok(());
    };
    let fold_at = |at: usize| chain.get(at).and_then(|&id| target(document, id, &name));
    let before = at.checked_sub(1).and_then(fold_at);
    let after = fold_at(at + 1);
    let own = fold_at(at);
    let fold = if before.is_some() && before == after {
        before
    } else if own.is_some()
        && own != before
        && own != after
        && (0..chain.len()).any(|other| other != at && fold_at(other) == own)
    {
        None
    } else {
        own
    };
    if fold == own {
        return Ok(());
    }
    edit.set(step, &name, Value::Ref(fold))
}

/// Takes out of its fold every step of `model` that stands apart from the fold's first run of
/// steps, so that each fold is in one piece after several steps changed places.
pub fn part_folds(edit: &mut Transaction<'_>, model: ObjectId) -> Result<(), EditError> {
    let name = param("fold");
    let mut begun = BTreeSet::new();
    let mut last = None;
    for step in steps_of(edit.document(), model) {
        let fold = target(edit.document(), step, &name);
        if fold != last && fold.is_some_and(|fold| !begun.insert(fold)) {
            edit.set(step, &name, Value::Ref(None))?;
            last = None;
        } else {
            last = fold;
        }
    }
    Ok(())
}

/// Deletes every fold that no step is in.
pub fn remove_empty_folds(edit: &mut Transaction<'_>) -> Result<(), EditError> {
    let name = param("fold");
    let document = edit.document();
    let used: Vec<ObjectId> = document
        .objects()
        .filter_map(|object| target(document, object.id(), &name))
        .collect();
    let empty: Vec<ObjectId> = document
        .objects_of_kind(&kind(FOLD))
        .map(|fold| fold.id())
        .filter(|fold| !used.contains(fold))
        .collect();
    for fold in empty {
        edit.remove(fold)?;
    }
    Ok(())
}

/// Whether `step` may be deleted.
pub fn check_remove_step(document: &Document, step: ObjectId) -> Result<(), Message> {
    let slices = document
        .object(step)
        .is_some_and(|object| *object.kind() == kind(SLICE));
    if slices && on_plate(document, step) {
        return Err(refusal(SLICE_STAYS));
    }
    Ok(())
}

/// Whether `step` is one of the steps of a plate.
fn on_plate(document: &Document, step: ObjectId) -> bool {
    document
        .objects_of_kind(&kind(PLATE))
        .any(|plate| steps_of(document, plate.id()).contains(&step))
}

/// Deletes `step` and joins its neighbours, in every model or plate that uses it.
pub fn remove_step(edit: &mut Transaction<'_>, step: ObjectId) -> Result<(), EditError> {
    detach(edit, step)?;
    edit.remove(step)?;
    Ok(())
}

/// Whether `step` may move to the place after `after`, or to the start.
pub fn check_move_step(
    document: &Document,
    catalog: &Catalog,
    step: ObjectId,
    after: Option<ObjectId>,
) -> Result<(), Message> {
    if after == Some(step) {
        return Err(refusal(LOOP));
    }
    let takes_input = document
        .object(step)
        .and_then(|object| catalog.kind(object.kind()))
        .is_none_or(|schema| schema.params.get(&param("input")).is_some());
    // A step with no input can only be first, and nothing else can stand before it. The first step
    // of a plate has an input that stays empty.
    if takes_input != after.is_some() && !(takes_input && on_plate(document, step)) {
        return Err(refusal(IMPORT_FIRST));
    }
    let Some(object) = document.object(step) else {
        return Ok(());
    };
    let supports = is_support_step(document, step);
    check_order(document, object.kind(), supports, after, Some(step))?;
    if *object.kind() == kind(OTHER_PIECE) && target(document, step, &param("input")) != after {
        return Err(refusal(PIECE_STAYS));
    }
    check_move_halves(document, step, after)?;
    check_move_reads(document, step, after)
}

/// Refuses a move of `step` to behind `after` that changes which steps an Other piece takes its
/// shape from: the other model would lose a step, gain one, or end up feeding its own source.
fn check_move_halves(
    document: &Document,
    step: ObjectId,
    after: Option<ObjectId>,
) -> Result<(), Message> {
    let (models, input) = (kind(MODEL), param("input"));
    let sources = document
        .objects_of_kind(&models)
        .flat_map(|model| steps_of(document, model.id()))
        .filter(|&id| is_kind(document, id, OTHER_PIECE))
        .filter_map(|piece| target(document, piece, &input));
    for source in sources {
        let shared: BTreeSet<ObjectId> = upstream(document, source).collect();
        let kept = if step == source {
            // The Other piece follows its source, which keeps the same steps before it.
            let before = after
                .into_iter()
                .flat_map(|after| upstream(document, after));
            let others = |&id: &ObjectId| id != step;
            before
                .filter(others)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .eq(shared.iter().copied().filter(others))
        } else {
            // A step behind the source is not among those the other model has.
            let among = after.is_some_and(|after| after != source && shared.contains(&after));
            shared.contains(&step) == among
        };
        if !kept {
            return Err(refusal(OTHER_HALF));
        }
    }
    Ok(())
}

/// Whether a new step of the kind `new` may go behind `after`, or first. Ask before
/// [`insert_step`] puts a new step into a model.
pub fn check_add_step(
    document: &Document,
    new: &KindId,
    after: Option<ObjectId>,
) -> Result<(), Message> {
    let supports = *new == kind(SUPPORTS) || *new == kind(EDIT_SUPPORTS);
    check_order(document, new, supports, after, None)
}

/// Refuses a step that changes the shape behind a support step, and a support step in front of one
/// that changes the shape. The step is of the kind `placed` and goes behind `after`; `supports`
/// says whether it is a support step, and `moved` names it when it is in a model already.
fn check_order(
    document: &Document,
    placed: &KindId,
    supports: bool,
    after: Option<ObjectId>,
    moved: Option<ObjectId>,
) -> Result<(), Message> {
    let Some(after) = after else {
        return Ok(());
    };
    let others = |&id: &ObjectId| Some(id) != moved;
    let behind_supports = || {
        upstream(document, after)
            .filter(others)
            .any(|id| is_support_step(document, id))
    };
    // An Other piece that takes from `after` stays there, so the new step is not in front of it.
    let piece_of_after = |id: ObjectId| {
        is_kind(document, id, OTHER_PIECE) && target(document, id, &param("input")) == Some(after)
    };
    let before_shape = || {
        document.objects_of_kind(&kind(MODEL)).any(|model| {
            steps_of(document, model.id())
                .into_iter()
                .skip_while(|&id| id != after)
                .skip(1)
                .filter(others)
                .filter(|&id| !piece_of_after(id))
                .filter_map(|id| document.object(id))
                .any(|object| changes_shape(object.kind()))
        })
    };
    if (changes_shape(placed) && behind_supports()) || (supports && before_shape()) {
        return Err(refusal(SHAPE_FIRST));
    }
    Ok(())
}

/// `step` and the steps before it along the first input, last to first.
fn upstream(document: &Document, step: ObjectId) -> impl Iterator<Item = ObjectId> {
    let input = param("input");
    std::iter::successors(Some(step), move |&id| target(document, id, &input))
}

/// The models that the settings of `step` name, which only its model inputs can.
fn named_models(document: &Document, step: ObjectId) -> Vec<ObjectId> {
    let Some(object) = document.object(step) else {
        return Vec::new();
    };
    object
        .values()
        .values()
        .filter_map(|value| match value {
            Value::Ref(target) => *target,
            _ => None,
        })
        .filter(|&id| is_kind(document, id, MODEL))
        .collect()
}

/// Refuses to move `step` behind `after` when a model that gets it would then read itself.
fn check_move_reads(
    document: &Document,
    step: ObjectId,
    after: Option<ObjectId>,
) -> Result<(), Message> {
    let Some(after) = after else {
        return Ok(());
    };
    let check = |model, read: &[ObjectId]| {
        read.iter().try_for_each(|&other| {
            let reads = |step| named_models(document, step);
            check_reads_through(document, model, other, reads)
        })
    };
    let own = named_models(document, step);
    for model in document.objects_of_kind(&kind(MODEL)) {
        if steps_of(document, model.id()).contains(&after) {
            check(model.id(), &own)?;
        }
    }
    // The other halves of `step` follow it, with all that comes before its new place.
    let mut gained = own;
    gained.extend(upstream(document, after).flat_map(|id| named_models(document, id)));
    other_models(document, step)
        .into_iter()
        .try_for_each(|model| check(model, &gained))
}

/// Whether the result of step `from` may feed `input` of step `to`.
pub fn check_connect(
    document: &Document,
    types: &StepTypes,
    from: ObjectId,
    to: ObjectId,
    input: &ParamName,
) -> Result<(), Message> {
    let step_type = |id: ObjectId| {
        let object = document.object(id)?;
        Some((object, types.get(object.kind())?))
    };
    // What a step of an unknown type takes is not known, so its link is allowed.
    let taking = match step_type(to) {
        Some((object, ty)) => {
            let taken = ty.inputs().iter().find(|taken| taken.name == *input);
            let Some(taken) = taken else {
                return Err(refusal(IMPORT_FIRST));
            };
            if taken.from == InputFrom::Model {
                let models = kind(MODEL);
                let holders = document
                    .objects_of_kind(&models)
                    .map(|model| model.id())
                    .filter(|&model| steps_of(document, model).contains(&to));
                for model in holders {
                    check_reads(document, types, model, from)?;
                }
                return Ok(());
            }
            Some((object, ty, taken.carries))
        }
        None => None,
    };
    // A loop forms when `to` already feeds `from`, directly or through other steps.
    let mut waiting = vec![from];
    let mut seen = BTreeSet::new();
    while let Some(id) = waiting.pop() {
        if id == to {
            return Err(refusal(LOOP));
        }
        if !seen.insert(id) {
            continue;
        }
        if let Some(object) = document.object(id) {
            waiting.extend(object.values().values().filter_map(|value| match value {
                Value::Ref(target) => *target,
                _ => None,
            }));
        }
    }
    // What a step of an unknown kind makes is not known, so its link is allowed.
    if let Some((taker, taker_type, needed)) = taking
        && let Some((source, source_type)) = step_type(from)
        && source_type.makes() != needed
    {
        let title = |object: &Object, ty: &Arc<dyn StepType>| match object.value(&param("label")) {
            Some(Value::Text(label)) if !label.is_empty() => Value::Text(label.clone()),
            _ => Value::Text(ty.schema().label.clone()),
        };
        let what = |carries| {
            Value::Text(
                match carries {
                    Carries::Bodies => "bodies",
                    Carries::Plate => "a plate",
                    Carries::Layers => "layers",
                }
                .to_owned(),
            )
        };
        return Err(refusal(CARRIES)
            .with_arg(param("from"), title(source, source_type))
            .with_arg(param("made"), what(source_type.makes()))
            .with_arg(param("to"), title(taker, taker_type))
            .with_arg(param("needed"), what(needed)));
    }
    Ok(())
}

/// Whether `node` may move with `parent`.
pub fn check_parent(
    document: &Document,
    node: ObjectId,
    parent: Option<ObjectId>,
) -> Result<(), Message> {
    let name = param("parent");
    let mut ancestors = std::iter::successors(parent, |&id| target(document, id, &name));
    if ancestors.any(|id| id == node) {
        return Err(refusal(LOOP));
    }
    Ok(())
}
