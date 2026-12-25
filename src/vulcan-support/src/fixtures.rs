// SPDX-License-Identifier: AGPL-3.0-only
//! Shapes the tests of several modules use.

use glam::Vec3;
use vulcan_geom::Mesh;

/// The box from `low` to `high`, its faces outward.
pub(crate) fn block(low: [f32; 3], high: [f32; 3]) -> Mesh {
    let corners = (0..8)
        .map(|at| {
            let pick = |axis: usize| {
                if at & (1 << axis) != 0 {
                    high[axis]
                } else {
                    low[axis]
                }
            };
            Vec3::new(pick(0), pick(1), pick(2))
        })
        .collect();
    let faces = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ]
    .iter()
    .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
    .collect();
    Mesh::new(corners, faces)
}
