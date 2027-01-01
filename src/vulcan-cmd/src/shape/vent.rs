// SPDX-License-Identifier: AGPL-3.0-only
//! Venting a hollow: a drain hole through the thinnest wall that leads out of it.
//!
//! Rays leave the hollow straight down, or up, and in level directions along its floor, or its
//! ceiling. Where a ray meets a wall, a drain hole goes into the wall square to its outer face,
//! and the way of that hole is what is measured: it has to end in the hollow the ray came from
//! and to start where nothing of the model stands before it.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};
use std::sync::Arc;

use glam::{DAffine3, DVec3};
use vulcan_geom::surface::{SurfaceCache, SurfaceTree};
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::built_in_name as name;
use vulcan_graph::{
    Bodies, BodyRole, ObjectId, ParamType, ParamValues, QualifiedName, Unit, Value,
};
use vulcan_task::{Cancelled, Queue, TaskContext};

use super::holes::push_hole;
use super::{chosen_model, model_setting, refusal};
use crate::command::{command_id, schema, setting};
use crate::{
    CommandDef, CommandError, JobFinish, JobKind, JobStart, JobWork, MessageDef, Registrar,
    RegistryError,
};

#[cfg(test)]
pub(super) mod tests;

const NO_WAY: &str = "shape.no_way_out";

/// How many level directions are tried.
const LEVEL_WAYS: u32 = 16;

/// How far above the plate the outer end of a hole has to be, mm: a hole nearer to it is shut.
const CLEAR_MM: f64 = 1.0;

/// How far a ray goes on from a face before it looks for the next one, mm.
const PAST_MM: f64 = 1e-4;

/// How far the rim of a level hole reaches past the floor or the ceiling, mm, so that no layer
/// of the hollow next to it stays closed. It is not 0, because a ray of the drill that runs
/// within the face of the floor would measure the floor's length as a wall.
const PAST_FACE_MM: f64 = 0.01;

/// Further than any ray of a model goes, mm.
const REACH_MM: f64 = 1e9;

/// The width of the hole when none is given, mm.
const WIDTH_MM: f64 = 3.0;

/// The walls of a model as they stand on the plate.
pub(super) struct Walls {
    parts: Vec<(Arc<Mesh>, Arc<SurfaceTree>, DAffine3)>,
    /// Takes imported coordinates to the plate, mm.
    frame: DAffine3,
}

/// A face that a ray meets, on the plate.
#[derive(Debug, Clone, Copy)]
pub(super) struct Hit {
    pub(super) at: DVec3,
    /// The unit normal of the face, outwards.
    normal: DVec3,
    origin: u32,
}

impl Walls {
    /// The outer and inner walls of `bodies`: the parts and the cavities.
    pub(super) fn of(
        bodies: &Bodies,
        surfaces: &SurfaceCache,
        task: &TaskContext,
    ) -> Result<Walls, Cancelled> {
        let parts = bodies
            .bodies
            .iter()
            .filter(|body| matches!(body.role, BodyRole::Part | BodyRole::Cavity))
            .map(|body| {
                let tree = surfaces.of(&body.mesh, task)?;
                Ok((Arc::clone(&body.mesh), tree, body.placement))
            })
            .collect::<Result<_, Cancelled>>()?;
        // Bodies with supports stand raised, which their frame does not hold.
        let lift = bodies
            .supports
            .as_ref()
            .map_or(0.0, |supports| f64::from(supports.set.base.lift_mm));
        let lift = DAffine3::from_translation(DVec3::Z * lift);
        Ok(Walls {
            parts,
            frame: lift * bodies.frame,
        })
    }

    /// The first face on the way from `from` along the unit vector `direction`.
    fn first(&self, from: DVec3, direction: DVec3) -> Option<Hit> {
        self.parts
            .iter()
            .filter_map(|(mesh, tree, placement)| {
                let back = placement.inverse();
                let hit = tree.first_hit(
                    mesh,
                    back.transform_point3(from),
                    back.transform_vector3(direction),
                    REACH_MM,
                )?;
                Some(Hit {
                    at: placement.transform_point3(hit.at),
                    normal: (placement.matrix3.inverse().transpose() * hit.normal).normalize(),
                    origin: hit.origin,
                })
            })
            .min_by(|a, b| a.at.distance(from).total_cmp(&b.at.distance(from)))
    }

    /// The first face on the way, when the ray goes into the model there.
    pub(super) fn entry(&self, from: DVec3, direction: DVec3) -> Option<Hit> {
        self.first(from, direction)
            .filter(|hit| hit.normal.dot(direction) < 0.0)
    }

    /// Where the ray that went into the model at `entry` leaves it.
    fn exit(&self, entry: Hit, direction: DVec3) -> Option<Hit> {
        let mut at = entry.at;
        loop {
            let hit = self.first(at + direction * PAST_MM, direction)?;
            if hit.normal.dot(direction) > 0.0 {
                return Some(hit);
            }
            at = hit.at;
        }
    }

    /// The place of `hit` on the imported surface.
    pub(super) fn spot(&self, hit: Hit) -> Spot {
        Spot {
            at: self.frame.inverse().transform_point3(hit.at),
            facing: (self.frame.matrix3.transpose() * hit.normal).normalize_or_zero(),
            origin: hit.origin,
        }
    }

    /// Whether nothing stands between `from` and `to`.
    fn sees(&self, from: DVec3, to: DVec3) -> bool {
        let way = to - from;
        self.first(from, way.normalize())
            .is_none_or(|hit| hit.at.distance(from) >= way.length())
    }

