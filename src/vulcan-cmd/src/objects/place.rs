// SPDX-License-Identifier: AGPL-3.0-only
//! Moving, turning and scaling: which Place step of a model is changed, and the settings that turn
//! several objects about one centre.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DAffine3, DMat3, DVec3};
use vulcan_geom::Box3;
use vulcan_graph::copies;
use vulcan_graph::eval::visible;
use vulcan_graph::frames::{keeps_upright, turn_angles, turn_matrix, turn_of};
use vulcan_graph::scene::{self, GROUP, MODEL, PLACE};
use vulcan_graph::{
    Document, KindId, ObjectId, ParamDef, ParamType, ParamValues, Transaction, Unit, Value,
};

use super::attach::ATTACHED;
use super::cutters::Cutters;
use super::lay::lowest;
use super::object::{BAD_CENTRE, UNEVEN_GROUP, refusal};
use super::{is_attached, is_kind, link, name, setting};
use crate::{CommandContext, CommandError, Session, Shapes};

/// The settings of a Place step that hold its three factors.
pub(crate) const FACTORS: [&str; 3] = ["scale_x", "scale_y", "scale_z"];

/// The Place step a move, turn or scale of a model changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceTarget {
    /// This Place step.
    Edit(ObjectId),
    /// A new Place step after this one, or first.
    NewAfter(Option<ObjectId>),
}

/// Whether `step` is on.
fn is_on(document: &Document, step: ObjectId) -> bool {
    document
        .object(step)
        .is_some_and(|object| object.value(&name("on")) != Some(&Value::Bool(false)))
}

/// Whether `step` is neither off nor frozen, so that a change to its settings changes what it
/// makes.
pub(crate) fn is_live(document: &Document, step: ObjectId) -> bool {
    document.object(step).is_some_and(|object| {
        object.value(&name("on")) != Some(&Value::Bool(false))
            && object.value(&name("frozen")) != Some(&Value::Bool(true))
    })
}

/// Whether `step` is a Place that is neither off nor frozen.
fn is_live_place(document: &Document, step: ObjectId) -> bool {
    let place = document
        .object(step)
        .is_some_and(|object| is_kind(object, PLACE));
    place && is_live(document, step)
}

/// The Place step of `model` to change: the shown step, else the selected step, if it is a Place;
/// otherwise a new one after the shown step; with none shown, the last step if it is a Place, else
/// a new one at the end. A Place that is off or frozen does not count, since changing it moves
/// nothing.
///
/// For a model with copies it is the Place that the copies share, which takes the height, the tilt
/// and the scales; the position and the turn about the vertical go to the model's own Place. A
/// model that stands on supports is split the same way, and its shared Place is always before the
/// first step that makes them, whichever step is shown or selected, so that the supports do not
/// lean with the model.
pub fn place_target(session: &Session, model: ObjectId) -> PlaceTarget {
    split_target(session, model).map_or_else(|| chain_target(session, model), |(_, shared)| shared)
}

/// Whether `model` has a step that is on and stands it on supports.
fn is_supported(document: &Document, model: ObjectId) -> bool {
    scene::steps_of(document, model)
        .iter()
        .any(|&step| scene::stands_on_supports(document, step) && is_on(document, step))
}

/// The steps of `model` before the first one that stands it on supports or makes them, where a new
/// step goes so that the supports are worked out on its result. `None` without supports that are
/// on.
pub(crate) fn before_supports(document: &Document, model: ObjectId) -> Option<Vec<ObjectId>> {
    if !is_supported(document, model) {
        return None;
    }
    let mut steps = scene::steps_of(document, model);
    let first = steps
        .iter()
        .position(|&step| scene::stands_on_supports(document, step))?;
    steps.truncate(first);
    Some(steps)
}

