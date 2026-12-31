// SPDX-License-Identifier: AGPL-3.0-only
//! The support that a click or a release under the pointer would make, worked out on a worker and
//! shown before the edit is made.

use std::sync::Arc;

use glam::{DAffine3, DVec3};
use vulcan_geom::surface::SurfaceCache;
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::eval::MeshSource;
use vulcan_graph::frames::{turn_matrix, turn_of, yaw_of};
use vulcan_graph::scene::{self, PLACE};
use vulcan_graph::step::{StepCall, StepError, StepType, Work};
use vulcan_graph::{
    Bodies, Body, BodyRole, Item, Message, ObjectId, ParamValues, Supports, Value,
    built_in_name as name, copies,
};
use vulcan_io::MeshStore;
use vulcan_ops::edit_supports::{EditSupportsStep, try_edit};
use vulcan_ops::supports::{SupportsStep, support_type};
use vulcan_profile::Kind;
use vulcan_support::fins::SHORTEST_DRAWN_MM;
use vulcan_support::pick::FinPart;
use vulcan_support::{Shape, SupportType};
use vulcan_task::{Cancelled, Queue, TaskContext, TaskEnd};

use crate::command::plain;
use crate::engine::Engine;
use crate::ghosts::Latest;
use crate::problems::message;
use crate::profiles::lock;
use crate::slice::mesh_of;

/// How far past [`SHORTEST_DRAWN_MM`] the fin shown before the first click reaches, millimetres,
/// so that rounding does not leave it too short to stand.
const SHOWN_PAST_MM: f64 = 0.001;

/// The part of a ray's direction that points up or down below which the ray runs too flat for the
/// level plane to tell where the pointer goes: that of a ray about 15 degrees from level.
const FLAT_RAY: f64 = 0.25;

/// How far past a face a ray starts to meet the next one, millimetres.
const PAST_MM: f64 = 1e-3;

#[cfg(test)]
pub(super) mod tests;

/// A cross-section that the models are seen through, in world millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CutAway {
    /// Points to the side that is cut away; need not be a unit vector.
    pub normal: DVec3,
    /// A point of the plane.
    pub at: DVec3,
    /// Keeps only this much under the plane, in millimetres; `None` keeps the whole side.
    pub slab_mm: Option<f64>,
}

impl CutAway {
    /// How far the point `at` lies past the plane, and how far past the far side of the slab,
    /// millimetres; above 0 where it is cut away. Without a slab the second is below 0 everywhere.
    pub fn beyond(&self, at: DVec3) -> [f64; 2] {
        let past = (at - self.at).dot(self.normal.normalize());
        [past, self.slab_mm.map_or(-1.0, |slab| -past - slab)]
    }

    /// The stretch of the ray from `from` along `direction` that is kept, as distances in
    /// lengths of `direction`; `None` when the ray passes through nothing that is kept.
    pub fn kept(&self, from: DVec3, direction: DVec3) -> Option<(f64, f64)> {
        let (start, next) = (self.beyond(from), self.beyond(from + direction));
        let (mut enters, mut leaves) = (0.0_f64, f64::INFINITY);
        for side in 0..2 {
            let rate = next[side] - start[side];
            if rate < 0.0 {
                enters = enters.max(-start[side] / rate);
            } else if rate > 0.0 {
                leaves = leaves.min(-start[side] / rate);
            } else if start[side] > 0.0 {
                return None;
            }
        }
        (enters <= leaves).then_some((enters, leaves))
    }
}

