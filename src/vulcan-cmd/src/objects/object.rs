// SPDX-License-Identifier: AGPL-3.0-only
//! Renaming, deleting, grouping, linking and showing models and groups.

use std::collections::BTreeSet;

use glam::{DAffine3, DMat3, DVec3};
use vulcan_graph::copies;
use vulcan_graph::frames::{keeps_upright, size_of, turn_angles, turn_matrix, turn_of};
use vulcan_graph::scene::{self, FOLD, GROUP, MODEL, PLACE, PLATE};
use vulcan_graph::step::{PlacementUse, Work};
use vulcan_graph::{
    Document, KindId, Message, ObjectId, ParamDef, ParamType, ParamValues, QualifiedName,
    Transaction, Value,
};
use vulcan_profile::{Kind, Profile};

use super::cutters::{Cutters, edit_keeping};
use super::place::{self, Transform};
use super::{arrange, copy, exposure_test, fill, lay};
use super::{
    attach, command_id, given_objects, given_ref, is_attached, is_kind, is_node, link, name,
    schema, setting,
};
use crate::steps::{self, GraphMod};
use crate::{
    CommandContext, CommandDef, CommandError, Key, KeyChord, MessageDef, Mod, Modifiers, Registrar,
    RegistryError, Selection, Session, Shapes,
};

pub(super) const NOTHING: &str = "object.nothing_chosen";
const NO_NAME: &str = "object.name_empty";
const BAD_COLOUR: &str = "object.colour_form";
pub(super) const UNEVEN_GROUP: &str = "object.group_uneven";
pub(super) const BAD_CENTRE: &str = "object.centre_form";
const BAD_PARENT: &str = "object.parent_form";
const NOT_SETTABLE: &str = "object.not_settable";
const PLATE_SIZE: &str = "object.plate_size";
const NO_GROUP: &str = "object.no_group";

const TEXTS: [(&str, &str); 27] = [
    (NOTHING, "Select a model or group first."),
    (NO_NAME, "A name needs at least one character."),
    (BAD_COLOUR, "A colour is written as #rrggbb."),
    (UNEVEN_GROUP, "A group can only be scaled evenly."),
    (BAD_CENTRE, "A centre is three numbers."),
    (BAD_PARENT, "Only a model or a group can be a parent."),
    (NOT_SETTABLE, "This setting cannot be set this way."),
    (PLATE_SIZE, "The plate takes its size from the printer."),
    (NO_GROUP, "Select a group first."),
    (lay::NO_DIRECTION, "A direction needs a length above zero."),
    (
        lay::HOLES_CHANGED,
        "The cutter moved along, so the holes of {models} changed.",
    ),
    (
        arrange::CHANGED,
        "A model changed while arranging, so nothing was moved.",
    ),
    (
        fill::CHANGED,
        "A model changed while filling, so no copy was added.",
    ),
    (fill::FULL, "The plate is full."),
    (fill::ADDED_ONE, "{count} copy added."),
    (fill::ADDED, "{count} copies added."),
    (
        exposure_test::FULL_ONE,
        "Only {count} copy fits on the plate.",
    ),
    (exposure_test::FULL, "Only {count} copies fit on the plate."),
    (
        exposure_test::TIMES,
        "This printer can use {count} times in a layer. Supports and other models count too.",
    ),
    (
        exposure_test::ONE_TIME,
        "This printer gives every part the same time. See Times per layer in the printer settings.",
    ),
    (
        exposure_test::ONLY_ONE_TIME,
        "This printer gives every part the same time.",
    ),
    (
        exposure_test::SAME,
        "This printer cannot tell {first} s from {second} s. Use a longer time step.",
    ),
    (
        exposure_test::DONE,
        "{count} copies from {first} s to {last} s. The print takes about {hours} h {minutes} min.",
    ),
    (
        exposure_test::DONE_MINUTES,
        "{count} copies from {first} s to {last} s. The print takes about {minutes} min.",
    ),
    (
        attach::ATTACHED,
        "This model is attached. Change its turn and distance, or detach it.",
    ),
    (attach::NOT_ATTACHED, "This model is not attached."),
    (
        attach::NOT_A_MODEL,
        "Only a model can be attached to another one.",
    ),
];