/// The own Place of a model with copies or supports and its shared Place, when a move, turn or
/// scale is split between the two. A model that stands on supports is split also without
/// a live own Place: the own Place is then `None`, and a new one at the end takes what is its.
/// Without such a step, it is not split when a step other than these two is shown, or another
/// Place is selected: then that choice is followed.
fn split_target(session: &Session, model: ObjectId) -> Option<(Option<ObjectId>, PlaceTarget)> {
    let document = session.editor().document();
    let own = copies::own_place(document, model).filter(|&own| is_live_place(document, own));
    let steps = scene::steps_of(document, model);
    if let Some(before) = before_supports(document, model) {
        let shared = before
            .iter()
            .rev()
            .take_while(|&&step| !holds_frame(document, step))
            .find(|&&step| is_live_place(document, step));
        let target = shared.map_or_else(
            || PlaceTarget::NewAfter(before.last().copied()),
            |&shared| PlaceTarget::Edit(shared),
        );
        return Some((own, target));
    }
    let own = own?;
    let shared = copies::shared_place(document, model);
    let other = |step: &ObjectId| *step != own && Some(*step) != shared && steps.contains(step);
    let shown = session.shown().get(&model).copied();
    let selected = session.selected_step();
    if shown.filter(other).is_some()
        || selected
            .filter(other)
            .is_some_and(|step| is_live_place(document, step))
    {
        return None;
    }
    // A frozen step after the shared Place keeps what follows where it was.
    let shared = shared.filter(|&shared| {
        is_live_place(document, shared)
            && !steps
                .iter()
                .skip_while(|&&step| step != shared)
                .any(|&step| holds_frame(document, step))
    });
    let target = shared.map_or_else(
        || PlaceTarget::NewAfter(steps.iter().rev().nth(1).copied()),
        PlaceTarget::Edit,
    );
    Some((Some(own), target))
}

/// [`place_target`] of a model on its own.
fn chain_target(session: &Session, model: ObjectId) -> PlaceTarget {
    let document = session.editor().document();
    let steps = scene::steps_of(document, model);
    let is_place = |step: ObjectId| is_live_place(document, step);
    let shown = session
        .shown()
        .get(&model)
        .copied()
        .filter(|step| steps.contains(step));
    let selected = session.selected_step().filter(|step| steps.contains(step));
    if let Some(step) = shown.or(selected).filter(|&step| is_place(step)) {
        return PlaceTarget::Edit(step);
    }
    match (shown, steps.last().copied()) {
        (Some(shown), _) => PlaceTarget::NewAfter(Some(shown)),
        (None, Some(last)) if is_place(last) => PlaceTarget::Edit(last),
        (None, last) => PlaceTarget::NewAfter(last),
    }
}

/// What a command does to the placement of its objects.
pub(super) enum Transform {
    Move(DVec3),
    Turn(DMat3, Option<DVec3>),
    Scale(DVec3, Option<DVec3>),
    /// Each node its own motion, as it is drawn.
    Each(BTreeMap<ObjectId, Motion>),
}

/// A turn about a point, then a shift, both in plate coordinates.
#[derive(Debug, Clone, Copy)]
pub(super) struct Motion {
    pub(super) turn: DMat3,
    /// The point that the turn keeps still; `None` for the drawn pivot of the node.
    pub(super) centre: Option<DVec3>,
    pub(super) shift: DVec3,
}

impl Transform {
    pub(super) fn moving(params: &ParamValues) -> Result<Transform, CommandError> {
        Ok(Transform::Move(vector(params, "by")))
    }

    pub(super) fn turning(params: &ParamValues) -> Result<Transform, CommandError> {
        let by = turn_matrix(vector(params, "by"));
        Ok(Transform::Turn(by, centre(params)?))
    }

    pub(super) fn scaling(params: &ParamValues) -> Result<Transform, CommandError> {
        let factors = DVec3::from_array(["x", "y", "z"].map(|axis| number(params, axis, 1.0)));
        Ok(Transform::Scale(factors, centre(params)?))
    }
}

/// The `by` setting of a move or a turn.
pub(super) fn by_setting(ty: ParamType, help: &str) -> ParamDef {
    setting("by", "By", ty, None, help)
}

/// The `centre` setting of a turn or a scale: no numbers, or a point.
pub(super) fn centre_setting() -> ParamDef {
    let item = ParamType::Number {
        unit: Unit::Millimetre,
        min: f64::MIN,
        max: f64::MAX,
    };
    let ty = ParamType::List {
        item: Box::new(item),
        min_len: 0,
        max_len: 3,
    };
    setting(
        "centre",
        "Centre",
        ty,
        Some(Value::List(Vec::new())),
        "The point that stays still; empty for the centre of the objects.",
    )
}

