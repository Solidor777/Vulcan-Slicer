// SPDX-License-Identifier: AGPL-3.0-only
use glam::Vec2;

use super::*;
use crate::raster::{Edges, Rings, Screen, draw};

const PIXELS: [u32; 2] = [300, 300];
const PIXEL_MM: [f64; 2] = [0.1, 0.1];

/// The corners of a box from `low` to `high`, counter-clockwise: a solid.
fn solid(low: [f32; 2], high: [f32; 2]) -> Vec<Vec2> {
    vec![
        Vec2::new(low[0], low[1]),
        Vec2::new(high[0], low[1]),
        Vec2::new(high[0], high[1]),
        Vec2::new(low[0], high[1]),
    ]
}

/// The same box running the other way: a cavity in what is round it.
fn cavity(low: [f32; 2], high: [f32; 2]) -> Vec<Vec2> {
    let mut ring = solid(low, high);
    ring.reverse();
    ring
}

/// The layer of `rings` on a screen 30 mm square.
fn layer(rings: &[Vec<Vec2>]) -> Cured {
    let screen = Screen {
        pixels: PIXELS,
        size_mm: [30.0, 30.0],
        mirrored: false,
    };
    let edges = Edges {
        smooth: false,
        faintest_grey: 0,
        blur_mm: 0.0,
    };
    let points = rings.concat();
    let ring_ends: Vec<u32> = rings
        .iter()
        .scan(0, |end, ring| {
            *end += ring.len() as u32;
            Some(*end)
        })
        .collect();
    let cut = Rings {
        points: &points,
        ring_ends: &ring_ends,
    };
    cure(&draw(&[cut], &screen, &edges), PIXELS, PIXEL_MM)
}

/// Ten layers of one block, joined from layer 5 on by `late`.
fn joined_late(late: Vec<Vec2>) -> Findings {
    let block = solid([2.0, 2.0], [7.0, 7.0]);
    let mut climb = Climb::new();
    for index in 0..10 {
        let mut rings = vec![block.clone()];
        if index >= 5 {
            rings.push(late.clone());
        }
        climb.push(layer(&rings), 0.5);
    }
    climb.finish()
}

#[test]
fn a_block_that_starts_in_the_air_is_an_island() {
    let found = joined_late(solid([15.0, 4.0], [19.0, 8.0]));

    assert_eq!(found.islands.len(), 1, "{:?}", found.islands);
    let island = &found.islands[0];
    assert_eq!(island.layer, 5);
    let [x, y] = island.at_mm;
    assert!(
        (15.0..19.0).contains(&x) && (4.0..8.0).contains(&y),
        "inside the second block, got {:?}",
        island.at_mm
    );
}

#[test]
fn touching_by_a_side_is_no_island() {
    let found = joined_late(solid([2.0, 7.0], [7.0, 11.0]));

    assert_eq!(found.islands, []);
}

#[test]
fn a_cup_upside_down_pulls_and_a_drilled_one_does_not() {
    // A box 20 mm each way with walls of 1 mm, its last two layers solid. The drill goes
    // through one wall on the first layers.
    let climb = |drilled: bool| {
        let mut climb = Climb::new();
        for index in 0..40 {
            let mut rings = vec![solid([5.0, 5.0], [25.0, 25.0])];
            if index < 38 {
                rings.push(cavity([6.0, 6.0], [24.0, 24.0]));
            }
            if drilled && index < 4 {
                rings.push(cavity([4.0, 14.0], [7.0, 16.0]));
            }
            climb.push(layer(&rings), 0.5);
        }
        climb.finish()
    };

    let sealed = climb(false);
    assert_eq!(sealed.cups.len(), 1, "{:?}", sealed.cups);
    let force_n = sealed.cups[0].force_n;
    assert!(
        (force_n / (324.0 * 0.101) - 1.0).abs() < 0.03,
        "a full vacuum over 324 mm2, got {force_n} N"
    );
    assert_eq!(climb(true).cups, []);
}
