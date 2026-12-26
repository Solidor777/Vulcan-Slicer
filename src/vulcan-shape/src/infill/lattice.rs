// SPDX-License-Identifier: AGPL-3.0-only
//! The walls of a lattice of cells, with the openings through them, as one closed mesh.
//!
//! The walls and the places where they meet are made on shared corners, so the mesh is closed as it
//! is made. A boolean that takes a solid for each cell and each opening out of a block costs far
//! more the smaller the cells are.

use std::collections::HashSet;

use glam::{DVec2, DVec3};
use manifold_csg::{CrossSection, triangulate_polygons};
use vulcan_geom::Mesh;
use vulcan_task::TaskContext;

use crate::ShapeError;

/// Lets the triangulator choose its tolerance from the size of the outlines.
const OWN_TOLERANCE: f64 = -1.0;

/// The walls of a lattice, seen from above.
pub(super) struct Layout {
    /// The corners of the walls, mm.
    pub(super) points: Vec<DVec2>,
    pub(super) walls: Vec<Wall>,
    /// The places where walls meet, each the corners of its outline, counterclockwise. A side of
    /// an outline that is the end of no wall is closed by a face.
    pub(super) junctions: Vec<Vec<u32>>,
}

/// A wall between two cells.
pub(super) struct Wall {
    /// The middle of the wall on the level plane, mm.
    pub(super) middle: DVec2,
    /// The unit direction through the wall.
    pub(super) normal: DVec2,
    /// The corners of its two ends, that against `normal.perp()` first. Each end has the corner on
    /// the side the normal points away from, then that on the side it points to.
    pub(super) ends: [[u32; 2]; 2],
}

/// The walls of `layout` from the height `low` to `high`, each with the openings `holes` gives it,
/// as outlines of places along the wall from its middle and of heights. No outline reaches an end
/// of its wall, `low` or `high`.
pub(super) fn mesh(
    layout: &Layout,
    [low, high]: [f64; 2],
    holes: &[Vec<Vec<[f64; 2]>>],
    task: &TaskContext,
) -> Result<Mesh, ShapeError> {
    let mut mesh = Mesh::default();
    // Each corner at `low` and then at `high`.
    for at in &layout.points {
        mesh.vertices.push(at.extend(low).as_vec3());
        mesh.vertices.push(at.extend(high).as_vec3());
    }
    let mut ends = HashSet::new();
    for (wall, openings) in layout.walls.iter().zip(holes) {
        task.check()?;
        let [first, last] = wall.ends;
        for end in [first, last] {
            ends.insert(side(end[0], end[1]));
        }
        let along = wall.normal.perp();
        let place = |corner: u32| (layout.points[corner as usize] - wall.middle).dot(along);
        let half = (layout.points[first[1] as usize] - wall.middle).dot(wall.normal);
        let (start, stop) = (place(first[0]), place(last[0]));
        let mut outlines = vec![vec![[start, low], [stop, low], [stop, high], [start, high]]];
        // The openings that overlap become one, turned to run as holes.
        let joined = CrossSection::from_polygons(openings).to_polygons();
        outlines.extend(joined.into_iter().map(|mut outline| {
            outline.reverse();
            outline
        }));

        // For each point of the outlines, its corner on the back face and on the front face.
        let mut back = vec![2 * first[0], 2 * last[0], 2 * last[0] + 1, 2 * first[0] + 1];
        let mut front = vec![2 * first[1], 2 * last[1], 2 * last[1] + 1, 2 * first[1] + 1];
        for &[s, z] in outlines.iter().skip(1).flatten() {
            for (face, depth) in [(&mut back, -half), (&mut front, half)] {
                let at: DVec3 = (wall.middle + along * s + wall.normal * depth).extend(z);
                face.push(mesh.vertices.len() as u32);
                mesh.vertices.push(at.as_vec3());
            }
        }
        let triangles = triangulate_polygons(&outlines, OWN_TOLERANCE).ok_or_else(|| {
            ShapeError::Refused("a wall of the pattern has no triangles".to_owned())
        })?;
        for corners in triangles {
            let [a, b, c] = corners.map(|corner| corner as usize);
            mesh.faces.push([front[a], front[b], front[c]]);
            mesh.faces.push([back[a], back[c], back[b]]);
        }
        let mut base = 0;
        for (index, outline) in outlines.iter().enumerate() {
            for point in 0..outline.len() {
                // The upright sides of the wall's own outline are where it meets other walls.
                if index == 0 && point % 2 == 1 {
                    continue;
                }
                let (p, q) = (base + point, base + (point + 1) % outline.len());
                mesh.faces.push([back[p], back[q], front[q]]);
                mesh.faces.push([back[p], front[q], front[p]]);
            }
            base += outline.len();
        }
    }
    for junction in &layout.junctions {
        for corner in 1..junction.len() - 1 {
            let [a, b, c] = [junction[0], junction[corner], junction[corner + 1]];
            mesh.faces.push([2 * a + 1, 2 * b + 1, 2 * c + 1]);
            mesh.faces.push([2 * a, 2 * c, 2 * b]);
        }
        for (&p, &q) in junction.iter().zip(junction.iter().cycle().skip(1)) {
            if !ends.contains(&side(p, q)) {
                mesh.faces.push([2 * p, 2 * q, 2 * q + 1]);
                mesh.faces.push([2 * p, 2 * q + 1, 2 * p + 1]);
            }
        }
    }
    Ok(mesh)
}

/// The side between two corners, whichever way it runs.
fn side(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}