/// The refusal with the message `key`.
pub(super) fn refusal(key: &str) -> CommandError {
    let key = QualifiedName::parse(key).expect("a built-in message key is valid");
    CommandError::Failed(Message::new(key))
}

/// The models and groups a run acts on, each once: those it gave, or else the selected ones.
pub(super) fn chosen(
    context: &CommandContext<'_>,
    params: &ParamValues,
) -> Result<Vec<ObjectId>, CommandError> {
    let given = given_objects(params);
    let ids = if given.is_empty() {
        context.session().selection().ids()
    } else {
        given
    };
    let document = context.session().editor().document();
    let nodes = Selection::from_ids(ids.iter().copied().filter(|&id| is_node(document, id)));
    if nodes.is_empty() {
        return Err(refusal(NOTHING));
    }
    Ok(nodes.ids().to_vec())
}

/// `nodes` without those that already move with another of them.
pub(super) fn topmost(document: &Document, nodes: &[ObjectId]) -> Vec<ObjectId> {
    let chosen: BTreeSet<ObjectId> = nodes.iter().copied().collect();
    let mut top = nodes.to_vec();
    top.retain(|&node| {
        !std::iter::successors(link(document, node, "parent"), |&id| {
            link(document, id, "parent")
        })
        .any(|ancestor| chosen.contains(&ancestor))
    });
    top
}

/// A matrix as the numbers an `offset` holds.
fn offset_value(offset: DAffine3) -> Value {
    Value::List(offset.to_cols_array().map(Value::number).to_vec())
}

/// The offset that keeps a node starting at `start` in place under a parent passing `passed`.
pub(crate) fn kept_offset(passed: Option<DAffine3>, start: DAffine3) -> Value {
    offset_value(passed.map_or(start, |passed| passed.inverse() * start))
}

/// The offset with which a node that takes the parent of `node` starts where that one does without
/// being held on a place of it; none while `node` is not attached.
pub(crate) fn free_offset(
    shapes: &dyn Shapes,
    document: &Document,
    node: ObjectId,
) -> Option<Value> {
    is_attached(document, node).then(|| {
        let passed = link(document, node, "parent").map(|parent| shapes.passed_frame(parent));
        kept_offset(passed, shapes.start_frame(node))
    })
}

/// A node that gets a new parent and stays in place.
pub(super) struct Relink {
    node: ObjectId,
    parent: Option<ObjectId>,
    offset: Value,
    /// Whether the node is attached to its present parent, which a new one ends.
    attached: bool,
}

pub(super) fn relink(
    context: &CommandContext<'_>,
    node: ObjectId,
    parent: Option<ObjectId>,
) -> Relink {
    let shapes = context.shapes();
    let passed = parent.map(|parent| shapes.passed_frame(parent));
    Relink {
        node,
        parent,
        offset: kept_offset(passed, shapes.start_frame(node)),
        attached: is_attached(context.session().editor().document(), node),
    }
}

pub(super) fn apply_links(
    edit: &mut Transaction<'_>,
    links: &[Relink],
) -> Result<(), CommandError> {
    for relink in links {
        edit.set(relink.node, &name("parent"), Value::Ref(relink.parent))?;
        edit.set(relink.node, &name("offset"), relink.offset.clone())?;
        if relink.attached {
            attach::let_go(edit, relink.node)?;
        }
    }
    Ok(())
}

fn set_all(
    context: &mut CommandContext<'_>,
    nodes: &[ObjectId],
    setting: &str,
    value: &Value,
) -> Result<(), CommandError> {
    let document = context.session().editor().document();
    let meant = place::models_under(document, nodes).into_iter().collect();
    edit_keeping(context, &meant, |edit| {
        for &node in nodes {
            edit.set(node, &name(setting), value.clone())?;
        }
        Ok(())
    })
}