/// The three factor settings of a scale.
pub(super) fn factor_settings() -> [ParamDef; 3] {
    [("x", "X"), ("y", "Y"), ("z", "Z")].map(|(id, label)| {
        let ty = ParamType::Number {
            unit: Unit::Dimensionless,
            min: 0.0001,
            max: 10000.0,
        };
        setting(
            id,
            label,
            ty,
            Some(Value::number(1.0)),
            "Factor along the axis.",
        )
    })
}

fn centre(params: &ParamValues) -> Result<Option<DVec3>, CommandError> {
    let Some(Value::List(items)) = params.get(&name("centre")) else {
        return Ok(None);
    };
    let numbers: Vec<f64> = items
        .iter()
        .filter_map(|item| match item {
            Value::Number { value, .. } => Some(*value),
            _ => None,
        })
        .collect();
    match numbers[..] {
        [] => Ok(None),
        [x, y, z] => Ok(Some(DVec3::new(x, y, z))),
        _ => Err(refusal(BAD_CENTRE)),
    }
}

fn vector(values: &ParamValues, setting: &str) -> DVec3 {
    match values.get(&name(setting)) {
        Some(Value::Point3(vector) | Value::Rotation(vector)) => *vector,
        _ => DVec3::ZERO,
    }
}

fn number(values: &ParamValues, setting: &str, default: f64) -> f64 {
    match values.get(&name(setting)) {
        Some(Value::Number { value, .. }) => *value,
        _ => default,
    }
}

/// The point that a turn or a scale of several `nodes` keeps still: the middle of the box around
/// the visible models that move with them, or around all of those models when every one is
/// hidden. `world_box` gives the box around a model, and `None` comes back when no model has one.
pub fn common_centre(
    document: &Document,
    nodes: &[ObjectId],
    mut world_box: impl FnMut(ObjectId) -> Option<Box3>,
) -> Option<DVec3> {
    let mut models = models_under(document, nodes);
    if models.iter().any(|&model| visible(document, model)) {
        models.retain(|&model| visible(document, model));
    }
    models
        .into_iter()
        .filter_map(&mut world_box)
        .reduce(Box3::union)
        .map(Box3::centre)
}

/// The models among `nodes` and everything that moves with them.
pub(super) fn models_under(document: &Document, nodes: &[ObjectId]) -> Vec<ObjectId> {
    let mut waiting = nodes.to_vec();
    let mut models = Vec::new();
    while let Some(node) = waiting.pop() {
        waiting.extend(scene::members(document, Some(node)));
        if document
            .object(node)
            .is_some_and(|object| is_kind(object, MODEL))
        {
            models.push(node);
        }
    }
    models
}

/// [`common_centre`] of the models as `shapes` holds them.
pub(super) fn centre_of(
    shapes: &dyn Shapes,
    document: &Document,
    nodes: &[ObjectId],
) -> Option<DVec3> {
    common_centre(document, nodes, |model| shapes.world_box(model))
}

/// Where the placement settings of one node are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Record {
    /// A group or an existing Place step.
    Existing(ObjectId),
    /// A new Place step.
    New {
        /// The model that gets the step.
        model: ObjectId,
        /// The step it follows, or `None` when it goes first.
        after: Option<ObjectId>,
    },
}

/// The placement of one node as it is before a move, turn or scale. The settings are in the
/// coordinates of its parent; `start` takes those to the plate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// Where the settings are written. For a model with copies, the Place its copies share.
    pub record: Record,
    /// The own Place of a model with copies, which takes the position and the turn about the
    /// vertical; the settings here are those of both steps taken together.
    pub own: Option<ObjectId>,
    /// The pivot in its own coordinates.
    pub pivot: DVec3,
    /// Where the node stands in its parent, which applies after its settings.
    pub start: DAffine3,
    /// The pivot in the parent's coordinates, before the move.
    pub at: DVec3,
    /// The move setting, in millimetres.
    pub moved: DVec3,
    /// The turn about X, then Y, then Z, in radians.
    pub turn: DVec3,
    /// The factors: one for a group, three for a Place.
    pub scale: DVec3,
    /// Takes a point of the parent's coordinates as these settings leave it to where it is drawn
    /// on the plate, which the steps between them and the shown one change.
    pub carried: DAffine3,
    /// The turn from the axes of these settings to those of the plate, with what those steps
    /// turn: a turn by `t` here is seen as `seen * t * seen.transpose()`.
    pub seen: DMat3,
    /// The own axes of the shape as it is drawn, along which it scales.
    pub axes: DMat3,
}

