// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Square struts along every edge of a cubic lattice stood on a corner.

use glam::DVec3;
use vulcan_geom::{Box3, Mesh};

use super::prism;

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

/// The struts of side `side` of a lattice with cubes of edge `cell`, over `bounds`, all in
/// millimetres. They overlap at the nodes.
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
    let mut struts = Mesh::default();
    for along in 0..3 {
        let direction = AXES[along];
        let (one, other) = (AXES[(along + 1) % 3], AXES[(along + 2) % 3]);
        for first in planes(one) {
            for second in planes(other) {
                let through = (one * f64::from(first) + other * f64::from(second)) * cell;
                let Some((enter, leave)) = span(through, direction, bounds) else {
                    continue;
                };
                let ring = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
                    through + direction * enter + (one * x + other * y) * (side / 2.0)
                });
                prism(&mut struts, &ring, direction * (leave - enter));
            }
        }
    }
    struts
}

/// Where the line through `through` along `direction` enters and leaves `bounds`, as distances from
/// `through`.
fn span(through: DVec3, direction: DVec3, bounds: &Box3) -> Option<(f64, f64)> {
    let (mut enter, mut leave) = (f64::NEG_INFINITY, f64::INFINITY);
    for axis in 0..3 {
        let (low, high) = (bounds.min[axis], bounds.max[axis]);
        let (at, step) = (through[axis], direction[axis]);
        if step == 0.0 {
            if at < low || at > high {
                return None;
            }
            continue;
        }
        let (a, b) = ((low - at) / step, (high - at) / step);
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
    }
    (enter < leave).then_some((enter, leave))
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