/// Renames the object the setting names, else the selected step, else the object selected last.
fn rename(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let given = given_ref(params, "object");
    if given.is_none() && context.session().selected_step().is_some() {
        return steps::rename(context, params);
    }
    let object = given
        .or_else(|| context.session().selection().primary())
        .ok_or_else(|| refusal(NOTHING))?;
    let text = &params[&name("name")];
    check_name(text)?;
    context.edit(|edit| Ok(edit.set(object, &name("name"), text.clone())?))
}

fn check_name(value: &Value) -> Result<(), CommandError> {
    match value {
        Value::Text(text) if !text.is_empty() => Ok(()),
        _ => Err(refusal(NO_NAME)),
    }
}

/// Refuses a value that is not the text of a profile of `kind`.
fn check_profile(value: &Value, kind: Kind) -> Result<(), CommandError> {
    match value {
        Value::Text(text) if Profile::from_text(text).is_ok_and(|profile| profile.kind == kind) => {
            Ok(())
        }
        _ => Err(refusal(NOT_SETTABLE)),
    }
}

pub(crate) fn check_colour(value: &Value) -> Result<(), CommandError> {
    let written_right = matches!(value, Value::Text(text) if text.is_empty()
    || text.strip_prefix('#').is_some_and(|digits| {
        digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
    }));
    if written_right {
        Ok(())
    } else {
        Err(refusal(BAD_COLOUR))
    }
}

/// Stores one setting of the given records, or else of the selected ones. References and the
/// offset to a parent follow from other commands and are refused.
fn set(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let given = given_objects(params);
    let ids = if given.is_empty() {
        context.session().selection().ids()
    } else {
        given
    };
    let editor = context.session().editor();
    let records: Vec<_> = ids
        .iter()
        .filter_map(|&id| editor.document().object(id))
        .filter(|object| {
            [MODEL, GROUP, PLATE, FOLD]
                .iter()
                .any(|kind| is_kind(object, kind))
        })
        .collect();
    if records.is_empty() {
        return Err(refusal(NOTHING));
    }
    let Some(Value::Text(setting)) = params.get(&name("name")) else {
        return Err(refusal(NOT_SETTABLE));
    };
    let settable = records.iter().all(|object| {
        editor.catalog().kind(object.kind()).is_some_and(|kind| {
            kind.params.defs().iter().any(|def| {
                def.name.as_str() == setting
                    && !matches!(def.ty, ParamType::Ref { .. })
                    && setting != "offset"
            })
        })
    });
    if !settable {
        return Err(refusal(NOT_SETTABLE));
    }
    let value = &params[&name("value")];
    match setting.as_str() {
        "name" => check_name(value)?,
        "colour" => check_colour(value)?,
        // Only a plate has a size.
        "size" => return Err(refusal(PLATE_SIZE)),
        "machine" => check_profile(value, Kind::Machine)?,
        "resin" => check_profile(value, Kind::Resin)?,
        _ => {}
    }
    let ids: Vec<ObjectId> = records.iter().map(|object| object.id()).collect();
    set_all(context, &ids, setting, value)
}

/// Removes the selected step when no objects are given and a step is selected. Otherwise deletes
/// the chosen nodes and the contents of chosen groups, with the steps only they use; what moves
/// with a deleted node is freed and stays in place.
fn delete(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    if given_objects(params).is_empty() && context.session().selected_step().is_some() {
        return steps::remove(context, &ParamValues::new());
    }
    let nodes = chosen(context, params)?;
    let removal = Removal::of(context, nodes);
    let said = context.edit(|edit| removal.apply(edit))?;
    if let Some(said) = said {
        context.say(said);
    }
    Ok(())
}

/// What deleting some models and groups takes: the nodes that go, the steps only they use and
/// what is freed from them.
pub(crate) struct Removal {
    freed: Vec<Relink>,
    gone: BTreeSet<ObjectId>,
    unused: Vec<ObjectId>,
    cutters: Cutters,
}

