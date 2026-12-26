// SPDX-License-Identifier: AGPL-3.0-only
//! What the workers do: run a shape step, or read a dropped result back.

use std::sync::Arc;
use std::time::Instant;

use glam::DAffine3;
use vulcan_geom::Mesh;
use vulcan_geom::surface::SurfaceCache;
use vulcan_io::{MeshIoError, MeshStore};
use vulcan_task::TaskContext;

use super::SavedSupports;
use super::key::snap;
use super::store::Stored;
use crate::step::{StepCall, StepError, StepType, Work};
use crate::{Bodies, Body, ParamValues, Supports, Value};

vulcan_prof::group!(pub(super) EVAL, "eval");

/// `bodies` with the plate-to-plate matrix `matrix` applied to every body, to the supports'
/// description and to the frame.
pub(super) fn moved(matrix: DAffine3, bodies: &Bodies) -> Bodies {
    Bodies {
        bodies: bodies
            .bodies
            .iter()
            .map(|body| Body {
                mesh: Arc::clone(&body.mesh),
                placement: matrix * body.placement,
                role: body.role,
            })
            .collect(),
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

/// Runs a shape step on its inputs, each with the matrix that takes its stored result to the space
/// the step works in.
pub(super) fn run_step(
    step: &dyn StepType,
    settings: &ParamValues,
    inputs: &[Option<(Arc<Bodies>, DAffine3)>],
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
    let inputs: Vec<Option<Arc<Bodies>>> = inputs
        .iter()
        .map(|input| {
            input.as_ref().map(|(bodies, matrix)| {
                let mut placed = moved(*matrix, bodies);
                placed.frame = snap(placed.frame);
                for body in &mut placed.bodies {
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
    let parts = output
        .bodies
        .bodies
        .iter()
        .map(|body| (hash(&body.mesh), body.placement, body.role))
        .collect();
    let mut stored = Stored::dropped(output.bodies.frame, parts);
    stored.supports.clone_from(&output.bodies.supports);
    stored.held = Some(Arc::new(output.bodies));
    stored.facts = output.facts;
    stored.warnings = output.warnings;
    stored.time = Some(started.elapsed());
    Ok(stored)
}

/// The bodies of a dropped result.
pub(super) fn read_back(stored: &Stored, meshes: &MeshStore) -> Result<Bodies, MeshIoError> {
    vulcan_prof::scope!(EVAL, "eval.read_back");
    let bodies = stored
        .parts
        .iter()
        .map(|&(hash, placement, role)| {
            meshes.get(hash).map(|mesh| Body {
                mesh,
                placement,
                role,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(Bodies {
        bodies,
        supports: stored.supports.clone(),
        frame: stored.frame,
    })
}