impl Placed {
    /// Adds the shift `by`, in plate coordinates, to the move setting.
    fn shift(&mut self, by: DVec3) {
        self.moved += self.start.matrix3.inverse() * by;
    }
}

/// A frame that the settings of a placement are given in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceFrame {
    /// The frame this group or model starts from.
    Start(ObjectId),
    /// The frame of this model's shape before this step.
    Before(ObjectId, ObjectId),
    /// The frame of this model's shape after its last step.
    End(ObjectId),
    /// The frame this group passes on to what is attached to it.
    Passed(ObjectId),
}

/// Whether `step` is on and frozen, so that no earlier step moves what comes after it.
fn holds_frame(document: &Document, step: ObjectId) -> bool {
    is_on(document, step)
        && document
            .object(step)
            .is_some_and(|object| object.value(&name("frozen")) == Some(&Value::Bool(true)))
}

/// How far, in millimetres, the supports of `model` raise it as it is drawn: not at all while a
/// step before the ones that stand it on supports is shown.
pub(super) fn lift_mm(session: &Session, model: ObjectId) -> f64 {
    let document = session.editor().document();
    let steps = scene::steps_of(document, model);
    let shown = session
        .shown()
        .get(&model)
        .and_then(|shown| steps.iter().position(|step| step == shown));
    let stands =
        |&step: &ObjectId| scene::stands_on_supports(document, step) && is_on(document, step);
    match shown {
        Some(at) if !steps[..=at].iter().any(stands) => 0.0,
        _ => scene::lift_mm(document, model),
    }
}

/// How the settings of `record`, a Place step of `model`, are drawn: `carried`, `seen` and `axes`
/// of [`Placed`].
fn seen_through(
    session: &Session,
    model: ObjectId,
    record: Record,
    frame_of: impl Fn(PlaceFrame) -> DAffine3,
) -> (DAffine3, DMat3, DMat3) {
    let start = frame_of(PlaceFrame::Start(model));
    let document = session.editor().document();
    let steps = scene::steps_of(document, model);
    // How many steps have run once `step`, or none, has.
    let run = |step: Option<ObjectId>| {
        step.and_then(|step| steps.iter().position(|&known| known == step))
            .map_or(0, |index| index + 1)
    };
    let frame = |run: usize| {
        frame_of(steps.get(run).map_or(PlaceFrame::End(model), |&next| {
            PlaceFrame::Before(model, next)
        }))
    };
    let edited = run(match record {
        Record::Existing(step) => Some(step),
        Record::New { after, .. } => after,
    });
    // The model is drawn as its shown step leaves it, else as its last one does.
    let shown = session
        .shown()
        .get(&model)
        .map_or(steps.len(), |&step| run(Some(step)));
    let (after, drawn) = (frame(edited), frame(shown));
    let held = steps
        .get(edited..shown)
        .is_some_and(|later| later.iter().any(|&step| holds_frame(document, step)));
    let seen = if held {
        turn_of(start.matrix3)
    } else {
        turn_of(drawn.matrix3) * turn_of(after.matrix3).transpose() * turn_of(start.matrix3)
    };
    let lift = DAffine3::from_translation(DVec3::Z * lift_mm(session, model));
    (
        lift * drawn * after.inverse() * start,
        seen,
        turn_of(drawn.matrix3),
    )
}