impl Removal {
    /// The removal of `nodes` and the contents of the groups among them.
    pub(crate) fn of(context: &CommandContext<'_>, nodes: Vec<ObjectId>) -> Removal {
        let mut waiting = nodes;
        let document = context.session().editor().document();
        let mut gone = BTreeSet::new();
        while let Some(node) = waiting.pop() {
            if gone.insert(node)
                && document
                    .object(node)
                    .is_some_and(|object| is_kind(object, GROUP))
            {
                waiting.extend(scene::members(document, Some(node)));
            }
        }
        let freed: Vec<Relink> = gone
            .iter()
            .flat_map(|&node| scene::members(document, Some(node)))
            .filter(|member| !gone.contains(member))
            .map(|member| relink(context, member, None))
            .collect();
        let mut used = BTreeSet::new();
        let mut unused = Vec::new();
        for object in document.objects().filter(|object| is_kind(object, MODEL)) {
            let steps = scene::steps_of(document, object.id());
            if gone.contains(&object.id()) {
                unused.extend(steps.into_iter().rev());
            } else {
                used.extend(steps);
            }
        }
        let mut seen = BTreeSet::new();
        unused.retain(|step| !used.contains(step) && seen.insert(*step));
        Removal {
            freed,
            gone,
            unused,
            cutters: Cutters::of(context),
        }
    }

    /// Does the removal as part of `edit`. The holes of the models that stay are as they were;
    /// returns what to tell the person where that cannot be.
    pub(crate) fn apply(
        &self,
        edit: &mut Transaction<'_>,
    ) -> Result<Option<Message>, CommandError> {
        apply_links(edit, &self.freed)?;
        for &node in &self.gone {
            // The first model of a set of copies leaves its place to the next one.
            if copies::set_of(edit.document(), node)[0] == node {
                copies::hand_over(edit, node)?;
            }
            edit.remove(node)?;
        }
        for &step in &self.unused {
            scene::remove_step(edit, step)?;
        }
        scene::remove_empty_folds(edit)?;
        self.cutters.keep(edit, &BTreeSet::new())
    }
}

/// Puts the chosen nodes into a new group, under the parent they share, without moving them.
fn group(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let document = context.session().editor().document();
    let members = topmost(document, &nodes);
    let first = members[0];
    let shared = link(document, first, "parent");
    let parent = shared.filter(|_| {
        members
            .iter()
            .all(|&node| link(document, node, "parent") == shared)
    });
    let shapes = context.shapes();
    // The new group has no offset and no move of its own, so it stands where its parent passes.
    let start = parent.map_or(DAffine3::IDENTITY, |parent| shapes.passed_frame(parent));
    let centre = place::centre_of(shapes, document, &members)
        .map(|centre| start.inverse().transform_point3(centre));
    let plate = link(document, first, "plate");
    let links: Vec<(ObjectId, Value)> = members
        .iter()
        .map(|&node| (node, kept_offset(Some(start), shapes.start_frame(node))))
        .collect();
    let mut values = ParamValues::from([
        (name("parent"), Value::Ref(parent)),
        (name("plate"), Value::Ref(plate)),
    ]);
    if let Some(label) = params.get(&name("name")) {
        values.insert(name("name"), label.clone());
    }
    if let Some(centre) = centre {
        values.insert(name("pivot"), Value::Point3(centre));
    }
    let attached: Vec<ObjectId> = members
        .iter()
        .copied()
        .filter(|&node| is_attached(document, node))
        .collect();
    let kind = KindId::parse(GROUP).expect("a built-in kind id is valid");
    let made = context.edit(|edit| {
        let made = edit.insert(&kind, values)?;
        for (node, offset) in links {
            edit.set(node, &name("parent"), Value::Ref(Some(made)))?;
            edit.set(node, &name("offset"), offset)?;
        }
        for node in attached {
            attach::let_go(edit, node)?;
        }
        Ok(made)
    })?;
    context.set_selection(Selection::from_ids([made]));
    Ok(())
}

/// Whether a group is among the objects a run gives, or else among the selected ones.
fn has_group(session: &Session, params: &ParamValues) -> bool {
    let given = given_objects(params);
    let ids = if given.is_empty() {
        session.selection().ids()
    } else {
        given
    };
    let document = session.editor().document();
    ids.iter().any(|&id| {
        document
            .object(id)
            .is_some_and(|object| is_kind(object, GROUP))
    })
}

