// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Square cells on a lattice anchored at the origin.

use std::collections::HashMap;

use glam::DVec2;
use vulcan_geom::Box3;

use super::lattice::{Layout, Wall};

/// The walls, `wall` thick, between squares of side `cell` that reach into `bounds`. All in
/// millimetres.
pub(super) fn layout(cell: f64, wall: f64, bounds: &Box3) -> Layout {
    let pitch = cell + wall;
    let steps = |axis: usize| {
        let first = (bounds.min[axis] / pitch).floor() as i32 - 1;
        first..=(bounds.max[axis] / pitch).ceil() as i32
    };
    let mut layout = Layout {
        points: Vec::new(),
        walls: Vec::new(),
        junctions: Vec::new(),
    };
    let mut corners = HashMap::new();
    // The corners of the square where the walls through the lattice point (i, j) meet, from the
    // one at low x and low y, counterclockwise.
    let mut junction = |layout: &mut Layout, i: i32, j: i32| -> [u32; 4] {
        *corners.entry((i, j)).or_insert_with(|| {
            let centre = DVec2::new(f64::from(i), f64::from(j)) * pitch;
            let first = layout.points.len() as u32;
            let square = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
            layout
                .points
                .extend(square.map(|(x, y)| centre + DVec2::new(x, y) * (wall / 2.0)));
            layout.junctions.push((first..first + 4).collect());
            [first, first + 1, first + 2, first + 3]
        })
    };
    for i in steps(0) {
        for j in steps(1) {
            let centre = DVec2::new(f64::from(i) + 0.5, f64::from(j) + 0.5) * pitch;
            let here = junction(&mut layout, i, j);
            // The wall up from the lattice point, and the one to its right.
            let above = junction(&mut layout, i, j + 1);
            layout.walls.push(Wall {
                middle: DVec2::new(f64::from(i) * pitch, centre.y),
                normal: DVec2::X,
                ends: [[here[3], here[2]], [above[0], above[1]]],
            });
            let right = junction(&mut layout, i + 1, j);
            layout.walls.push(Wall {
                middle: DVec2::new(centre.x, f64::from(j) * pitch),
                normal: DVec2::Y,
                ends: [[right[0], right[3]], [here[1], here[2]]],
            });
        }
    }
    layout
}