/// What a move, turn or scale of `node`, a model or a group, starts from: the record it writes
/// and the settings there now. `frame_of` reads the frame the record works in.
pub fn placed(
    session: &Session,
    node: ObjectId,
    frame_of: impl Fn(PlaceFrame) -> DAffine3,
) -> Placed {
    let document = session.editor().document();
    let is_group = document
        .object(node)
        .is_some_and(|object| is_kind(object, GROUP));
    let split = if is_group {
        None
    } else {
        split_target(session, node)
    };
    let own = split.and_then(|(own, _)| own);
    let (record, frame) = if is_group {
        (Record::Existing(node), PlaceFrame::Start(node))
    } else {
        match split.map_or_else(|| chain_target(session, node), |(_, shared)| shared) {
            PlaceTarget::Edit(step) => (Record::Existing(step), PlaceFrame::Before(node, step)),
            PlaceTarget::NewAfter(after) => {
                let steps = scene::steps_of(document, node);
                let next = after
                    .and_then(|after| steps.iter().position(|&step| step == after))
                    .map_or(0, |index| index + 1);
                let frame = match steps.get(next) {
                    Some(&next) => PlaceFrame::Before(node, next),
                    None => PlaceFrame::End(node),
                };
                (Record::New { model: node, after }, frame)
            }
        }
    };
    let values = match record {
        Record::Existing(id) => document.object(id).map(|object| object.values()),
        Record::New { .. } => None,
    };
    let (pivot, moved, turn, scale) = match values {
        Some(values) => {
            let scale = if is_group {
                DVec3::splat(number(values, "scale", 1.0))
            } else {
                DVec3::from_array(FACTORS.map(|factor| number(values, factor, 1.0)))
            };
            (
                vector(values, "pivot"),
                vector(values, "move"),
                vector(values, "turn"),
                scale,
            )
        }
        None => {
            // A new Place turns and scales about the middle of the imported mesh's box.
            let import = scene::steps_of(document, node).first().copied();
            let pivot = import
                .and_then(|step| document.object(step))
                .map_or(DVec3::ZERO, |step| vector(step.values(), "reference_point"));
            (pivot, DVec3::ZERO, DVec3::ZERO, DVec3::ONE)
        }
    };
    let start = frame_of(PlaceFrame::Start(node));
    let local = start.inverse();
    let at = local.transform_point3(frame_of(frame).transform_point3(pivot));
    // The own Place turns about where the shared one puts the pivot, so the
    // two read as one Place: the turns add, and the pivot ends where the last step leaves it.
    let (moved, turn) = match own.and_then(|own| document.object(own)) {
        Some(object) => {
            let further = vector(object.values(), "turn");
            (
                local.transform_point3(frame_of(PlaceFrame::End(node)).transform_point3(pivot))
                    - at,
                turn_angles(turn_matrix(further) * turn_matrix(turn), turn + further),
            )
        }
        None => (moved, turn),
    };
    // Nothing runs after the settings of a group.
    let (carried, seen, axes) = if is_group {
        let axes = turn_of(frame_of(PlaceFrame::Passed(node)).matrix3);
        (start, turn_of(start.matrix3), axes)
    } else {
        let last = own.map_or(record, Record::Existing);
        seen_through(session, node, last, frame_of)
    };
    Placed {
        record,
        own,
        pivot,
        start,
        at,
        moved,
        turn,
        scale,
        carried,
        seen,
        axes,
    }
}

/// What `node` starts from, as the shapes of a command have it.
pub(super) fn placed_now(context: &CommandContext<'_>, node: ObjectId) -> Placed {
    let shapes = context.shapes();
    placed(context.session(), node, |frame| match frame {
        PlaceFrame::Start(node) => shapes.start_frame(node),
        PlaceFrame::Before(model, step) => shapes.frame_before(model, step),
        PlaceFrame::End(model) => shapes.end_frame(model),
        PlaceFrame::Passed(node) => shapes.passed_frame(node),
    })
}

/// Changes of a setting up to this, in millimetres, radians or as a factor, are rounding.
const SAME: f64 = 1e-9;

/// The settings of the two Places of a model that is split, before a change.
struct Pair {
    /// The own Place, or `None` when the model needs a new one.
    own: Option<ObjectId>,
    own_move: DVec3,
    own_turn: DVec3,
    shared_move: DVec3,
    shared_turn: DVec3,
    /// Whether what is up on the plate for this model, and by how much, is so for every copy, so
    /// that a height or a tilt written to the shared Place changes them all alike.
    level: bool,
}