/// What a ghost is asked for. The pointer is a ray in world coordinates, millimetres.
#[derive(Debug, Clone, PartialEq)]
pub enum GhostAsk {
    /// A new support with its tip where the ray meets the model.
    Add {
        /// Where the ray starts.
        from: DVec3,
        /// Which way it goes.
        direction: DVec3,
        /// The name of the support type.
        type_name: String,
        /// The way the support goes down.
        shape: Shape,
        /// How far an angled trunk leans from the vertical, radians.
        lean: f64,
        /// The cross-section the pointer looks through, if there is one.
        cut: Option<CutAway>,
    },
    /// The support of the tip at `spot` with that tip where the ray meets the model.
    MoveTip {
        /// A tip of the support.
        spot: Spot,
        /// Where the ray starts.
        from: DVec3,
        /// Which way it goes.
        direction: DVec3,
        /// The cross-section the pointer looks through, if there is one.
        cut: Option<CutAway>,
    },
    /// The support of the tip at `spot` with its foot at `to`.
    MoveFoot {
        /// A tip of the support.
        spot: Spot,
        /// A point on the plate, world millimetres.
        to: DVec3,
    },
    /// A new fin from `first` to where the ray meets the model. Without `first`, the shortest fin
    /// that can be drawn, from where the ray meets the model along the plate's X axis, or along
    /// another level axis where the surface ends first. Where the surface holds none, both ends are
    /// that place.
    AddFin {
        /// The place of the first click, once there is one.
        first: Option<Spot>,
        /// Where the ray starts.
        from: DVec3,
        /// Which way it goes.
        direction: DVec3,
        /// The name of the support type.
        type_name: String,
        /// The cross-section the pointer looks through, if there is one.
        cut: Option<CutAway>,
    },
    /// A fin with the end `part` where the ray meets the model; or, taken by its middle, with both
    /// ends shifted level by the way the pointer went and put on the nearest surface above or
    /// below.
    MoveFin {
        /// The two ends of the fin.
        ends: [Spot; 2],
        /// Where it is taken.
        part: FinPart,
        /// Where it was taken, world millimetres.
        grabbed_at: DVec3,
        /// Where the ray starts.
        from: DVec3,
        /// Which way it goes.
        direction: DVec3,
        /// The cross-section the pointer looks through when it drags an end, if there is one.
        cut: Option<CutAway>,
    },
}

/// The answer to a [`GhostAsk`].
#[derive(Debug, Clone, PartialEq)]
pub struct Ghost {
    /// What was asked.
    pub ask: GhostAsk,
    /// What a click or a release would add to the list of edits; none where the ray meets no
    /// model.
    pub edit: Option<Item>,
    /// The mesh of the supports the edit changes and what takes it to the plate, or why there is
    /// none.
    pub made: Result<(Arc<Mesh>, DAffine3), Message>,
}

/// The ghost of the open project. One is worked out at a time, and only the newest ask waits.
#[derive(Default)]
pub(crate) struct Ghosts {
    model: Option<ObjectId>,
    shown: Option<Arc<Ghost>>,
    latest: Latest<GhostAsk, Option<Ghost>>,
    surfaces: Arc<SurfaceCache>,
}

impl Ghosts {
    /// Forgets the ghost and what was asked, and stops the work under way.
    pub(crate) fn clear(&mut self) {
        *self = Ghosts {
            surfaces: Arc::clone(&self.surfaces),
            ..Ghosts::default()
        };
    }
}

/// A model as it is shown, for work on a worker.
pub(super) struct Shown {
    parts: Vec<(MeshSource, DAffine3)>,
    supports: Option<Supports>,
    frame: DAffine3,
    meshes: Arc<MeshStore>,
    surfaces: Arc<SurfaceCache>,
}

impl Shown {
    /// The parts of the model as bodies, read on a worker; none when a mesh cannot be read.
    pub(super) fn load(&self) -> Option<Bodies> {
        let bodies = self
            .parts
            .iter()
            .map(|(source, placement)| {
                Some(Body {
                    mesh: mesh_of(source, &self.meshes).ok()?,
                    placement: *placement,
                    role: BodyRole::Part,
                    skin: None,
                })
            })
            .collect::<Option<_>>()?;
        Some(Bodies {
            bodies,
            spare: Vec::new(),
            supports: self.supports.clone(),
            frame: self.frame,
        })
    }