/// Offsets whose turn and scale are this near to none, in matrix entries, only shift.
const ONLY_SHIFT: f64 = 1e-9;

/// The Place steps of `node` that can take over the turn and scale of `offset`, its place in its
/// parent, with every step's result staying where it is. `None` when `offset` only shifts, or
/// when the steps cannot: the node is no model or has no Place that is on, a step is frozen, a
/// Place is another model's too, a step before the first Place depends on where the model stands,
/// or a tilt would reach a Place after supports.
fn folding(document: &Document, node: ObjectId, offset: DAffine3) -> Option<Vec<ObjectId>> {
    let is_model = document
        .object(node)
        .is_some_and(|object| is_kind(object, MODEL));
    if !is_model || offset.matrix3.abs_diff_eq(DMat3::IDENTITY, ONLY_SHIFT) {
        return None;
    }
    let is = |step: ObjectId, setting: &str, value: bool| {
        document
            .object(step)
            .is_some_and(|object| object.value(&name(setting)) == Some(&Value::Bool(value)))
    };
    let mut places = Vec::new();
    for step in scene::steps_of(document, node) {
        if is(step, "on", false) {
            continue;
        }
        if is(step, "frozen", true) {
            return None;
        }
        let object = document.object(step)?;
        if is_kind(object, PLACE) {
            places.push(step);
        } else if places.is_empty()
            && let Some(step_type) = GraphMod::step_types().get(object.kind())
            && let Work::Shape(shape) = step_type.work()
            && shape.reads(object.values()) != PlacementUse::Nothing
        {
            return None;
        }
    }
    let shared = document.objects().any(|other| {
        other.id() != node
            && is_kind(other, MODEL)
            && scene::steps_of(document, other.id())
                .iter()
                .any(|step| places.contains(step))
    });
    let leans = !keeps_upright(offset)
        && places
            .iter()
            .any(|&step| scene::follows_supports(document, node, step));
    (!places.is_empty() && !shared && !leans).then_some(places)
}

/// Writes the turn, scale and shift of `offset` into `places`, the Place steps of a model in their
/// order, so that with no offset every step leaves the model where it did.
fn fold(
    edit: &mut Transaction<'_>,
    places: &[ObjectId],
    offset: DAffine3,
) -> Result<(), CommandError> {
    let turn = turn_of(offset.matrix3);
    // Groups scale evenly, so one factor holds the whole scale.
    let size = size_of(offset.matrix3).x;
    for (index, &place) in places.iter().enumerate() {
        let object = edit.document().object(place);
        let values = object.map_or_else(ParamValues::new, |step| step.values().clone());
        let vector = |setting: &str| match values.get(&name(setting)) {
            Some(Value::Point3(vector) | Value::Rotation(vector)) => *vector,
            _ => DVec3::ZERO,
        };
        let angles = vector("turn");
        let (by, moved) = if index == 0 {
            // The first Place takes the model from its imported coordinates.
            let pivot = vector("pivot");
            for factor in place::FACTORS {
                let value = match values.get(&name(factor)) {
                    Some(&Value::Number { value, .. }) => value,
                    _ => 1.0,
                };
                edit.set(place, &name(factor), Value::number(size * value))?;
            }
            (
                turn * turn_matrix(angles),
                offset.transform_point3(pivot + vector("move")) - pivot,
            )
        } else {
            (
                turn * turn_matrix(angles) * turn.transpose(),
                offset.transform_vector3(vector("move")),
            )
        };
        let angles = Value::Rotation(turn_angles(by, angles));
        edit.set(place, &name("turn"), angles)?;
        edit.set(place, &name("move"), Value::Point3(moved))?;
    }
    Ok(())
}

