// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Square struts along every edge of a cubic lattice stood on a corner.

use std::collections::HashMap;

use glam::DVec3;
use vulcan_geom::{Box3, Mesh};

/// The edges of a cubic lattice turned so that its body diagonal stands upright: each strut leans
/// 35 degrees off level, so none of them starts in mid air. All three are orthonormal and right
/// handed.
const AXES: [DVec3; 3] = [
    DVec3::new(0.816_496_580_927_726, 0.0, 0.577_350_269_189_625_8),
    DVec3::new(
        -0.408_248_290_463_863,
        std::f64::consts::FRAC_1_SQRT_2,
        0.577_350_269_189_625_8,
    ),
    DVec3::new(
        -0.408_248_290_463_863,
        -std::f64::consts::FRAC_1_SQRT_2,
        0.577_350_269_189_625_8,
    ),
];

/// The faces of a box facing outwards, each with the axis it is square to and the side it is on,
/// by the numbers of its corners, whose bit `a` says that a corner is on the far side along axis `a`.
const BOX_FACES: [(usize, usize, [usize; 4]); 6] = [
    (0, 0, [0, 4, 6, 2]),
    (0, 1, [1, 3, 7, 5]),
    (1, 0, [0, 1, 5, 4]),
    (1, 1, [2, 6, 7, 3]),
    (2, 0, [0, 2, 3, 1]),
    (2, 1, [4, 5, 7, 6]),
];

/// The struts of side `side`, less than `cell`, of a lattice with cubes of edge `cell`, at the
/// nodes inside `bounds` and between them, all in millimetres, as one closed mesh.
///
/// Each node is a cube of the strut's side and each strut runs from the face of one cube to that of
/// the next, so the mesh is closed as it is made. A boolean that joins crossing bars costs far
/// more the smaller the cells are.
pub(super) fn struts(cell: f64, side: f64, bounds: &Box3) -> Mesh {
    let corners: Vec<DVec3> = (0..8)
        .map(|corner| {
            let pick = |axis: usize| match corner & (1 << axis) {
                0 => bounds.min[axis],
                _ => bounds.max[axis],
            };
            DVec3::new(pick(0), pick(1), pick(2))
        })
        .collect();
    // The numbers of the lattice planes across `axis` that reach `bounds`.
    let planes = |axis: DVec3| {
        let along = corners.iter().map(|corner| corner.dot(axis));
        let low = along.clone().fold(f64::INFINITY, f64::min);
        let high = along.fold(f64::NEG_INFINITY, f64::max);
        (low / cell).floor() as i32..=(high / cell).ceil() as i32
    };
    let mut mesh = Mesh::default();
    // The number of the first corner of the cube of each node, and the nodes in the order they
    // are made.
    let mut cubes = HashMap::new();
    let mut nodes = Vec::new();
    for i in planes(AXES[0]) {
        for j in planes(AXES[1]) {
            for k in planes(AXES[2]) {
                let numbers = [i, j, k];
                let at: DVec3 = (0..3)
                    .map(|axis| AXES[axis] * (f64::from(numbers[axis]) * cell))
                    .sum();
                if at.cmplt(bounds.min).any() || at.cmpgt(bounds.max).any() {
                    continue;
                }
                let first = mesh.vertices.len() as u32;
                mesh.vertices.extend((0..8).map(|corner| {
                    let out: DVec3 = (0..3)
                        .map(|axis| AXES[axis] * if corner & (1 << axis) == 0 { -1.0 } else { 1.0 })
                        .sum();
                    (at + out * (side / 2.0)).as_vec3()
                }));
                cubes.insert(numbers, first);
                nodes.push(numbers);
            }
        }
    }
    let mut quad = |[a, b, c, d]: [u32; 4]| mesh.faces.extend([[a, b, c], [a, c, d]]);
    for &numbers in &nodes {
        let first = cubes[&numbers];
        let next = |axis: usize, step: i32| {
            let mut other = numbers;
            other[axis] += step;
            cubes.get(&other).copied()
        };
        for (axis, far, face) in BOX_FACES {
            if next(axis, 2 * far as i32 - 1).is_none() {
                quad(face.map(|corner| first + corner as u32));
            }
        }
        for axis in 0..3 {
            let Some(other) = next(axis, 1) else {
                continue;
            };
            // The strut is a box from the far side of this cube to the near side of the next.
            let strut = |corner: usize| match corner & (1 << axis) {
                0 => first + (corner | (1 << axis)) as u32,
                _ => other + (corner & !(1 << axis)) as u32,
            };
            for (_, _, face) in BOX_FACES.iter().filter(|(across, _, _)| *across != axis) {
                quad(face.map(strut));
            }
        }
    }
    mesh
}

/// The strut's side as a share `x` of the cube's edge that fills `amount` of the space.
///
/// Three square bars through a cube, each `x` across, fill `3x² - 2x³` of it: the three bars less
/// the cube where all three meet, counted twice too many. That rises from 0 to 1 over `x` from
/// 0 to 1, so halving finds it.
pub(super) fn strut_share(amount: f64) -> f64 {
    let fill = |x: f64| 3.0 * x * x - 2.0 * x * x * x;
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..40 {
        let middle = f64::midpoint(low, high);
        if fill(middle) < amount {
            low = middle;
        } else {
            high = middle;
        }
    }
    f64::midpoint(low, high)
}
