// SPDX-License-Identifier: AGPL-3.0-only
//! Filling a hollow of a model, up to a height.
//!
//! A box round the model, one axis along the way up, ends at the height of the fill. What the model
//! leaves of the box falls into separate pieces: the room round the model and the room in each of
//! its hollows. The piece at the asked place is joined to the model. A closed cavity and a hollow
//! that is open at the top are one case. The box begins at the lowest point of the model, so a
//! recess in the underside ends there and is a third.

use glam::{DMat3, DVec3};
use vulcan_geom::repair::Shells;
use vulcan_geom::surface::SurfaceTree;
use vulcan_geom::{Box3, Mesh};
use vulcan_task::TaskContext;

use crate::ShapeError;
use crate::solid::Solid;

#[cfg(test)]
mod tests;

vulcan_prof::group!(FILL, "fill");

/// How much wider than the model the box is on each side, and above it for a fill of height 0, mm.
const MARGIN_MM: f64 = 1.0;

/// How near a side of the box a corner counts as on it, mm: more than rounding corners to `f32`
/// moves them.
const TOUCH_MM: f64 = 1e-3;

/// The tags of the solids.
const BOX: u32 = 0;
const PIECE: u32 = 1;

/// One place to fill.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    /// A point on the wall of the hollow, in imported coordinates.
    pub at: DVec3,
    /// How far up from `at` the hollow is filled, plate mm. 0 fills a shut hollow whole.
    pub height: f64,
}

/// What became of a fill.
pub enum Filled {
    /// The model with the hollow filled.
    Done(Solid),
    /// The piece at the place reaches a side or the top of the box, so there is nothing to hold a
    /// filling.
    Open,
}

/// Fills the hollow of `model` whose wall is nearest to the place of `fill`. `up` is the upward
/// direction of the plate in imported coordinates times `size`, of length 1, and `size` is the plate
/// millimetres per unit of each imported axis, all positive. The faces of the filling carry the tag
/// 1 in [`FaceFrom::solid`](crate::FaceFrom::solid).
pub fn fill(
    model: &Solid,
    fill: &Fill,
    up: DVec3,
    size: DVec3,
    task: &TaskContext,
) -> Result<Filled, ShapeError> {
    vulcan_prof::scope!(FILL, "shape.fill");
    // The columns are the axes of the box, a right-handed set whose third is `up`.
    let across = up.any_orthonormal_vector();
    let axes = DMat3::from_cols(across, up.cross(across), up);
    let framed = |point: DVec3| axes.transpose() * (point * size);

    let (surface, _) = model.mesh();
    let corners = surface.vertices.iter().map(|v| framed(v.as_dvec3()));
    let bounds = Box3::of(corners).expect("a model has corners");
    let low = bounds.min - DVec3::new(MARGIN_MM, MARGIN_MM, 0.0);
    let top = if fill.height == 0.0 {
        bounds.max.z + MARGIN_MM
    } else {
        framed(fill.at).z + fill.height
    };
    let high = DVec3::new(bounds.max.x + MARGIN_MM, bounds.max.y + MARGIN_MM, top);

    let room = Solid::of_closed(BOX, &cuboid(low, high, |q| axes * q / size), task)?;
    let (rest, _) = room.subtract(model, task)?.mesh();
    let piece = piece_at(&rest, fill.at, size, task)?;

    let open = piece.faces.iter().flatten().any(|&corner| {
        let q = framed(piece.vertices[corner as usize].as_dvec3());
        q.x <= low.x + TOUCH_MM
            || q.y <= low.y + TOUCH_MM
            || q.x >= high.x - TOUCH_MM
            || q.y >= high.y - TOUCH_MM
            || (fill.height == 0.0 && q.z >= high.z - TOUCH_MM)
    });
    if open {
        return Ok(Filled::Open);
    }
    let piece = Solid::of(PIECE, &[&piece], task)?;
    Ok(Filled::Done(model.join(&piece, task)?))
}

/// The box from `low` to `high`, each corner taken through `place`, which keeps its handedness.
fn cuboid(low: DVec3, high: DVec3, place: impl Fn(DVec3) -> DVec3) -> Mesh {
    let corners = (0..8)
        .map(|i| {
            let side = |bit: u32, low, high| if i >> bit & 1 == 1 { high } else { low };
            let corner = DVec3::new(
                side(0, low.x, high.x),
                side(1, low.y, high.y),
                side(2, low.z, high.z),
            );
            place(corner).as_vec3()
        })
        .collect();
    let sides = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let faces = sides
        .iter()
        .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
        .collect();
    Mesh::new(corners, faces)
}

/// The piece of the solid surface `mesh` with the wall nearest to `at` on the plate: one shell that
/// faces outwards and the inward shells it holds. The faces keep the corners of `mesh`.
fn piece_at(mesh: &Mesh, at: DVec3, size: DVec3, task: &TaskContext) -> Result<Mesh, ShapeError> {
    let mut sized = mesh.clone();
    for corner in &mut sized.vertices {
        *corner = (corner.as_dvec3() * size).as_vec3();
    }
    let tree = SurfaceTree::new(&sized, task)?;
    let hit = tree
        .nearest(&sized, at * size, f64::INFINITY, None, None)
        .expect("the box leaves room round the model");

    let shells = Shells::of(mesh, task)?;
    let holders = shells.holders(mesh, task)?;
    let inward = |shell: usize| shells.six_volume[shell] < 0.0;
    let met = shells.of_face[hit.face as usize] as usize;
    let outer = match holders[met] {
        Some(holder) if inward(met) => holder as usize,
        _ => met,
    };
    let faces = mesh
        .faces
        .iter()
        .zip(&shells.of_face)
        .filter(|&(_, &shell)| {
            let shell = shell as usize;
            shell == outer || (inward(shell) && holders[shell] == Some(outer as u32))
        })
        .map(|(&face, _)| face)
        .collect();
    Ok(Mesh::new(mesh.vertices.clone(), faces))
}
