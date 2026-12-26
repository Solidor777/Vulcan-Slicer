// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Which pieces of the space to be emptied become the cavity.

use vulcan_geom::Mesh;
use vulcan_geom::repair::Shells;
use vulcan_geom::weld::join_equal_corners;
use vulcan_task::{Cancelled, TaskContext};

/// The least a cavity holds, mm³: what a ball as wide as a 3 mm drain hole holds. A smaller space
/// could not be drained.
const LEAST_MM3: f32 = 14.0;

/// The pieces of `surface` that hold at least [`LEAST_MM3`], each with what stands solid inside
/// it. `surface` faces out of the empty space and has its corners joined.
pub(super) fn kept(surface: Mesh, task: &TaskContext) -> Result<Mesh, Cancelled> {
    vulcan_prof::scope!(super::HOLLOW, "shape.hollow.kept");
    let shells = Shells::of(&surface, task)?;
    let holders = shells.holders(&surface, task)?;
    let kept: Vec<bool> = (0..shells.closed.len())
        .map(|shell| {
            // A shell that faces inwards bounds solid material, and goes with the space around it.
            let space = std::iter::successors(Some(shell), |&one| {
                holders[one].map(|holder| holder as usize)
            })
            .find(|&one| shells.six_volume[one] > 0.0);
            space.is_some_and(|space| shells.six_volume[space] >= 6.0 * LEAST_MM3)
        })
        .collect();
    let faces = surface
        .faces
        .iter()
        .zip(&shells.of_face)
        .filter_map(|(&face, &shell)| kept[shell as usize].then_some(face))
        .collect();
    Ok(join_equal_corners(&Mesh::new(surface.vertices, faces), task)?.mesh)
}