impl Pair {
    fn of(
        document: &Document,
        node: ObjectId,
        now: &Placed,
        start_of: impl Fn(ObjectId) -> DAffine3,
    ) -> Option<Pair> {
        let own = now.own;
        if own.is_none() && !is_supported(document, node) {
            return None;
        }
        let values = |id| document.object(id).map(|object| object.values());
        let shared = match now.record {
            Record::Existing(id) => values(id),
            Record::New { .. } => None,
        };
        let read = |setting| shared.map_or(DVec3::ZERO, |values| vector(values, setting));
        let read_own = |setting| {
            own.and_then(values)
                .map_or(DVec3::ZERO, |values| vector(values, setting))
        };
        let up = now.start.matrix3.inverse() * DVec3::Z;
        let level = copies::set_of(document, node)
            .into_iter()
            .all(|copy| (start_of(copy).matrix3 * up).abs_diff_eq(DVec3::Z, SAME));
        Some(Pair {
            own,
            own_move: read_own("move"),
            own_turn: read_own("turn"),
            shared_move: read("move"),
            shared_turn: read("turn"),
            level,
        })
    }

    /// The settings to write to the own and to the shared Place so that together they go from
    /// `was` to `now`. Only those that change are given.
    fn settings(&self, was: &Placed, now: &Placed) -> (ParamValues, ParamValues) {
        let (mut own, mut shared) = (ParamValues::new(), ParamValues::new());
        let by = now.moved - was.moved;
        // What keeps the height goes to the own Place; the height too where the shared one would
        // not raise every copy by it. Either Place may come after the supports, which are made
        // for the height and tilt it gives.
        let across = if self.level {
            let plate = was.start.matrix3 * by;
            was.start.matrix3.inverse() * plate.truncate().extend(0.0)
        } else {
            by
        };
        let up = by - across;
        if across.abs().max_element() > SAME {
            own.insert(name("move"), Value::Point3(self.own_move + across));
        }
        if up.abs().max_element() > SAME {
            shared.insert(name("move"), Value::Point3(self.shared_move + up));
        }
        let turned = !now.turn.abs_diff_eq(was.turn, SAME);
        let own_turn = turn_matrix(self.own_turn);
        // Under a tilted parent the vertical of the plate is no axis of the settings, nor is it
        // one of the shared Place once the own Place tilts, and copies that stand differently take
        // a tilt each on its own.
        let own_tilts = !(own_turn * DVec3::Z).abs_diff_eq(DVec3::Z, SAME);
        if turned && (!keeps_upright(was.start) || own_tilts || !self.level) {
            // The own Place takes a turn about the vertical whole, and any other where the shared
            // one would not tilt every copy by it; else the shared one does.
            let change = turn_matrix(now.turn) * turn_matrix(was.turn).transpose();
            let parent = turn_of(was.start.matrix3);
            let about_vertical =
                (parent * change * parent.transpose() * DVec3::Z).abs_diff_eq(DVec3::Z, SAME);
            if about_vertical || !self.level {
                let to = turn_angles(change * own_turn, self.own_turn);
                own.insert(name("turn"), Value::Rotation(to));
            } else {
                let shared_turn = turn_matrix(self.shared_turn);
                let to = own_turn.transpose() * change * own_turn * shared_turn;
                let to = turn_angles(to, self.shared_turn);
                shared.insert(name("turn"), Value::Rotation(to));
            }
        } else if turned {
            let about_vertical = DVec3::new(0.0, 0.0, now.turn.z - self.shared_turn.z);
            own.insert(name("turn"), Value::Rotation(about_vertical));
            let tilt = DVec3::new(now.turn.x, now.turn.y, self.shared_turn.z);
            if !tilt.abs_diff_eq(self.shared_turn, SAME) {
                shared.insert(name("turn"), Value::Rotation(tilt));
            }
        }
        if !now.scale.abs_diff_eq(was.scale, SAME) {
            for (factor, value) in FACTORS.iter().zip(now.scale.to_array()) {
                shared.insert(name(factor), Value::number(value));
            }
        }
        (own, shared)
    }
}

