// SPDX-License-Identifier: AGPL-3.0-only
//! The volume of a mesh and the middle of its weight.

use glam::{DAffine3, DVec3};

use crate::Mesh;

#[cfg(test)]
mod tests;

/// What a solid of one material weighs, as volume, and where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mass {
    /// The volume in mm3, negative for a shell that faces inwards, as the wall of a hollow does.
    pub volume_mm3: f64,
    /// The middle of the weight, millimetres.
    pub middle: DVec3,
}

/// The volume and the middle of the weight of `mesh` where `placement` puts it.
///
/// Both are sums over the signed tetrahedra from one corner of the mesh to each of its triangles
/// (Zhang and Chen, "Efficient feature extraction for 2D/3D objects in mesh representation",
/// ICIP 2001), which is exact for a closed mesh and takes one pass. A mesh without volume has its
/// middle at that corner.
pub fn mass(mesh: &Mesh, placement: &DAffine3) -> Mass {
    // Tetrahedra to a corner of the mesh stay small, so that their sum keeps its precision.
    let origin = mesh
        .vertices
        .first()
        .map_or(DVec3::ZERO, |corner| corner.as_dvec3());
    let mut six_volumes = 0.0;
    let mut weighted = DVec3::ZERO;
    for face in 0..mesh.faces.len() {
        let [a, b, c] = mesh.corners(face).map(|corner| corner.as_dvec3() - origin);
        let six = a.dot(b.cross(c));
        six_volumes += six;
        weighted += (a + b + c) * six;
    }
    let middle = if six_volumes == 0.0 {
        origin
    } else {
        origin + weighted / (4.0 * six_volumes)
    };
    // A placement that mirrors turns the triangles about, not the solid inside out.
    Mass {
        volume_mm3: six_volumes / 6.0 * placement.matrix3.determinant().abs(),
        middle: placement.transform_point3(middle),
    }
}
