// SPDX-License-Identifier: AGPL-3.0-only
//! Copying models and groups, and taking a copy out of its set.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DVec2, DVec3};
use vulcan_geom::Box3;
use vulcan_graph::copies::{self, CopySpot};
use vulcan_graph::scene::{self, GROUP, MODEL, PLATE};
use vulcan_graph::{
    Document, KindId, ObjectId, ParamDef, ParamType, ParamValues, Transaction, Value,
};

use super::cutters::{Cut, Cutters, cutter_of};
use super::object::{chosen, kept_offset, objects_setting, topmost};
use super::place::models_under;
use super::{is_attached, is_kind, link, name, parts_of, setting, users};
use crate::{CommandContext, CommandError};

/// The room between a copy and the models round it, millimetres.
pub(super) const GAP_MM: f64 = 3.0;

/// The settings of a model that a copy takes from the model it was made of.
const OWN_SETTINGS: [&str; 7] = [
    "name", "colour", "visible", "parent", "offset", "plate", "exposure",
];

/// The settings of `object.copy`.
pub(super) fn copy_settings() -> Vec<ParamDef> {
    let count = setting(
        "count",
        "Count",
        ParamType::Int { min: 1, max: 1000 },
        Some(Value::Int(1)),
        "How many copies.",
    );
    vec![objects_setting(), count]
}

fn is_group(document: &Document, node: ObjectId) -> bool {
    document
        .object(node)
        .is_some_and(|object| is_kind(object, GROUP))
}

/// Adds a copy of `model` with its settings, moved by `shift` in the coordinates of its parent.
/// Returns the new model.
pub(crate) fn copy_model(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    shift: DVec3,
) -> Result<ObjectId, CommandError> {
    let spot = CopySpot {
        turn: 0.0,
        shift: DVec3::ZERO,
    };
    let made = copies::add_copies(edit, model, &[spot])?[0];
    // The copy stands where the model does, not where the first of the set does.
    let document = edit.document();
    if let Some(to) = copies::own_place(document, made) {
        let from = copies::own_place(document, model).and_then(|place| document.object(place));
        let read = |setting| match from.and_then(|place| place.value(&name(setting))) {
            Some(Value::Point3(vector) | Value::Rotation(vector)) => *vector,
            _ => DVec3::ZERO,
        };
        let (turn, moved) = (read("turn"), read("move"));
        edit.set(to, &name("turn"), Value::Rotation(turn))?;
        edit.set(to, &name("move"), Value::Point3(moved + shift))?;
    }
    let values: Vec<_> = OWN_SETTINGS
        .iter()
        .filter_map(|setting| {
            let value = edit.document().object(model)?.value(&name(setting))?;
            Some((name(setting), value.clone()))
        })
        .collect();
    for (setting, value) in values {
        edit.set(made, &setting, value)?;
    }
    Ok(made)
}

/// The cutters among `copied` that cut another of them. A copy of that one shares the cut and the
/// cutter, so they get none of their own.
fn shared_cutters(document: &Document, copied: &[ObjectId]) -> BTreeSet<ObjectId> {
    let copied: BTreeSet<ObjectId> = copied.iter().copied().collect();
    copied
        .iter()
        .copied()
        .filter(|&tool| users(document, tool).any(|user| copied.contains(&user)))
        .collect()
}

/// Whether `node` holds models and all of them are among `left_out`.
fn is_left_out(document: &Document, node: ObjectId, left_out: &BTreeSet<ObjectId>) -> bool {
    let models = models_under(document, &[node]);
    !models.is_empty() && models.iter().all(|model| left_out.contains(model))
}

