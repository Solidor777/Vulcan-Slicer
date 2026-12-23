// SPDX-License-Identifier: AGPL-3.0-only
//! What the workers do: run a shape step, or read a dropped result back.

use std::sync::Arc;
use std::time::Instant;

use glam::DAffine3;
use vulcan_io::{MeshIoError, MeshStore};
use vulcan_task::TaskContext;

use super::key::snap;
use super::store::Stored;
use crate::step::{StepCall, StepError, StepType, Work};
use crate::{Bodies, Body, ParamValues};

vulcan_prof::group!(pub(super) EVAL, "eval");

/// `bodies` with the plate-to-plate matrix `matrix` applied to every body and to the frame.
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
        frame: matrix * bodies.frame,
    }
}

/// Runs a shape step on its inputs, each with the matrix that takes its stored result to the space
/// the step works in.
pub(super) fn run_step(
    step: &dyn StepType,
    settings: &ParamValues,
    inputs: &[Option<(Arc<Bodies>, DAffine3)>],
    meshes: &MeshStore,
    context: &TaskContext,
) -> Result<Stored, StepError> {
    vulcan_prof::scope!(EVAL, "eval.step");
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
                Arc::new(placed)
            })
        })
        .collect();
    let output = shape.run(StepCall {
        settings,
        inputs: &inputs,
        meshes,
        context,
    })?;
    let parts = output
        .bodies
        .bodies
        .iter()
        .map(|body| (body.mesh.hash(), body.placement, body.role))
        .collect();
    let mut stored = Stored::dropped(output.bodies.frame, parts);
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
        frame: stored.frame,
    })
}
