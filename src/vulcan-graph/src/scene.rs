// SPDX-License-Identifier: AGPL-3.0-only
//! The records that make up a scene, and the links between them.

use std::collections::BTreeSet;
use std::sync::Arc;

use glam::DVec3;

use crate::{
    Catalog, CatalogError, Document, EditError, Editor, KindId, KindSchema, Message, ObjectId,
    ParamDef, ParamName, ParamSchema, ParamType, ParamValues, Transaction, Unit, Value,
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

/// The English text of each message of this module, by key. `{name}` stands for an argument.
pub const TEXTS: [(&str, &str); 2] = [
    (
        IMPORT_FIRST,
        "Import must stay first: it has nothing before it.",
    ),
    (LOOP, "This link would form a loop."),
];

const IMPORT_FIRST: &str = "graph.import_first";
const LOOP: &str = "graph.loop";

/// A parameter name written in this crate.
pub(crate) fn param(text: &str) -> ParamName {
    ParamName::new(text).expect("a built-in parameter name is valid")
}

/// A kind id written in this crate.
fn kind(text: &str) -> KindId {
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

    let mut group = node_params();
    group.extend([
        point("move", "Move", DVec3::ZERO, "How far the group is moved."),
        def(
            "turn",
            "Turn",
            ParamType::Rotation,
            Some(Value::Rotation(DVec3::ZERO)),
            "Turns about X, then Y, then Z.",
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
            "One factor for all directions.",
        ),
        point(
            "pivot",
            "Pivot",
            DVec3::ZERO,
            "The point that turning and scaling keep still.",
        ),
    ]);

    let plate = vec![
        name(),
        point(
            "size",
            "Size",
            DVec3::new(285.696, 214.272, 300.0),
            "Width, depth and height of the build space.",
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
    let mut editor = Editor::new(Arc::new(catalog.clone()));
    let values = ParamValues::from([(param("name"), Value::Text("Plate".to_owned()))]);
    editor
        .edit(&refusal("graph.new_plate"), None, |edit| {
            edit.insert(&kind(PLATE), values)
        })
        .expect("the catalog holds the plate kind");
    editor.document().clone()
}

/// The record a reference setting of `id` points to.
pub(crate) fn target(document: &Document, id: ObjectId, name: &ParamName) -> Option<ObjectId> {
    match document.object(id)?.value(name)? {
        Value::Ref(target) => *target,
        _ => None,
    }
}

/// The steps of a model, first to last, along the first input.
pub fn steps_of(document: &Document, model: ObjectId) -> Vec<ObjectId> {
    let input = param("input");
    let last = target(document, model, &param("last"));
    let mut steps: Vec<ObjectId> =
        std::iter::successors(last, |&step| target(document, step, &input)).collect();
    steps.reverse();
    steps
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

/// Puts `step` into the steps of `model`, after `after` or first. A step that is already linked
/// is taken from its old place, so this also moves a step.
pub fn insert_step(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    step: ObjectId,
    after: Option<ObjectId>,
) -> Result<(), EditError> {
    detach(edit, step)?;
    let input = param("input");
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
        Some(&next) => edit.set(next, &input, Value::Ref(Some(step))),
        None => edit.set(model, &param("last"), Value::Ref(Some(step))),
    }
}

/// Deletes `step` and joins its neighbours, in every model that uses it.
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
    // A step with no input can only be first, and nothing else can stand before it.
    if takes_input != after.is_some() {
        return Err(refusal(IMPORT_FIRST));
    }
    Ok(())
}

/// Whether the result of step `from` may feed `input` of step `to`.
pub fn check_connect(
    document: &Document,
    catalog: &Catalog,
    from: ObjectId,
    to: ObjectId,
    input: &ParamName,
) -> Result<(), Message> {
    let has_input = document
        .object(to)
        .and_then(|object| catalog.kind(object.kind()))
        .is_some_and(|schema| schema.params.get(input).is_some());
    if !has_input {
        return Err(refusal(IMPORT_FIRST));
    }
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