/// Copies `group`, `shift` away from it in the coordinates of its parent, with its groups and
/// models but those of `left_out`.
/// Returns the new group.
fn copy_group(
    edit: &mut Transaction<'_>,
    group: ObjectId,
    shift: DVec3,
    left_out: &BTreeSet<ObjectId>,
) -> Result<ObjectId, CommandError> {
    let object = edit.document().object(group);
    let mut values = object.map_or_else(ParamValues::new, |group| group.values().clone());
    let moved = match values.get(&name("move")) {
        Some(Value::Point3(moved)) => *moved,
        _ => DVec3::ZERO,
    };
    values.insert(name("move"), Value::Point3(moved + shift));
    values.insert(name("node"), Value::List(Vec::new()));
    let kind = KindId::parse(GROUP).expect("a built-in kind id is valid");
    let made = edit.insert(&kind, values)?;
    copy_members(edit, group, made, left_out)?;
    Ok(made)
}

/// Gives `to` a copy of everything that moves with `from`, but what is left out.
fn copy_members(
    edit: &mut Transaction<'_>,
    from: ObjectId,
    to: ObjectId,
    left_out: &BTreeSet<ObjectId>,
) -> Result<(), CommandError> {
    for member in scene::members(edit.document(), Some(from)) {
        if is_left_out(edit.document(), member, left_out) {
            continue;
        }
        let made = if is_group(edit.document(), member) {
            copy_group(edit, member, DVec3::ZERO, left_out)?
        } else {
            let made = copy_model(edit, member, DVec3::ZERO)?;
            copy_members(edit, member, made, left_out)?;
            made
        };
        edit.set(made, &name("parent"), Value::Ref(Some(to)))?;
    }
    Ok(())
}

/// How far two places may miss a distance by and still keep it, millimetres.
const SLACK_MM: f64 = 1e-6;

/// Whether a box of `size` with its near left corner at `at` keeps the gap to every box of
/// `taken`.
fn clear(at: DVec2, size: DVec2, taken: &[Box3], gap: f64) -> bool {
    let room = gap - SLACK_MM;
    taken.iter().all(|other| {
        at.x >= other.max.x + room
            || at.y >= other.max.y + room
            || at.x + size.x + room <= other.min.x
            || at.y + size.y + room <= other.min.y
    })
}