/// Removes the chosen groups. Their contents go to the nearest parent that stays, in place. The
/// turn and scale that a model loses with its groups go into its Place steps where they can.
fn ungroup(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let document = context.session().editor().document();
    let groups: BTreeSet<ObjectId> = nodes
        .into_iter()
        .filter(|&node| {
            document
                .object(node)
                .is_some_and(|object| is_kind(object, GROUP))
        })
        .collect();
    let mut folds = Vec::new();
    let links: Vec<Relink> = groups
        .iter()
        .flat_map(|&group| scene::members(document, Some(group)))
        .filter(|member| !groups.contains(member))
        .map(|member| {
            let parent = std::iter::successors(link(document, member, "parent"), |&id| {
                link(document, id, "parent")
            })
            .find(|id| !groups.contains(id));
            let mut link = relink(context, member, parent);
            let shapes = context.shapes();
            let passed = parent.map_or(DAffine3::IDENTITY, |parent| shapes.passed_frame(parent));
            let offset = passed.inverse() * shapes.start_frame(member);
            if let Some(places) = folding(document, member, offset) {
                folds.push((places, offset));
                link.offset = offset_value(DAffine3::IDENTITY);
            }
            link
        })
        .collect();
    let freed: Vec<ObjectId> = links.iter().map(|relink| relink.node).collect();
    context.edit(|edit| {
        apply_links(edit, &links)?;
        for (places, offset) in &folds {
            fold(edit, places, *offset)?;
        }
        for &group in &groups {
            edit.remove(group)?;
        }
        Ok(())
    })?;
    if !groups.is_empty() {
        context.set_selection(Selection::from_ids(freed));
    }
    Ok(())
}

fn set_parent(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let parent = given_ref(params, "parent");
    let document = context.session().editor().document();
    if parent.is_some_and(|parent| !is_node(document, parent)) {
        return Err(refusal(BAD_PARENT));
    }
    for &node in &nodes {
        scene::check_parent(document, node, parent).map_err(CommandError::Failed)?;
    }
    let links: Vec<Relink> = nodes
        .iter()
        .filter(|&&node| link(document, node, "parent") != parent)
        .map(|&node| relink(context, node, parent))
        .collect();
    context.edit(|edit| apply_links(edit, &links))
}

fn set_visible(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let value = &params[&name("visible")];
    set_all(context, &nodes, "visible", value)
}

fn set_colour(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let value = &params[&name("colour")];
    check_colour(value)?;
    set_all(context, &nodes, "colour", value)
}

fn transform(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
    how: fn(&ParamValues) -> Result<Transform, CommandError>,
) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let top = topmost(context.session().editor().document(), &nodes);
    let how = how(params)?;
    let resting = if params.get(&name("keep_on_plate")) == Some(&Value::Bool(true)) {
        lay::resting(context, &top)?
    } else {
        BTreeSet::new()
    };
    place::transform_keeping(context, &top, &top, &how, &resting)
}

/// The `keep_on_plate` setting of a turn or a scale.
fn keep_setting() -> ParamDef {
    setting(
        "keep_on_plate",
        "Keep on plate",
        ParamType::Bool,
        Some(Value::Bool(false)),
        "A turned or scaled model that stood on the plate stands on it again.",
    )
}

/// The `objects` setting of the object commands.
pub(super) fn objects_setting() -> ParamDef {
    setting(
        "objects",
        "Objects",
        ParamType::RefList { kinds: Vec::new() },
        Some(Value::RefList(Vec::new())),
        "The models and groups; empty for the selected ones.",
    )
}

/// An optional reference setting.
pub(crate) fn reference(id: &str, label: &str, help: &str) -> ParamDef {
    let ty = ParamType::Ref {
        kinds: Vec::new(),
        optional: true,
    };
    setting(id, label, ty, Some(Value::Ref(None)), help)
}

fn name_setting(default: Option<Value>) -> ParamDef {
    let ty = ParamType::Text {
        multiline: false,
        max_chars: 200,
    };
    setting("name", "Name", ty, default, "What it is called.")
}

/// The commands on models and groups.
#[derive(Debug, Clone, Copy, Default)]
pub struct ObjectMod;

