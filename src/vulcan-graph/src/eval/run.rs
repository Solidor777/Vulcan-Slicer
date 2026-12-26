// SPDX-License-Identifier: AGPL-3.0-only
//! What the workers do: run a shape step, or read a dropped result back.

use std::sync::Arc;
use std::time::Instant;

use glam::{DAffine3, DVec3};
use vulcan_geom::Mesh;
use vulcan_geom::surface::SurfaceCache;
use vulcan_io::{MeshIoError, MeshStore};
use vulcan_task::TaskContext;

use super::SavedSupports;
use super::key::snap;
use super::store::{Stored, StoredBody};
use crate::step::{StepCall, StepError, StepType, Work};
use crate::{Bodies, Body, ParamValues, Supports, Value};

vulcan_prof::group!(pub(super) EVAL, "eval");

/// `bodies` with the plate-to-plate matrix `matrix` applied to every body, to the supports'
/// description and to the frame.
pub(super) fn moved(matrix: DAffine3, bodies: &Bodies) -> Bodies {
    let placed = |bodies: &[Body]| {
        bodies
            .iter()
            .map(|body| Body {
                placement: matrix * body.placement,
                ..body.clone()
            })
            .collect()
    };
    Bodies {
        bodies: placed(&bodies.bodies),
        spare: placed(&bodies.spare),
        supports: bodies
            .supports
            .as_ref()
            .map(|supports| moved_supports(matrix, supports)),
        frame: matrix * bodies.frame,
    }
}

/// `supports` with the plate-to-plate matrix `matrix` applied.
pub(super) fn moved_supports(matrix: DAffine3, supports: &Supports) -> Supports {
    Supports {
        set: Arc::clone(&supports.set),
        placement: matrix * supports.placement,
    }
}

/// What a shape step is given besides its settings.
pub(super) struct Given<'a> {
    /// The results of the inputs, each with the matrix that takes its stored result to the space
    /// the step works in.
    pub(super) inputs: &'a [Option<(Arc<Bodies>, DAffine3)>],
    /// The size and the way up: see [`StepCall`].
    pub(super) measures: (DVec3, DVec3),
}

/// Runs a shape step on what it is `given`.
pub(super) fn run_step(
    step: &dyn StepType,
    settings: &ParamValues,
    given: Given<'_>,
    meshes: &MeshStore,
    surfaces: &SurfaceCache,
    saved: Option<&SavedSupports>,
    context: &TaskContext,
) -> Result<Stored, StepError> {
    let _scope = vulcan_prof::ScopeGuard::enter_named(&EVAL, || step.schema().id.to_string());
    let Work::Shape(shape) = step.work() else {
        unreachable!("only shape steps are run on the workers");
    };
    let started = Instant::now();
    let (size, up) = given.measures;
    let inputs: Vec<Option<Arc<Bodies>>> = given
        .inputs
        .iter()
        .map(|input| {
            input.as_ref().map(|(bodies, matrix)| {
                let mut placed = moved(*matrix, bodies);
                placed.frame = snap(placed.frame);
                for body in placed.bodies.iter_mut().chain(&mut placed.spare) {
                    body.placement = snap(body.placement);
                }
                if let Some(supports) = &mut placed.supports {
                    supports.placement = snap(supports.placement);
                }
                Arc::new(placed)
            })
        })
        .collect();
    let output = shape.run(StepCall {
        settings,
        inputs: &inputs,
        size,
        up,
        meshes,
        surfaces,
        context,
        saved,
    })?;
    // A mesh that a setting names, as that of an import does, has its hash already.
    let hash = |mesh: &Arc<Mesh>| {
        settings
            .values()
            .find_map(|value| match value {
                Value::Mesh(named) if meshes.get(*named).is_ok_and(|m| Arc::ptr_eq(&m, mesh)) => {
                    Some(*named)
                }
                _ => None,
            })
            .unwrap_or_else(|| mesh.hash())
    };
    let by_hash = |bodies: &[Body]| {
        bodies
            .iter()
            .map(|body| StoredBody {
                hash: hash(&body.mesh),
                placement: body.placement,
                role: body.role,
                skin: body.skin.clone(),
            })
            .collect()
    };
    let parts = by_hash(&output.bodies.bodies);
    let spare = by_hash(&output.bodies.spare);
    let mut stored = Stored::dropped(output.bodies.frame, parts, spare);
    stored.supports.clone_from(&output.bodies.supports);
    stored.held = Some(Arc::new(output.bodies));
    stored.facts = output.facts;
    stored.warnings = output.warnings;
    stored.places = output.places;
    stored.time = Some(started.elapsed());
    Ok(stored)
}

/// The bodies of a dropped result.
pub(super) fn read_back(stored: &Stored, meshes: &MeshStore) -> Result<Bodies, MeshIoError> {
    vulcan_prof::scope!(EVAL, "eval.read_back");
    let read = |parts: &[StoredBody]| {
        parts
            .iter()
            .map(|part| {
                meshes.get(part.hash).map(|mesh| Body {
                    mesh,
                    placement: part.placement,
                    role: part.role,
                    skin: part.skin.clone(),
                })
            })
            .collect::<Result<_, _>>()
    };
    Ok(Bodies {
        bodies: read(&stored.parts)?,
        spare: read(&stored.spare)?,
        supports: stored.supports.clone(),
        frame: stored.frame,
    })
}
