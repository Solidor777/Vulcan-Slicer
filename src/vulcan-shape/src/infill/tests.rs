// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the patterns that stand in a cavity.

use glam::{DVec3, Vec3};
use vulcan_geom::surface::SurfaceTree;

use super::*;
use crate::solid::Solid;
use crate::solid::tests::{cuboid, run};

/// The cavity of a cube of 40 mm around the origin: it faces into its space.
fn cavity() -> Mesh {
    let mut mesh = cuboid(Vec3::ZERO, [Vec3::X * 20.0, Vec3::Y * 20.0, Vec3::Z * 20.0]);
    for face in &mut mesh.faces {
        face.swap(1, 2);
    }
    mesh
}

/// The pattern of 8 mm cells and a quarter of the space in [`cavity`].
fn filled(pattern: InfillPattern, up: DVec3, task: &TaskContext) -> Mesh {
    let settings = InfillSettings {
        pattern,
        cell_mm: 8.0,
        amount: 0.25,
    };
    infill(&cavity(), DVec3::ONE, up, &settings, task).expect("a pattern")
}

#[test]
fn a_pattern_fills_its_share() {
    for pattern in [
        InfillPattern::Honeycomb,
        InfillPattern::Grid,
        InfillPattern::Struts,
    ] {
        let volume = run(move |task| {
            let mesh = filled(pattern, DVec3::Z, task);
            Solid::of_closed(0, &mesh, task)
                .expect("closed")
                .volume_mm3()
        });
        let share = volume / 64_000.0;
        assert!((0.2..=0.3).contains(&share), "{pattern:?} fills {share}");
    }
}

/// The columns of points along one side of the cavity, and the space between them, mm.
const COLUMNS: usize = 200;
const SPACING_MM: f64 = 40.0 / COLUMNS as f64;

/// The level cuts through the cavity, 0.5 mm apart from 0.5 mm above its floor.
const LEVELS: usize = 79;

/// For each point of each level cut, the lowest first, whether it lies outside `mesh`.
fn empty_points(mesh: &Mesh, task: &TaskContext) -> Vec<bool> {
    let tree = SurfaceTree::new(mesh, task).expect("not cancelled");
    let mut empty = vec![true; COLUMNS * COLUMNS * LEVELS];
    // Off the middle between two columns, so that no line runs along an edge.
    let place = |column: usize, off: f64| -20.0 + (column as f64 + off) * SPACING_MM;
    for row in 0..COLUMNS {
        for column in 0..COLUMNS {
            let mut crossings = Vec::new();
            let mut z = -21.0;
            while let Some(hit) = tree.first_hit(
                mesh,
                DVec3::new(place(column, 0.5137), place(row, 0.5071), z),
                DVec3::Z,
                42.0,
            ) {
                crossings.push(hit.at.z);
                z = hit.at.z + 1e-3;
            }
            for level in 0..LEVELS {
                let height = -19.5 + 0.5 * level as f64;
                let below = crossings.iter().filter(|&&at| at < height).count();
                empty[(level * COLUMNS + row) * COLUMNS + column] = below % 2 == 0;
            }
        }
    }
    empty
}

/// The empty points of `empty` that one can reach from the first of them, over neighbours.
fn reached(empty: &[bool]) -> usize {
    let Some(first) = empty.iter().position(|&empty| empty) else {
        return 0;
    };
    let mut seen = vec![false; empty.len()];
    seen[first] = true;
    let mut open = vec![first];
    let mut count = 0;
    while let Some(at) = open.pop() {
        count += 1;
        let (column, row) = (at % COLUMNS, at / COLUMNS % COLUMNS);
        let layer = COLUMNS * COLUMNS;
        let neighbours = [
            (column > 0).then(|| at - 1),
            (column + 1 < COLUMNS).then(|| at + 1),
            (row > 0).then(|| at - COLUMNS),
            (row + 1 < COLUMNS).then(|| at + COLUMNS),
            at.checked_sub(layer),
            Some(at + layer),
        ];
        for next in neighbours.into_iter().flatten() {
            if next < empty.len() && empty[next] && !seen[next] {
                seen[next] = true;
                open.push(next);
            }
        }
    }
    count
}

#[test]
fn no_cell_is_shut_off_and_none_has_a_sill() {
    for pattern in [InfillPattern::Honeycomb, InfillPattern::Grid] {
        let empty = run(move |task| empty_points(&filled(pattern, DVec3::Z, task), task));
        let points = |empty: &[bool]| empty.iter().filter(|&&empty| empty).count();
        let lowest = &empty[..COLUMNS * COLUMNS];
        assert_eq!(
            reached(lowest),
            points(lowest),
            "{pattern:?} above the floor"
        );
        assert_eq!(reached(&empty), points(&empty), "{pattern:?} as a whole");
    }
}

#[test]
fn a_turned_model_gets_an_upright_pattern() {
    let (along_x, along_z) = run(|task| {
        let mesh = filled(InfillPattern::Grid, DVec3::X, task);
        let tree = SurfaceTree::new(&mesh, task).expect("not cancelled");
        // The share of the lines through the cavity along `axis` that meet no wall.
        let clear = |axis: usize| {
            const LINES: usize = 40;
            let place = |line: usize| -20.0 + (line as f64 + 0.5137) * (40.0 / LINES as f64);
            let mut clear = 0;
            for first in 0..LINES {
                for second in 0..LINES {
                    let mut from = DVec3::ZERO;
                    from[axis] = -19.9;
                    from[(axis + 1) % 3] = place(first);
                    from[(axis + 2) % 3] = place(second);
                    let mut direction = DVec3::ZERO;
                    direction[axis] = 1.0;
                    let hit = tree.first_hit(&mesh, from, direction, 39.8);
                    clear += usize::from(hit.is_none());
                }
            }
            clear as f64 / (LINES * LINES) as f64
        };
        (clear(0), clear(2))
    });
    assert!(along_x > 0.5, "cells run along X: {along_x}");
    assert!(along_z < 0.25, "walls stand across Z: {along_z}");
}
