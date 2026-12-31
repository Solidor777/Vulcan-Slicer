// SPDX-License-Identifier: AGPL-3.0-only
//! Bringing models inside the screen: by the shortest level move, and by scaling those that are too
//! large.

use std::collections::BTreeMap;

use glam::{DMat3, DVec3};
use vulcan_geom::Box3;
use vulcan_graph::copies;
use vulcan_graph::{BodyRole, Document, ObjectId, ParamValues, QualifiedName};
use vulcan_profile::MachineValues;

use super::object::{chosen, objects_setting, refusal, topmost};
use super::place::{self, Motion, Transform, models_under};
use super::{command_id, link, schema};
use crate::issues::{SAME_MM, screen_margin_mm};
use crate::slice::NO_MACHINE;
use crate::{CommandContext, CommandDef, CommandError, MessageDef, Registrar, RegistryError};

#[cfg(test)]
mod tests;

const TOO_LARGE: &str = "object.too_large";

/// A scale closer to 1 than this changes nothing.
const SAME: f64 = 1e-9;

/// What models have to fit into.
struct Room {
    /// The width, depth and height, mm.
    size: DVec3,
    /// What is kept free along each, mm. The height has no pixels of its own and takes the larger
    /// of the other two.
    ///
    /// The width and depth are the margin that the check of the bounds holds models to.
    spare: DVec3,
}

/// The room of the machine of the plate that `node` stands on.
fn room(document: &Document, node: ObjectId) -> Result<Room, CommandError> {
    let plate = std::iter::successors(Some(node), |&id| link(document, id, "parent"))
        .find_map(|id| link(document, id, "plate"));
    let machine = plate
        .and_then(|plate| crate::plate::machine(document, plate))
        .ok_or_else(|| refusal(NO_MACHINE))?;
    let machine = MachineValues::of(&machine);
    let [x, y] = screen_margin_mm(&machine);
    Ok(Room {
        size: machine.size_mm,
        spare: DVec3::new(x, y, x.max(y)),
    })
}

/// The box around what moves with `node`, or `None` without a shape.
fn box_of(context: &CommandContext<'_>, node: ObjectId) -> Option<Box3> {
    let document = context.session().editor().document();
    models_under(document, &[node])
        .into_iter()
        .filter_map(|model| context.shapes().world_box(model))
        .reduce(Box3::union)
}

/// The shortest level move that brings the box `bounds` into `room`.
fn shift(bounds: Box3, room: &Room) -> Result<DVec3, CommandError> {
    let along = |axis: usize| {
        let low = room.spare[axis] - bounds.min[axis];
        let high = room.size[axis] - room.spare[axis] - bounds.max[axis];
        // Rounding may put a box that was made to fit exactly a hair past it.
        if low > high + SAME_MM {
            return Err(refusal(TOO_LARGE));
        }
        Ok(0.0_f64.max(low).min(high))
    };
    Ok(DVec3::new(along(0)?, along(1)?, 0.0))
}

/// The motions of the nodes that have to move.
fn moving(shifts: impl IntoIterator<Item = (ObjectId, DVec3)>) -> BTreeMap<ObjectId, Motion> {
    shifts
        .into_iter()
        .filter(|&(_, shift)| shift != DVec3::ZERO)
        .map(|(node, shift)| {
            let motion = Motion {
                turn: DMat3::IDENTITY,
                centre: None,
                shift,
            };
            (node, motion)
        })
        .collect()
}

/// Moves each of the nodes of `motions` by its own.
fn apply(
    context: &mut CommandContext<'_>,
    motions: BTreeMap<ObjectId, Motion>,
) -> Result<(), CommandError> {
    if motions.is_empty() {
        return Ok(());
    }
    let nodes: Vec<ObjectId> = motions.keys().copied().collect();
    place::transform(context, &nodes, &nodes, &Transform::Each(motions))
}

/// The nodes a run is about, none of which moves with another of them.
fn top_nodes(
    context: &CommandContext<'_>,
    params: &ParamValues,
) -> Result<Vec<ObjectId>, CommandError> {
    let nodes = chosen(context, params)?;
    Ok(topmost(context.session().editor().document(), &nodes))
}

fn move_in(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let mut shifts = Vec::new();
    for node in top_nodes(context, params)? {
        let room = room(context.session().editor().document(), node)?;
        if let Some(bounds) = box_of(context, node) {
            shifts.push((node, shift(bounds, &room)?));
        }
    }
    apply(context, moving(shifts))
}