/// Turns the settings of `now` by `by` about `centre`, or about the drawn pivot. The turn and its
/// centre are those of the model as it is drawn, which later steps have turned and moved.
fn turn_placed(now: &mut Placed, by: DMat3, centre: Option<DVec3>) {
    let drawn = now.carried.transform_point3(now.at + now.moved);
    let centre = centre.unwrap_or(drawn);
    let own = now.seen.transpose() * by * now.seen;
    now.turn = turn_angles(own * turn_matrix(now.turn), now.turn);
    now.shift(centre + by * (drawn - centre) - drawn);
}

/// Puts a new Place with the settings `values` after the last step of `model`, as its own. It
/// goes after an own Place that is off or frozen, which [`scene::insert_step`] would keep last.
pub(super) fn append_own(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    pivot: DVec3,
    mut values: ParamValues,
) -> Result<(), CommandError> {
    let last = scene::steps_of(edit.document(), model).last().copied();
    values.insert(name("pivot"), Value::Point3(pivot));
    values.insert(name("input"), Value::Ref(last));
    let kind = KindId::parse(PLACE).expect("a built-in kind id is valid");
    let step = edit.insert(&kind, values)?;
    edit.set(model, &name("last"), Value::Ref(Some(step)))?;
    Ok(())
}

/// Moves every model and group that stands on `plate` by `by`, in plate coordinates. What hangs on
/// one of them goes along with it.
pub(crate) fn shift_on_plate(
    context: &mut CommandContext<'_>,
    plate: ObjectId,
    by: DVec3,
) -> Result<(), CommandError> {
    let document = context.session().editor().document();
    let mut nodes = scene::members(document, None);
    nodes.retain(|&node| link(document, node, "plate") == Some(plate));
    let motion = Motion {
        turn: DMat3::IDENTITY,
        centre: None,
        shift: by,
    };
    let motions = nodes.iter().map(|&node| (node, motion)).collect();
    transform(context, &nodes, &[], &Transform::Each(motions))
}

/// Moves, turns or scales `nodes`, none of which moves with another of them. The cutters of what
/// moves go along, except those under `meant`, the nodes that the person moves.
pub(super) fn transform(
    context: &mut CommandContext<'_>,
    nodes: &[ObjectId],
    meant: &[ObjectId],
    how: &Transform,
) -> Result<(), CommandError> {
    transform_keeping(context, nodes, meant, how, &BTreeSet::new())
}

