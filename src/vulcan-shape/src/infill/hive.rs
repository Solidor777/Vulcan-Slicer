// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Hexagonal cells on a triangular lattice anchored at the origin.

use std::collections::HashMap;

use glam::DVec2;
use vulcan_geom::Box3;

use super::lattice::{Layout, Wall};

/// The three directions from a cell to its neighbours, each the normal of two of its sides.
const NORMALS: [DVec2; 3] = [
    DVec2::new(1.0, 0.0),
    DVec2::new(0.5, 0.866_025_403_784_438_6),
    DVec2::new(-0.5, 0.866_025_403_784_438_6),
];

/// The walls, `wall` thick, between hexagons `cell` across their corners that reach into
/// `bounds`. All in millimetres.
pub(super) fn layout(cell: f64, wall: f64, bounds: &Box3) -> Layout {
    // From one cell's centre to the next: the hexagon across its flats, plus a wall.
    let pitch = cell * 3.0_f64.sqrt() / 2.0 + wall;
    let up = pitch * NORMALS[1].y;
    // The centre of the cell `column` cells along from the origin and then `row` cells up and to
    // the right.
    let centre = |(column, row): (i32, i32)| {
        let x = f64::from(column) * pitch + f64::from(row) * pitch / 2.0;
        DVec2::new(x, f64::from(row) * up)
    };
    let mut layout = Layout {
        points: Vec::new(),
        walls: Vec::new(),
        junctions: Vec::new(),
    };
    let mut corners = HashMap::new();
    // The corners of the triangle where the walls between three cells meet, counterclockwise,
    // one towards each cell.
    let mut junction = |layout: &mut Layout, cells: [(i32, i32); 3]| -> [u32; 3] {
        *corners.entry(cells).or_insert_with(|| {
            let middle = cells.map(centre).into_iter().sum::<DVec2>() / 3.0;
            let first = layout.points.len() as u32;
            layout.points.extend(cells.map(|cell_at| {
                let from = centre(cell_at);
                from + (middle - from).normalize() * (cell / 2.0)
            }));
            layout.junctions.push((first..first + 3).collect());
            [first, first + 1, first + 2]
        })
    };
    // The cells of the junction of `(c, r)` with those to its right and up right, and of the
    // junction of `(c, r)` with those up right and up left.
    let pointing_up = |c, r| [(c, r), (c + 1, r), (c, r + 1)];
    let pointing_down = |c, r| [(c, r), (c, r + 1), (c - 1, r + 1)];
    let rows = (bounds.min.y / up).floor() as i32 - 1..=(bounds.max.y / up).ceil() as i32 + 1;
    for row in rows {
        let shift = f64::from(row) * pitch / 2.0;
        let first = ((bounds.min.x - shift) / pitch).floor() as i32 - 1;
        let last = ((bounds.max.x - shift) / pitch).ceil() as i32 + 1;
        for column in first..=last {
            let north_east = junction(&mut layout, pointing_up(column, row));
            let north_west = junction(&mut layout, pointing_down(column, row));
            let south_east = junction(&mut layout, pointing_down(column + 1, row - 1));
            let west = junction(&mut layout, pointing_up(column - 1, row));
            let mut wall_to = |normal: DVec2, ends| {
                layout.walls.push(Wall {
                    middle: centre((column, row)) + normal * (pitch / 2.0),
                    normal,
                    ends,
                });
            };
            // East, between the junction below and the one above.
            wall_to(
                NORMALS[0],
                [
                    [south_east[2], south_east[1]],
                    [north_east[0], north_east[1]],
                ],
            );
            // North east.
            wall_to(
                NORMALS[1],
                [
                    [north_east[0], north_east[2]],
                    [north_west[0], north_west[1]],
                ],
            );
            // North west.
            wall_to(
                NORMALS[2],
                [[north_west[0], north_west[2]], [west[1], west[2]]],
            );
        }
    }
    layout
}