/// The near left corner of a free place for a box of `size` on a plate `plate` wide and deep,
/// or none. Of the places that touch the gap `gap` round a box of `taken`, it is the one nearest
/// `wanted`, those in the row to the right of `wanted` first.
fn free_place(taken: &[Box3], size: DVec2, wanted: DVec2, plate: DVec2, gap: f64) -> Option<DVec2> {
    let beside = taken.iter().flat_map(|other| {
        let (low, high) = (other.min.truncate(), other.max.truncate() + gap);
        let before = low - size - gap;
        [
            DVec2::new(high.x, wanted.y),
            DVec2::new(wanted.x, high.y),
            DVec2::new(high.x, low.y),
            DVec2::new(low.x, high.y),
            DVec2::new(before.x, low.y),
            DVec2::new(low.x, before.y),
        ]
    });
    let rank = |at: &DVec2| {
        let off_row = (at.y - wanted.y).abs() > SLACK_MM || at.x < wanted.x - SLACK_MM;
        (off_row, at.distance_squared(wanted))
    };
    let room = plate - size + SLACK_MM;
    [wanted, DVec2::ZERO]
        .into_iter()
        .chain(beside)
        .filter(|at| at.cmpge(DVec2::splat(-SLACK_MM)).all() && at.cmple(room).all())
        .filter(|&at| clear(at, size, taken, gap))
        .min_by(|a, b| {
            let (a, b) = (rank(a), rank(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
}

/// The width and depth of the plate of `node`, or of the first plate.
pub(crate) fn plate_size(document: &Document, node: ObjectId) -> Option<DVec2> {
    let kind = KindId::parse(PLATE).expect("a built-in kind id is valid");
    let plate = link(document, node, "plate")
        .and_then(|plate| document.object(plate))
        .or_else(|| document.objects_of_kind(&kind).next())?;
    match plate.value(&name("size"))? {
        Value::Point3(size) => Some(size.truncate()),
        _ => None,
    }
}

/// How far each of `count` copies of a piece that fills `bounds` moves: to a free place on the
/// plate with the room `gap`, millimetres, to the boxes of `taken`, and where none is left, past
/// its right edge. Each place joins `taken`.
pub(crate) fn places(
    bounds: Box3,
    count: i64,
    plate: DVec2,
    taken: &mut Vec<Box3>,
    gap: f64,
) -> Vec<DVec3> {
    let (corner, size) = (bounds.min.truncate(), bounds.size().truncate());
    let wanted = corner + DVec2::new(size.x + gap, 0.0);
    let mut room = true;
    (0..count)
        .map(|_| {
            let found = room
                .then(|| free_place(taken, size, wanted, plate, gap))
                .flatten();
            // Places only fill up, so a plate with none has none for the copies after.
            room = found.is_some();
            let at = found.unwrap_or_else(|| {
                let right = taken
                    .iter()
                    .map(|other| other.max.x)
                    .fold(plate.x, f64::max);
                DVec2::new(right + gap, 0.0)
            });
            let shift = (at - corner).extend(0.0);
            taken.push(Box3 {
                min: bounds.min + shift,
                max: bounds.max + shift,
            });
            shift
        })
        .collect()
}

/// The box round each model of `document`.
pub(crate) fn model_boxes(context: &CommandContext<'_>, document: &Document) -> Vec<Box3> {
    let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
    document
        .objects_of_kind(&kind)
        .filter_map(|model| context.shapes().world_box(model.id()))
        .collect()
}

/// The copies to make of some nodes.
pub(super) struct Plan {
    /// Each node to copy, the offset that lets its copies go where it is attached, and how far
    /// each copy moves in the coordinates of its parent.
    copies: Vec<(ObjectId, Option<Value>, Vec<DVec3>)>,
    /// The cutters that the copies share and get none of their own.
    left_out: BTreeSet<ObjectId>,
}

/// Plans `count` copies of each of `nodes`, with all that moves with it, where no box of `taken`
/// is. Each place joins `taken`.
pub(super) fn plan(
    context: &CommandContext<'_>,
    nodes: &[ObjectId],
    count: i64,
    taken: &mut Vec<Box3>,
) -> Result<Plan, CommandError> {
    let document = context.session().editor().document();
    let mut copies = Vec::new();
    let top = topmost(document, nodes);
    let left_out = shared_cutters(document, &models_under(document, &top));
    for node in top {
        if is_left_out(document, node, &left_out) {
            continue;
        }
        let free = free_offset_of(context, node);
        if let (Some(bounds), Some(plate)) = (bounds_of(context, node)?, plate_size(document, node))
        {
            let shifts = places(bounds, count, plate, taken, GAP_MM);
            copies.push((node, free, in_parent(context, node, shifts)));
        }
    }
    Ok(Plan { copies, left_out })
}

/// The box round the models of `node`, in world millimetres; none without a shape.
pub(super) fn bounds_of(
    context: &CommandContext<'_>,
    node: ObjectId,
) -> Result<Option<Box3>, CommandError> {
    let models = models_under(context.session().editor().document(), &[node]);
    Ok(parts_of(context.shapes(), &models, |_| None)?
        .iter()
        .filter_map(|(mesh, placement)| context.shapes().bounds(mesh, placement))
        .reduce(Box3::union))
}

/// The offset that lets a copy of `node` go where the node is, when it is attached. An attachment
/// would hold the copy on the same place, so the copy starts free where the model starts.
fn free_offset_of(context: &CommandContext<'_>, node: ObjectId) -> Option<Value> {
    is_attached(context.session().editor().document(), node)
        .then(|| kept_offset(None, context.shapes().start_frame(node)))
}

/// The shifts `shifts` of the plate in the coordinates of the parent of `node`.
fn in_parent(context: &CommandContext<'_>, node: ObjectId, shifts: Vec<DVec3>) -> Vec<DVec3> {
    let to_parent = context.shapes().start_frame(node).matrix3.inverse();
    shifts.into_iter().map(|shift| to_parent * shift).collect()
}

/// Plans a copy of `node`, with all that moves with it, at each of `shifts` of the plate from
/// it.
pub(super) fn plan_at(context: &CommandContext<'_>, node: ObjectId, shifts: Vec<DVec3>) -> Plan {
    let document = context.session().editor().document();
    Plan {
        copies: vec![(
            node,
            free_offset_of(context, node),
            in_parent(context, node, shifts),
        )],
        left_out: shared_cutters(document, &models_under(document, &[node])),
    }
}

/// Makes the copies of `plan` as part of `edit` and returns them.
pub(super) fn duplicate(
    edit: &mut Transaction<'_>,
    plan: &Plan,
) -> Result<Vec<ObjectId>, CommandError> {
    let left_out = &plan.left_out;
    let mut all = Vec::new();
    for (node, free, shifts) in &plan.copies {
        let node = *node;
        for &shift in shifts {
            if is_group(edit.document(), node) {
                all.push(copy_group(edit, node, shift, left_out)?);
            } else {
                let made = copy_model(edit, node, shift)?;
                if let Some(offset) = free {
                    edit.set(made, &name("attach"), Value::Items(Vec::new()))?;
                    edit.set(made, &name("parent"), Value::Ref(None))?;
                    edit.set(made, &name("offset"), offset.clone())?;
                }
                copy_members(edit, node, made, left_out)?;
                all.push(made);
            }
        }
    }
    Ok(all)
}

/// Puts `count` copies of each chosen node, with all that moves with it, where no model stands.
pub(super) fn copy(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let count = match params.get(&name("count")) {
        Some(&Value::Int(count)) => count,
        _ => 1,
    };
    let mut taken = model_boxes(context, context.session().editor().document());
    let plan = plan(context, &nodes, count, &mut taken)?;
    context.edit(|edit| duplicate(edit, &plan).map(drop))
}

/// Gives each chosen model its own steps, and its own cutter where that one cuts others too.
pub(super) fn separate(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let nodes = chosen(context, params)?;
    let mut cutters = Cutters::of(context);
    let models = models_under(context.session().editor().document(), &nodes);
    let said = context.edit(|edit| {
        for model in models {
            if copies::set_of(edit.document(), model).len() > 1 {
                separate_one(edit, model, &mut cutters)?;
            }
        }
        cutters.keep(edit, &BTreeSet::new())
    })?;
    if let Some(said) = said {
        context.say(said);
    }
    Ok(())
}

/// Takes `model` out of its set of copies. Where a cutter of it cuts other models too, the model
/// gets a linked copy of that cutter, which `cutters` is told to put as the cutter stood to
/// its part.
fn separate_one(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    cutters: &mut Cutters,
) -> Result<(), CommandError> {
    let set = copies::set_of(edit.document(), model);
    let document = edit.document();
    let before = scene::steps_of(document, model);
    let stood: Vec<_> = before
        .iter()
        .map(|&step| {
            let tool = cutter_of(document, step)?;
            Some((tool, cutters.stance_of(tool, step)?))
        })
        .collect();
    copies::separate(edit, model)?;
    let mut own = BTreeMap::new();
    let chain = scene::steps_of(edit.document(), model);
    for (step, stood) in chain.into_iter().zip(stood) {
        let Some((tool, stance)) = stood else {
            continue;
        };
        if users(edit.document(), tool).all(|user| user == model) {
            continue;
        }
        let made = match own.get(&tool) {
            Some(&made) => made,
            None => {
                let made = copy_model(edit, tool, DVec3::ZERO)?;
                let document = edit.document();
                let attach = document
                    .object(tool)
                    .and_then(|tool| tool.value(&name("attach")))
                    .cloned();
                let hung = link(document, tool, "parent").is_some_and(|on| set.contains(&on));
                if let Some(attach) = attach {
                    edit.set(made, &name("attach"), attach)?;
                }
                if hung {
                    edit.set(made, &name("parent"), Value::Ref(Some(model)))?;
                }
                own.insert(tool, made);
                made
            }
        };
        edit.set(step, &name("with"), Value::Ref(Some(made)))?;
        cutters.add(
            made,
            Cut {
                step,
                holder: model,
                stance,
            },
        );
    }
    Ok(())
}