    /// Where the ray first meets `bodies`, the parts of this model: the point in world
    /// millimetres and the spot it is. Through a cross-section `cut` only what is left of the
    /// parts is met, and nothing where the face of the cut is in the way.
    pub(super) fn hit(
        &self,
        bodies: &Bodies,
        from: DVec3,
        direction: DVec3,
        cut: Option<CutAway>,
        task: &TaskContext,
    ) -> Result<Option<(DVec3, Spot)>, Cancelled> {
        let direction = direction.normalize();
        let kept = match cut {
            Some(cut) => cut.kept(from, direction),
            None => Some((0.0, f64::INFINITY)),
        };
        let Some((enters, leaves)) = kept else {
            return Ok(None);
        };
        // A ray that starts in what is cut away is followed from where it leaves it.
        let opened = enters > 0.0;
        let from = from + direction * enters;
        let mut nearest: Option<(f64, DVec3, u32)> = None;
        for body in &bodies.bodies {
            let tree = self.surfaces.of(&body.mesh, task)?;
            let inverse = body.placement.inverse();
            let along = inverse.transform_vector3(direction);
            let found = tree.first_hit(
                &body.mesh,
                inverse.transform_point3(from),
                along,
                f64::INFINITY,
            );
            let Some(found) = found else {
                continue;
            };
            // A millimetre of the ray is this long in the mesh's coordinates.
            let distance = found.distance_mm / along.length();
            if nearest.is_none_or(|(best, ..)| distance < best) {
                // A normal goes by the inverse transpose, which keeps it square to its face.
                let normal = inverse.matrix3.transpose() * found.normal;
                nearest = Some((distance, normal.normalize_or_zero(), found.origin));
            }
        }
        // Past what is kept nothing is left. A surface met from behind just after the ray leaves
        // what is cut away lies behind the face of the cut.
        let nearest = nearest.filter(|&(distance, normal, _)| {
            distance <= leaves - enters && !(opened && normal.dot(direction) > 0.0)
        });
        Ok(nearest.map(|(distance, normal, origin)| {
            let at = from + direction * distance;
            (at, self.spot_at(at, normal, origin))
        }))
    }

    /// The spot of the place `at` of the parts as shown, whose face has the outward `normal` and
    /// the number `origin`.
    fn spot_at(&self, at: DVec3, normal: DVec3, origin: u32) -> Spot {
        let frame = self.to_shown();
        Spot {
            at: frame.inverse().transform_point3(at),
            facing: (frame.matrix3.transpose() * normal).normalize_or_zero(),
            origin,
        }
    }

    /// The spot of the surface of `bodies` above the plate that lies straight above or below
    /// `near`, a point in world millimetres, and is nearest to its height.
    fn upright(
        &self,
        bodies: &Bodies,
        near: DVec3,
        task: &TaskContext,
    ) -> Result<Option<Spot>, Cancelled> {
        let mut nearest: Option<(f64, DVec3, DVec3, u32)> = None;
        for body in &bodies.bodies {
            let tree = self.surfaces.of(&body.mesh, task)?;
            let inverse = body.placement.inverse();
            let along = inverse.transform_vector3(DVec3::Z);
            let mut from = near.with_z(0.0);
            while let Some(found) = tree.first_hit(
                &body.mesh,
                inverse.transform_point3(from),
                along,
                f64::INFINITY,
            ) {
                // A millimetre of the ray is this long in the mesh's coordinates.
                let at = from + DVec3::Z * (found.distance_mm / along.length());
                let off = (at.z - near.z).abs();
                if nearest.is_none_or(|(best, ..)| off < best) {
                    let normal = (inverse.matrix3.transpose() * found.normal).normalize_or_zero();
                    nearest = Some((off, at, normal, found.origin));
                }
                from.z = at.z + PAST_MM;
            }
        }
        Ok(nearest.map(|(_, at, normal, origin)| self.spot_at(at, normal, origin)))
    }

    /// From imported coordinates to the world, as the model is shown: supports hold it raised by
    /// their lift, which the frame leaves out.
    fn to_shown(&self) -> DAffine3 {
        let lift_mm = self
            .supports
            .as_ref()
            .map_or(0.0, |supports| supports.set.base.lift_mm);
        DAffine3::from_translation(DVec3::Z * f64::from(lift_mm)) * self.frame
    }
}

impl Engine {
    /// Asks for the ghost of `model`; `None` takes the ghost away. While one is worked out, only
    /// the newest ask waits, and the last ghost stays.
    pub fn ask_ghost(&mut self, model: ObjectId, ask: Option<GhostAsk>) {
        if ask.is_none() || self.ghosts.model != Some(model) {
            self.ghosts.clear();
        }
        self.ghosts.model = Some(model);
        self.ghosts.latest.ask(ask);
        self.start_ghost();
    }