/// [`transform`], after which each of `resting` that is turned or scaled is set to the height it
/// rests at.
pub(super) fn transform_keeping(
    context: &mut CommandContext<'_>,
    nodes: &[ObjectId],
    meant: &[ObjectId],
    how: &Transform,
    resting: &BTreeSet<ObjectId>,
) -> Result<(), CommandError> {
    let document = context.session().editor().document();
    let groups: BTreeSet<ObjectId> = nodes
        .iter()
        .copied()
        .filter(|&node| {
            document
                .object(node)
                .is_some_and(|object| is_kind(object, GROUP))
        })
        .collect();
    if let Transform::Scale(factors, _) = how
        && !groups.is_empty()
        && (factors.x != factors.y || factors.y != factors.z)
    {
        return Err(refusal(UNEVEN_GROUP));
    }
    // An attached model takes its place and turn from its parent.
    if !matches!(how, Transform::Scale(..)) && nodes.iter().any(|&node| is_attached(document, node))
    {
        return Err(refusal(ATTACHED));
    }
    let placed: Vec<(ObjectId, Placed, Option<Pair>)> = nodes
        .iter()
        .map(|&node| {
            let now = placed_now(context, node);
            let start_of = |copy| context.shapes().start_frame(copy);
            (node, now, Pair::of(document, node, &now, start_of))
        })
        .collect();
    // A turn or scale that names no centre takes one object about its own pivot and several about
    // the middle of the box around them, which only then is worked out.
    let common = match how {
        Transform::Turn(_, None) | Transform::Scale(_, None) if placed.len() > 1 => {
            centre_of(context.shapes(), document, nodes)
        }
        _ => None,
    };
    // Worked out ahead of the edit, which reads the shapes as they are.
    let placed = placed
        .into_iter()
        .map(|(node, was, pair)| {
            let mut now = was;
            // How the change moves the node as it is drawn, for a turn or a scale.
            let drawn = was.carried.transform_point3(was.at + was.moved);
            let by = match *how {
                Transform::Move(by) => {
                    now.shift(by);
                    None
                }
                Transform::Turn(by, centre) => {
                    let centre = centre.or(common).unwrap_or(drawn);
                    turn_placed(&mut now, by, Some(centre));
                    let turn = DAffine3::from_mat3(by);
                    Some(
                        DAffine3::from_translation(centre)
                            * turn
                            * DAffine3::from_translation(-centre),
                    )
                }
                Transform::Scale(factors, centre) => {
                    let centre = centre.or(common).unwrap_or(drawn);
                    let to = centre + factors * (drawn - centre);
                    now.scale *= factors;
                    now.shift(to - drawn);
                    let along = was.axes * DMat3::from_diagonal(factors) * was.axes.transpose();
                    Some(
                        DAffine3::from_translation(to)
                            * DAffine3::from_mat3(along)
                            * DAffine3::from_translation(-drawn),
                    )
                }
                Transform::Each(ref motions) => {
                    if let Some(motion) = motions.get(&node) {
                        if motion.turn != DMat3::IDENTITY {
                            turn_placed(&mut now, motion.turn, motion.centre);
                        }
                        now.shift(motion.shift);
                    }
                    None
                }
            };
            if let Some(by) = by.filter(|_| resting.contains(&node))
                && let Some(height) = lowest(context, node, by)?
            {
                now.shift(DVec3::new(0.0, 0.0, -height));
            }
            Ok((node, was, now, pair))
        })
        .collect::<Result<Vec<_>, CommandError>>()?;
    let shown: Vec<bool> = nodes
        .iter()
        .map(|node| context.session().shown().contains_key(node))
        .collect();
    let mut done = BTreeSet::new();
    // Copies share a new Place too: one is put in, after the step they all have.
    let mut added = BTreeSet::new();
    let cutters = Cutters::of(context);
    let meant = models_under(document, meant).into_iter().collect();
    let (made, said) = context.edit(|edit| {
        let mut made = Vec::new();
        for ((node, was, now, pair), shown) in placed.into_iter().zip(shown) {
            let is_group = groups.contains(&node);
            let values = match &pair {
                Some(pair) => {
                    let (own, shared) = pair.settings(&was, &now);
                    match pair.own {
                        Some(place) => {
                            for (setting, value) in own {
                                edit.set(place, &setting, value)?;
                            }
                        }
                        None if !own.is_empty() => append_own(edit, node, now.pivot, own)?,
                        None => {}
                    }
                    shared
                }
                None => {
                    let mut values = ParamValues::from([
                        (name("move"), Value::Point3(now.moved)),
                        (name("turn"), Value::Rotation(now.turn)),
                    ]);
                    if is_group {
                        values.insert(name("scale"), Value::number(now.scale.x));
                    } else {
                        for (factor, value) in FACTORS.iter().zip(now.scale.to_array()) {
                            values.insert(name(factor), Value::number(value));
                        }
                    }
                    values
                }
            };
            match now.record {
                Record::Existing(id) => {
                    // A step two models share changes once.
                    if done.insert(id) {
                        for (setting, value) in values {
                            edit.set(id, &setting, value)?;
                        }
                    }
                }
                Record::New { model, after } => {
                    if pair.is_some() && (values.is_empty() || !added.insert(after)) {
                        continue;
                    }
                    let mut values = values;
                    values.insert(name("pivot"), Value::Point3(now.pivot));
                    let kind = KindId::parse(PLACE).expect("a built-in kind id is valid");
                    let step = edit.insert(&kind, values)?;
                    scene::insert_step(edit, model, step, after)?;
                    // A model that shows a step goes on to show the new one, so the result of
                    // the command is seen and the next run changes the same step.
                    if shown && pair.is_none() {
                        made.push((model, step));
                    }
                }
            }
        }
        let said = cutters.keep(edit, &meant)?;
        Ok((made, said))
    })?;
    if let Some(said) = said {
        context.say(said);
    }
    for (model, step) in made {
        context.show_step(model, Some(step));
    }
    Ok(())
}
