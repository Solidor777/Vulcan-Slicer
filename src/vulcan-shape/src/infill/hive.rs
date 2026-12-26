// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Hexagonal cells on a triangular lattice anchored at the origin.

use glam::{DVec2, DVec3};
use vulcan_geom::{Box3, Mesh};

use super::{Wall, prism};

/// The three directions from a cell to its neighbours, each the normal of two of its sides.
const NORMALS: [DVec2; 3] = [
    DVec2::new(1.0, 0.0),
    DVec2::new(0.5, 0.866_025_403_784_438_6),
    DVec2::new(-0.5, 0.866_025_403_784_438_6),
];

/// The hexagons `cell` across their corners that reach into `bounds`, with walls `wall` thick
/// between them, as prisms over the height of `bounds`, and those walls. All in millimetres.
pub(super) fn cells(cell: f64, wall: f64, bounds: &Box3) -> (Mesh, Vec<Wall>) {
    // From one cell's centre to the next: the hexagon across its flats, plus a wall.
    let pitch = cell * 3.0_f64.sqrt() / 2.0 + wall;
    let hexagon: [DVec2; 6] = std::array::from_fn(|corner| {
        let angle = std::f64::consts::FRAC_PI_6 * (2 * corner + 1) as f64;
        DVec2::from_angle(angle) * (cell / 2.0)
    });
    let up = pitch * NORMALS[1].y;
    let rows = (bounds.min.y / up).floor() as i32 - 1..=(bounds.max.y / up).ceil() as i32 + 1;
    let height = DVec3::Z * (bounds.max.z - bounds.min.z);
    let mut cells = Mesh::default();
    let mut walls = Vec::new();
    for row in rows {
        let shift = f64::from(row) * pitch / 2.0;
        let first = ((bounds.min.x - shift) / pitch).floor() as i32 - 1;
        let last = ((bounds.max.x - shift) / pitch).ceil() as i32 + 1;
        for column in first..=last {
            let centre = DVec2::new(f64::from(column) * pitch + shift, f64::from(row) * up);
            let ring = hexagon.map(|at| (at + centre).extend(bounds.min.z));
            prism(&mut cells, &ring, height);
            walls.extend(NORMALS.map(|normal| Wall {
                middle: centre + normal * (pitch / 2.0),
                normal,
            }));
        }
    }
    (cells, walls)
}