    /// The last ghost worked out.
    pub fn ghost(&self) -> Option<Arc<Ghost>> {
        self.ghosts.shown.clone()
    }

    /// Takes in a ghost that is ready and starts the next. True when the ghost has changed.
    pub(crate) fn poll_ghost(&mut self) -> bool {
        let Some(end) = self.ghosts.latest.ended() else {
            return false;
        };
        let changed = match end {
            TaskEnd::Done(Some(ghost)) => {
                self.ghosts.shown = Some(Arc::new(ghost));
                true
            }
            TaskEnd::Done(None) | TaskEnd::Cancelled | TaskEnd::Panicked(_) => false,
        };
        self.start_ghost();
        changed
    }

    /// What a worker needs of `model` as it is shown.
    pub(super) fn shown_model(&self, model: ObjectId) -> Result<Shown, Message> {
        let parts = self.evaluator().parts(model, None)?;
        Ok(Shown {
            parts: parts
                .into_iter()
                .filter(|part| part.role == BodyRole::Part)
                .map(|part| (part.mesh, part.placement))
                .collect(),
            supports: self.evaluator().supports(model, None)?,
            frame: self.evaluator().frames().end(model),
            meshes: Arc::clone(&self.meshes),
            surfaces: Arc::clone(&self.ghosts.surfaces),
        })
    }

    /// Starts on the ask that waits, when no ghost is being worked out.
    fn start_ghost(&mut self) {
        let (Some(model), Some(ask)) = (self.ghosts.model, self.ghosts.latest.due()) else {
            return;
        };
        let shown = match self.shown_model(model) {
            Ok(shown) => shown,
            Err(why) => {
                self.ghosts.shown = Some(Arc::new(Ghost {
                    ask,
                    edit: None,
                    made: Err(why),
                }));
                return;
            }
        };
        let size = match &ask {
            GhostAsk::Add { type_name, .. } | GhostAsk::AddFin { type_name, .. } => {
                self.saved_type(type_name)
            }
            GhostAsk::MoveTip { .. } | GhostAsk::MoveFoot { .. } | GhostAsk::MoveFin { .. } => None,
        };
        let to_plate = self.support_coordinates(model);
        let task = self
            .pool()
            .submit(Queue::LivePreview, "engine.ghost", move |task| {
                work(&shown, ask, size, to_plate, task).ok()
            });
        self.ghosts.latest.run(task);
    }

    /// The saved or built-in support type called `wanted`, which the command that adds a support
    /// copies into its step when the supports have none of that name.
    fn saved_type(&self, wanted: &str) -> Option<SupportType> {
        let mut values = lock(&self.library)
            .get(Kind::SupportType, wanted)?
            .values
            .clone();
        values.insert(name("name"), Value::Text(wanted.to_owned()));
        let item = new_item(&SupportsStep, "types", "type", &values);
        Some(support_type(&item.values))
    }

    /// From the coordinates a first Supports step of `model` would work in to the plate: all of
    /// the placement but the sideways position and the turn about the vertical, which the model's
    /// own Place keeps once the model has supports, and, under a tilted parent, the rest of that
    /// turn's tilt, which the step receives.
    fn support_coordinates(&self, model: ObjectId) -> DAffine3 {
        let document = self.session().editor().document();
        let frames = self.evaluator().frames();
        let end = frames.end(model);
        let sideways = |frame: DAffine3| frame.translation.with_z(0.0);
        if let Some(own) = copies::own_place(document, model) {
            let before = frames.before(model, own);
            return end * before.inverse() * DAffine3::from_translation(sideways(before));
        }
        // The turn about the vertical of the last Place that is on goes to the own Place.
        let turn = scene::steps_of(document, model)
            .into_iter()
            .rev()
            .filter_map(|step| document.object(step))
            .find(|step| {
                step.kind().to_string() == PLACE
                    && step.value(&name("on")) != Some(&Value::Bool(false))
            })
            .and_then(|step| match step.value(&name("turn")) {
                Some(Value::Rotation(angles)) => Some(angles.z),
                _ => None,
            })
            .unwrap_or(0.0);
        let parent = turn_of(frames.start(model).matrix3);
        let own = parent * turn_matrix(DVec3::new(0.0, 0.0, turn)) * parent.transpose();
        let back = yaw_of(own).transpose();
        let step = DAffine3 {
            matrix3: back * end.matrix3,
            translation: DVec3::Z * end.translation.z,
        };
        end * step.inverse()
    }
}

