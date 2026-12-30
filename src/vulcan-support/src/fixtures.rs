// SPDX-License-Identifier: AGPL-3.0-only
//! Shapes the tests of several modules use.

use std::collections::HashMap;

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

/// How many bands and slices a sphere is cut into.
const BANDS: u32 = 48;
const SLICES: u32 = 96;

/// The sphere of `radius` about `centre`, its faces outward.
pub(crate) fn sphere(centre: Vec3, radius: f32) -> Mesh {
    let mut corners = Vec::new();
    for band in 0..=BANDS {
        let (sin, cos) = (std::f32::consts::PI * band as f32 / BANDS as f32).sin_cos();
        for slice in 0..SLICES {
            let (y, x) = (std::f32::consts::TAU * slice as f32 / SLICES as f32).sin_cos();
            corners.push(centre + Vec3::new(sin * x, sin * y, -cos) * radius);
        }
    }
    let mut faces = Vec::new();
    for band in 0..BANDS {
        for slice in 0..SLICES {
            // Each pole is one corner, so that the sphere is closed there.
            let at = |band: u32, slice: u32| {
                let pole = band == 0 || band == BANDS;
                band * SLICES + if pole { 0 } else { slice % SLICES }
            };
            let [a, b] = [at(band, slice), at(band, slice + 1)];
            let [c, d] = [at(band + 1, slice + 1), at(band + 1, slice)];
            // The bands at the poles are triangles.
            if band > 0 {
                faces.push([a, b, c]);
            }
            if band + 1 < BANDS {
                faces.push([a, c, d]);
            }
        }
    }
    Mesh::new(corners, faces)
}

/// Fails unless each shell of `mesh` is closed, every edge used once each way, and faces
/// outward. Returns how many shells there are.
pub(crate) fn assert_closed_shells(mesh: &Mesh) -> usize {
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    let mut shell_of: Vec<usize> = (0..mesh.vertices.len()).collect();
    fn top(shell_of: &mut [usize], mut at: usize) -> usize {
        while shell_of[at] != at {
            shell_of[at] = shell_of[shell_of[at]];
            at = shell_of[at];
        }
        at
    }
    for face in &mesh.faces {
        for side in 0..3 {
            let (a, b) = (face[side], face[(side + 1) % 3]);
            *edges.entry((a, b)).or_default() += 1;
            let (a, b) = (
                top(&mut shell_of, a as usize),
                top(&mut shell_of, b as usize),
            );
            shell_of[a] = b;
        }
    }
    for (&(a, b), &uses) in &edges {
        assert_eq!(uses, 1, "edge {a} {b}");
        assert_eq!(
            edges.get(&(b, a)),
            Some(&1),
            "edge {a} {b} has no other side"
        );
    }
    let mut volumes: HashMap<usize, f64> = HashMap::new();
    for face in &mesh.faces {
        let [a, b, c] = face.map(|corner| mesh.vertices[corner as usize].as_dvec3());
        let shell = top(&mut shell_of, face[0] as usize);
        *volumes.entry(shell).or_default() += a.dot(b.cross(c)) / 6.0;
    }
    assert!(!volumes.is_empty());
    for volume in volumes.values() {
        assert!(*volume > 0.0, "a shell of volume {volume}");
    }
    volumes.len()
}