    /// The way of a hole into the wall that the ray from `from` along `direction` meets: its
    /// length and its outer end. None where the hole would not lead from the outside of the model
    /// into the hollow round `from`.
    fn way(&self, from: DVec3, direction: DVec3) -> Option<(f64, Hit)> {
        let wall = self.entry(from, direction)?;
        let mouth = self.exit(wall, -wall.normal)?;
        // The drill goes in square to the outer face.
        let end = self.exit(mouth, -mouth.normal)?;
        let outside = self.first(mouth.at + mouth.normal * PAST_MM, mouth.normal);
        let inside = self.sees(from, end.at - mouth.normal * PAST_MM);
        (outside.is_none() && inside).then(|| (mouth.at.distance(end.at), mouth))
    }

    /// The outer end of the hole of `width_mm` through the thinnest wall that leads out of the
    /// hollow round `at`: down or, with `up`, up, and level with its rim just past the floor or
    /// the ceiling. A hollow shallower than the hole takes it half way up.
    fn way_out(&self, at: DVec3, up: bool, width_mm: f64) -> Option<Hit> {
        let vertical = if up { DVec3::Z } else { DVec3::NEG_Z };
        let end_z = match self.entry(at, vertical) {
            Some(end) => end.at.z,
            // A cup that stands on the plate has the plate for its floor.
            None if !up => 0.0,
            None => return None,
        };
        let half_depth = self
            .entry(at, -vertical)
            .map(|other| (other.at.z - end_z).abs() / 2.0);
        let rise = width_mm / 2.0 - PAST_FACE_MM;
        let rise = half_depth.map_or(rise, |half| rise.min(half));
        let level = at.with_z(end_z - vertical.z * rise);
        let level_ways = (0..LEVEL_WAYS).map(|way| {
            let angle = f64::from(way) * TAU / f64::from(LEVEL_WAYS);
            (level, DVec3::new(angle.cos(), angle.sin(), 0.0))
        });
        // A hole whose rim reaches the plate is open where its middle is half its width up.
        let clear_mm = CLEAR_MM.min(width_mm / 2.0);
        std::iter::once((at, vertical))
            .chain(level_ways)
            .filter_map(|(from, direction)| self.way(from, direction))
            // A mouth that faces down has the plate before it. One that faces sideways is open
            // wherever its middle is above the plate.
            .filter(|(_, mouth)| {
                let down = mouth.normal.z < -FRAC_1_SQRT_2;
                if down {
                    mouth.at.z >= clear_mm
                } else {
                    mouth.at.z > 0.0
                }
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, mouth)| mouth)
    }
}

/// The point the setting `at` of a run holds.
pub(super) fn point(params: &ParamValues) -> DVec3 {
    match params.get(&name("at")) {
        Some(&Value::Point3(at)) => at,
        _ => unreachable!("the setting is required"),
    }
}

/// The number the setting `id` of a run holds.
pub(super) fn number(params: &ParamValues, id: &str) -> f64 {
    match params.get(&name(id)) {
        Some(&Value::Number { value, .. }) => value,
        _ => unreachable!("the setting has a default"),
    }
}

/// The job that looks for the way out and drills the hole.
fn start(
    start: &JobStart<'_>,
    params: &ParamValues,
    surfaces: &Arc<SurfaceCache>,
) -> Result<JobWork, CommandError> {
    let model: ObjectId = chosen_model(start.session, params)?;
    let bodies = start
        .shapes
        .bodies(model, None)
        .map_err(CommandError::Failed)?;
    let at = point(params);
    let up = params.get(&name("up")) == Some(&Value::Bool(true));
    let width = number(params, "width");
    let surfaces = Arc::clone(surfaces);
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            vulcan_prof::scope!(crate::CMD, "shape.vent");
            // A cancelled job's error is dropped with it.
            let walls = Walls::of(&bodies, &surfaces, task).map_err(|_| refusal(NO_WAY))?;
            let out = walls
                .way_out(at, up, width)
                .ok_or_else(|| refusal(NO_WAY))?;
            let spot = walls.spot(out);
            let spot = Value::Spot {
                at: spot.at,
                facing: spot.facing,
                origin: spot.origin,
            };
            let hole = ParamValues::from([(name("spot"), spot), (name("width"), Value::mm(width))]);
            let finish: JobFinish = Box::new(move |context| push_hole(context, model, &hole));
            Ok(finish)
        }),
    })
}

/// Registers the command `shape.vent`.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    let key = QualifiedName::parse(NO_WAY).expect("a built-in message key is valid");
    let why =
        "No straight hole leads out of this hollow. Press Fill, or turn the model and try again.";
    registrar.message(MessageDef::new(key, why))?;
    let width = ParamType::Number {
        unit: Unit::Millimetre,
        min: 0.5,
        max: 20.0,
    };
    let settings = vec![
        model_setting(),
        setting(
            "at",
            "Place",
            ParamType::Point3,
            None,
            "A point inside the hollow.",
        ),
        setting(
            "up",
            "Upwards",
            ParamType::Bool,
            Some(Value::Bool(false)),
            "Try the way up in place of the way down.",
        ),
        setting(
            "width",
            "Width",
            width,
            Some(Value::mm(WIDTH_MM)),
            "How wide the hole is.",
        ),
    ];
    let surfaces: Arc<SurfaceCache> = Arc::default();
    let command = CommandDef::job(command_id("shape.vent"), "Vent", move |job, params| {
        start(job, params, &surfaces)
    });
    registrar.command(command.with_params(schema(settings)).internal())
}