/// A new item of the kind `kind` of the list `setting` of `step`, with `values`.
fn new_item(step: &dyn StepType, setting: &str, kind: &str, values: &ParamValues) -> Item {
    step.schema()
        .params
        .get(&name(setting))
        .expect("the step has the list")
        .ty
        .new_item(&name(kind), values, &[])
        .expect("the values of a tool and of a saved type fit the list")
}

/// The ghost that `ask` gets on the model as `shown`.
fn work(
    shown: &Shown,
    ask: GhostAsk,
    size: Option<SupportType>,
    to_plate: DAffine3,
    task: &TaskContext,
) -> Result<Ghost, Cancelled> {
    let failed = |ask, edit, why| {
        Ok(Ghost {
            ask,
            edit,
            made: Err(why),
        })
    };
    let Some(bodies) = shown.load() else {
        let why = plain("A mesh of this project is missing.".to_owned());
        return failed(ask, None, why);
    };
    let point_at_model = || message("ops.point_at_model");
    let item = |kind, values: &[(&str, Value)]| {
        let values = values
            .iter()
            .map(|(setting, value)| (name(setting), value.clone()))
            .collect();
        new_item(&EditSupportsStep, "edits", kind, &values)
    };
    let spot_value = |spot: Spot| Value::Spot {
        at: spot.at,
        facing: spot.facing,
        origin: spot.origin,
    };
    let edit = match &ask {
        GhostAsk::Add {
            from,
            direction,
            type_name,
            shape,
            lean,
            cut,
        } => {
            let Some((_, spot)) = shown.hit(&bodies, *from, *direction, *cut, task)? else {
                return failed(ask, None, point_at_model());
            };
            let shape = match shape {
                Shape::Vertical => "vertical",
                Shape::Angled => "angled",
                // A fin has two places and an ask of its own; one place gets a tree.
                Shape::Tree | Shape::Fin => "tree",
            };
            item(
                "add",
                &[
                    ("spot", spot_value(spot)),
                    ("type", Value::Text(type_name.clone())),
                    ("shape", Value::Choice(shape.to_owned())),
                    ("lean", Value::rad(*lean)),
                ],
            )
        }
        GhostAsk::MoveTip {
            spot,
            from,
            direction,
            cut,
        } => {
            let Some((_, to)) = shown.hit(&bodies, *from, *direction, *cut, task)? else {
                return failed(ask, None, point_at_model());
            };
            item(
                "move_tip",
                &[("spot", spot_value(*spot)), ("to", spot_value(to))],
            )
        }
        GhostAsk::MoveFoot { spot, to } => {
            let to = shown.to_shown().inverse().transform_point3(*to);
            item(
                "move_foot",
                &[("spot", spot_value(*spot)), ("to", Value::Point3(to))],
            )
        }
        GhostAsk::AddFin {
            first,
            from,
            direction,
            type_name,
            cut,
        } => {
            let Some((at, spot)) = shown.hit(&bodies, *from, *direction, *cut, task)? else {
                return failed(ask, None, point_at_model());
            };
            let [first, second] = match first {
                Some(first) => [*first, spot],
                None => {
                    let long = f64::from(SHORTEST_DRAWN_MM) + SHOWN_PAST_MM;
                    let mut second = None;
                    for way in [DVec3::X, DVec3::NEG_X, DVec3::Y, DVec3::NEG_Y] {
                        second = shown.upright(&bodies, at + way * long, task)?;
                        if second.is_some() {
                            break;
                        }
                    }
                    // The click is taken wherever it lands, also where no fin stands yet.
                    [spot, second.unwrap_or(spot)]
                }
            };
            item(
                "add_fin",
                &[
                    ("first", spot_value(first)),
                    ("second", spot_value(second)),
                    ("type", Value::Text(type_name.clone())),
                ],
            )
        }
        GhostAsk::MoveFin {
            ends,
            part,
            grabbed_at,
            from,
            direction,
            cut,
        } => {
            let to = match *part {
                FinPart::End(end) => {
                    shown
                        .hit(&bodies, *from, *direction, *cut, task)?
                        .map(|(_, spot)| {
                            let mut to = *ends;
                            to[end] = spot;
                            to
                        })
                }
                FinPart::Middle => {
                    // The pointer goes over the level plane through the place it took the fin at,
                    // or, seen nearly level, over the upright plane through it that faces the ray.
                    let steep = direction.z.abs() > FLAT_RAY * direction.length();
                    let facing = if steep {
                        DVec3::Z
                    } else {
                        direction.with_z(0.0)
                    };
                    let along = (*grabbed_at - *from).dot(facing) / direction.dot(facing);
                    if along.is_finite() && along >= 0.0 {
                        let way = (*from + *direction * along - *grabbed_at).with_z(0.0);
                        let shift = |end: Spot| {
                            let at = shown.to_shown().transform_point3(end.at);
                            shown.upright(&bodies, at + way, task)
                        };
                        let [first, second] = *ends;
                        let first = shift(first)?;
                        let second = shift(second)?;
                        first.zip(second).map(|(first, second)| [first, second])
                    } else {
                        None
                    }
                }
            };
            let Some([to_first, to_second]) = to else {
                return failed(ask, None, point_at_model());
            };
            item(
                "move_fin",
                &[
                    ("first", spot_value(ends[0])),
                    ("second", spot_value(ends[1])),
                    ("to_first", spot_value(to_first)),
                    ("to_second", spot_value(to_second)),
                ],
            )
        }
    };
    let bodies = if bodies.supports.is_some() {
        bodies
    } else {
        match unsupported(shown, bodies, to_plate, task) {
            Ok(bodies) => bodies,
            Err(StepError::Cancelled) => return Err(Cancelled),
            Err(StepError::Failed(why) | StepError::FailedAt { why, .. }) => {
                return failed(ask, Some(edit), why);
            }
        }
    };
    let held = bodies
        .supports
        .as_ref()
        .map_or(&[][..], |supports| &supports.set.types);
    let types: Vec<SupportType> = size
        .into_iter()
        .filter(|size| held.iter().all(|known| known.name != size.name))
        .collect();
    let tried = try_edit(&bodies, &edit, &types, &shown.surfaces, task)?;
    Ok(Ghost {
        ask,
        edit: Some(edit),
        made: tried.map(|tried| (Arc::new(tried.tree_mesh), tried.placement)),
    })
}

