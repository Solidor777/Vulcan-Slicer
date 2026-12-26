// SPDX-License-Identifier: AGPL-3.0-only
//! Shapes the tests of supports build their models from.

use glam::Vec3;
use vulcan_geom::Mesh;

/// Adds a box; with `hollow` its faces look inwards, which cuts it out of a box round it.
pub fn add_box(mesh: &mut Mesh, [x0, y0, z0]: [f32; 3], [x1, y1, z1]: [f32; 3], hollow: bool) {
    let base = mesh.vertices.len() as u32;
    for z in [z0, z1] {
        mesh.vertices
            .extend([[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| Vec3::new(x, y, z)));
    }
    let faces = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    mesh.faces.extend(faces.map(|[a, b, c]| {
        let [b, c] = if hollow { [c, b] } else { [b, c] };
        [base + a, base + b, base + c]
    }));
}

/// Adds a pin that hangs to a point at `point` from a square `half_mm` to each side, `rise_mm`
/// above it.
pub fn add_pin(mesh: &mut Mesh, point: Vec3, half_mm: f32, rise_mm: f32) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.push(point);
    mesh.vertices.extend(
        [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
            .map(|[x, y]| point + Vec3::new(x * half_mm, y * half_mm, rise_mm)),
    );
    let faces = [
        [0, 2, 1],
        [0, 3, 2],
        [0, 4, 3],
        [0, 1, 4],
        [1, 2, 3],
        [1, 3, 4],
    ];
    mesh.faces
        .extend(faces.map(|face| face.map(|corner| base + corner)));
}