impl Mod for ObjectMod {
    fn namespace(&self) -> &str {
        "object"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        for (key, english) in TEXTS {
            let key = QualifiedName::parse(key).expect("a built-in message key is valid");
            registrar.message(MessageDef::new(key, english))?;
        }
        let command = |id: &str, label: &str, run: Run, defs: Vec<ParamDef>| {
            CommandDef::new(command_id(id), label, run).with_params(schema(defs))
        };
        let chord = |text| KeyChord::parse(text).expect("a built-in shortcut is valid");
        registrar.command(
            command(
                "object.rename",
                "Rename",
                rename,
                vec![
                    reference("object", "Object", "Empty for what was selected last."),
                    name_setting(None),
                ],
            )
            .with_shortcut(KeyChord {
                key: Key::Function(2),
                modifiers: Modifiers::default(),
            }),
        )?;
        registrar.command(
            command(
                "object.lay_flat",
                "Lay on face",
                lay::lay_flat,
                lay::lay_flat_settings(),
            )
            .internal(),
        )?;
        attach::register(registrar)?;
        super::fit::register(registrar)?;
        registrar.command(
            command(
                "object.drop",
                "Drop to plate",
                lay::drop_to_plate,
                vec![objects_setting()],
            )
            .with_shortcut(chord("End")),
        )?;
        registrar.command(
            command(
                "object.copy",
                "Duplicate",
                copy::copy,
                copy::copy_settings(),
            )
            .with_shortcut(chord("Mod+D")),
        )?;
        registrar.command(command(
            "object.separate",
            "Make separate",
            copy::separate,
            vec![objects_setting()],
        ))?;
        registrar.command(
            command("object.delete", "Delete", delete, vec![objects_setting()])
                .with_shortcut(chord("Delete")),
        )?;
        let group_name = name_setting(Some(Value::Text("Group".to_owned())));
        registrar.command(
            command(
                "object.group",
                "Group",
                group,
                vec![objects_setting(), group_name],
            )
            .with_shortcut(chord("Mod+G")),
        )?;
        registrar.command(
            command(
                "object.ungroup",
                "Ungroup",
                ungroup,
                vec![objects_setting()],
            )
            .with_shortcut(chord("Mod+Shift+G"))
            .with_enabled_because(
                has_group,
                QualifiedName::parse(NO_GROUP).expect("a built-in message key is valid"),
            ),
        )?;
        registrar.command(command(
            "object.set_parent",
            "Set parent",
            set_parent,
            vec![
                objects_setting(),
                reference("parent", "Parent", "The model or group to move with."),
            ],
        ))?;
        let visible = setting("visible", "Visible", ParamType::Bool, None, "Draw it.");
        registrar.command(command(
            "object.set_visible",
            "Show or hide",
            set_visible,
            vec![objects_setting(), visible],
        ))?;
        let colour_type = ParamType::Text {
            multiline: false,
            max_chars: 7,
        };
        let colour = setting(
            "colour",
            "Colour",
            colour_type,
            None,
            "As #rrggbb; empty for none.",
        );
        registrar.command(command(
            "object.set_colour",
            "Set colour",
            set_colour,
            vec![objects_setting(), colour],
        ))?;
        let text = ParamType::Text {
            multiline: false,
            max_chars: 255,
        };
        let set_defs = vec![
            objects_setting(),
            setting("name", "Setting", text, None, "The name of the setting."),
            setting("value", "Value", ParamType::Any, None, "Its new value."),
        ];
        registrar.command(command("object.set", "Change setting", set, set_defs).internal())?;
        registrar.command(command(
            "object.move",
            "Move",
            |context, params| transform(context, params, Transform::moving),
            vec![
                objects_setting(),
                place::by_setting(ParamType::Point3, "How far."),
            ],
        ))?;
        registrar.command(command(
            "object.turn",
            "Rotate",
            |context, params| transform(context, params, Transform::turning),
            vec![
                objects_setting(),
                place::by_setting(ParamType::Rotation, "About X, then Y, then Z."),
                place::centre_setting(),
                keep_setting(),
            ],
        ))?;
        let mut scale = vec![objects_setting()];
        scale.extend(place::factor_settings());
        scale.push(place::centre_setting());
        scale.push(keep_setting());
        registrar.command(command(
            "object.scale",
            "Scale",
            |context, params| transform(context, params, Transform::scaling),
            scale,
        ))
    }
}

/// The body of one object command.
type Run = fn(&mut CommandContext<'_>, &ParamValues) -> Result<(), CommandError>;