/// The box around what moves with `node`, its supports and raft left out.
fn own_box(context: &CommandContext<'_>, node: ObjectId) -> Result<Option<Box3>, CommandError> {
    let document = context.session().editor().document();
    let shapes = context.shapes();
    let mut own: Option<Box3> = None;
    for model in models_under(document, &[node]) {
        let bodies = shapes.bodies(model, None).map_err(CommandError::Failed)?;
        let of_model = bodies
            .bodies
            .iter()
            .filter(|body| body.role != BodyRole::Support);
        for body in of_model {
            if let Some(bounds) = shapes.bounds(&body.mesh, &body.placement) {
                own = Some(own.map_or(bounds, |own| own.union(bounds)));
            }
        }
    }
    Ok(own)
}

/// A node that scale to fit is about.
struct Fitting {
    node: ObjectId,
    room: Room,
    /// The box around all of it.
    all: Box3,
    /// The box without supports and raft.
    own: Box3,
}

impl Fitting {
    /// The largest even factor up to 1 with which it fits, its lowest point staying at its
    /// height. Supports are laid anew under the scaled model, so what they and the raft stand
    /// out past the model does not scale.
    fn factor(&self) -> Result<f64, CommandError> {
        let (all, own, room) = (self.all, self.own, &self.room);
        let past = (all.max - all.min) - (own.max - own.min);
        let free = room.size - 2.0 * room.spare - past;
        let above = room.size.z - room.spare.z - own.min.z - (all.max.z - own.max.z);
        let size = own.max - own.min;
        let factor = (free.x / size.x)
            .min(free.y / size.y)
            .min(above / size.z)
            .min(1.0);
        if factor <= 0.0 {
            return Err(refusal(TOO_LARGE));
        }
        Ok(factor)
    }

    /// The box around all of it once it is scaled by `factor` about `centre`.
    fn scaled(&self, factor: f64, centre: DVec3) -> Box3 {
        let (all, own) = (self.all, self.own);
        let about = |point: DVec3| centre + factor * (point - centre);
        Box3 {
            min: about(own.min) - (own.min - all.min),
            max: about(own.max) + (all.max - own.max),
        }
    }
}

/// Scales each node that is too large down to the largest even factor that fits, its lowest point
/// staying at its height, and then moves it in. Linked copies share their scale: the chosen ones
/// of a set take the factor of the one that needs the smallest, and each is moved in.
fn scale_to_fit(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let mut sets = BTreeMap::<_, Vec<Fitting>>::new();
    for node in top_nodes(context, params)? {
        let document = context.session().editor().document();
        let room = room(document, node)?;
        let set = copies::set_of(document, node);
        if let (Some(all), Some(own)) = (box_of(context, node), own_box(context, node)?) {
            let fitting = Fitting {
                node,
                room,
                all,
                own,
            };
            sets.entry(set).or_default().push(fitting);
        }
    }
    let mut scalings = Vec::new();
    let mut shifts = Vec::new();
    for nodes in sets.into_values() {
        let mut factor: f64 = 1.0;
        for fitting in &nodes {
            factor = factor.min(fitting.factor()?);
        }
        if factor > 1.0 - SAME {
            for fitting in &nodes {
                shifts.push((fitting.node, shift(fitting.all, &fitting.room)?));
            }
            continue;
        }
        let first = &nodes[0];
        let mut centre = first.own.centre().with_z(first.own.min.z);
        if let [only] = &nodes[..] {
            // Scaling about a point and then moving is scaling about another point.
            centre += shift(only.scaled(factor, centre), &only.room)? / (1.0 - factor);
        } else {
            for fitting in &nodes {
                let after = fitting.scaled(factor, centre);
                shifts.push((fitting.node, shift(after, &fitting.room)?));
            }
        }
        let scaled: Vec<ObjectId> = nodes.iter().map(|fitting| fitting.node).collect();
        scalings.push((scaled, factor, centre));
    }
    for (nodes, factor, about) in scalings {
        let scale = Transform::Scale(DVec3::splat(factor), Some(about));
        place::transform(context, &nodes, &nodes, &scale)?;
    }
    apply(context, moving(shifts))
}

/// Registers `object.move_in` and `object.scale_to_fit`.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    let key = QualifiedName::parse(TOO_LARGE).expect("a built-in message key is valid");
    registrar.message(MessageDef::new(key, "Too large to move in."))?;
    let settings = || schema(vec![objects_setting()]);
    let command = CommandDef::new(command_id("object.move_in"), "Move inside", move_in);
    registrar.command(command.with_params(settings()))?;
    let command = CommandDef::new(
        command_id("object.scale_to_fit"),
        "Scale to fit",
        scale_to_fit,
    );
    registrar.command(command.with_params(settings()))
}
