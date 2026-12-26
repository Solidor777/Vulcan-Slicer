// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Square cells on a lattice anchored at the origin.

use glam::{DVec2, DVec3};
use vulcan_geom::{Box3, Mesh};

use super::{Wall, prism};

/// The squares of side `cell` that reach into `bounds`, with walls `wall` thick between them, as
/// prisms over the height of `bounds`, and those walls. All in millimetres.
pub(super) fn cells(cell: f64, wall: f64, bounds: &Box3) -> (Mesh, Vec<Wall>) {
    let pitch = cell + wall;
    let steps = |axis: usize| {
        let first = (bounds.min[axis] / pitch).floor() as i32 - 1;
        first..=(bounds.max[axis] / pitch).ceil() as i32
    };
    let height = DVec3::Z * (bounds.max.z - bounds.min.z);
    let mut cells = Mesh::default();
    let mut walls = Vec::new();
    for i in steps(0) {
        for j in steps(1) {
            let centre = DVec2::new(f64::from(i) + 0.5, f64::from(j) + 0.5) * pitch;
            let ring = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(x, y)| (centre + DVec2::new(x, y) * (cell / 2.0)).extend(bounds.min.z));
            prism(&mut cells, &ring, height);
            walls.push(Wall {
                middle: DVec2::new(f64::from(i) * pitch, centre.y),
                normal: DVec2::X,
            });
            walls.push(Wall {
                middle: DVec2::new(centre.x, f64::from(j) * pitch),
                normal: DVec2::Y,
            });
        }
    }
    (cells, walls)
}