/// What a first Supports step, with no rules and everything else as it starts, gives for
/// `bodies`. The step works in the coordinates that `to_plate` takes to the plate.
fn unsupported(
    shown: &Shown,
    mut bodies: Bodies,
    to_plate: DAffine3,
    task: &TaskContext,
) -> Result<Bodies, StepError> {
    let back = to_plate.inverse();
    for body in &mut bodies.bodies {
        body.placement = back * body.placement;
    }
    bodies.frame = back * bodies.frame;
    let step = SupportsStep;
    let none = ParamValues::from([(name("rules"), Value::Items(Vec::new()))]);
    let settings = step
        .schema()
        .params
        .resolve(&none)
        .expect("every setting of a Supports step has a start");
    let Work::Shape(work) = step.work() else {
        unreachable!("a Supports step makes a shape");
    };
    let mut made = work
        .run(StepCall {
            settings: &settings,
            inputs: &[Some(Arc::new(bodies))],
            meshes: &shown.meshes,
            surfaces: &shown.surfaces,
            context: task,
            saved: None,
            // A Supports step reads neither.
            size: DVec3::ONE,
            up: DVec3::Z,
        })?
        .bodies;
    for body in &mut made.bodies {
        body.placement = to_plate * body.placement;
    }
    made.frame = to_plate * made.frame;
    if let Some(supports) = &mut made.supports {
        supports.placement = to_plate * supports.placement;
    }
    Ok(made)
}
