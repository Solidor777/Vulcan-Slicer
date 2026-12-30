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

/// A box 12 mm each way and 7 mm tall, its floor and ceiling 1 mm, with the holes that
/// `inside` gives for each of its 14 layers.
fn boxed(inside: impl Fn(u32) -> Vec<Vec<Vec2>>) -> Findings {
    let mut climb = Climb::new();
    for index in 0..14 {
        let mut rings = vec![solid([5.0, 5.0], [17.0, 17.0])];
        rings.extend(inside(index));
        climb.push(layer(&rings), 0.5);
    }
    climb.finish()
}

/// The room of 10 x 10 x 5 mm between the floor and the ceiling.
fn room(index: u32) -> Vec<Vec<Vec2>> {
    if (2..12).contains(&index) {
        vec![cavity([6.0, 6.0], [16.0, 16.0])]
    } else {
        Vec::new()
    }
}

/// The one pocket of `found`, which holds `volume_mm3` within 2 % and is inside the room.
fn assert_one_pocket(found: &Findings, volume_mm3: f64) {
    assert_eq!(found.pockets.len(), 1, "{:?}", found.pockets);
    let pocket = &found.pockets[0];
    assert!(
        (pocket.volume_mm3 / volume_mm3 - 1.0).abs() < 0.02,
        "{volume_mm3} mm3, got {pocket:?}"
    );
    let [x, y] = pocket.at_mm;
    assert_eq!(pocket.layer, 2);
    assert!(
        (6.0..16.0).contains(&x) && (6.0..16.0).contains(&y),
        "{pocket:?}"
    );
}

#[test]
fn a_closed_box_traps_its_volume() {
    assert_one_pocket(&boxed(room), 500.0);
}

#[test]
fn one_hole_at_the_bottom_lets_it_out() {
    let found = boxed(|index| {
        if index < 2 {
            vec![cavity([9.5, 9.5], [12.5, 12.5])]
        } else {
            room(index)
        }
    });

    assert_eq!(found.pockets, []);
}

#[test]
fn two_chambers_joined_higher_up_are_one_pocket() {
    // A wall of 1 mm stands in the lower half of the room.
    let found = boxed(|index| {
        if (2..7).contains(&index) {
            vec![
                cavity([6.0, 6.0], [10.0, 16.0]),
                cavity([11.0, 6.0], [16.0, 16.0]),
            ]
        } else {
            room(index)
        }
    });

    assert_one_pocket(&found, 475.0);
}

#[test]
fn a_lone_coarse_pixel_is_no_island_and_two_joined_ones_are() {
    let screen = Screen {
        pixels: [40, 40],
        size_mm: [40.0 * 0.137; 2],
        mirrored: false,
    };
    let edges = Edges {
        smooth: false,
        faintest_grey: 0,
        blur_mm: 0.0,
    };
    // A box over whole pixels, `low` to `high`.
    let over = |low: [f32; 2], high: [f32; 2]| {
        solid(
            low.map(|pixel| pixel * 0.137),
            high.map(|pixel| pixel * 0.137),
        )
    };
    let cured = |rings: &[Vec<Vec2>]| {
        let points = rings.concat();
        let ring_ends: Vec<u32> = (1..=rings.len() as u32).map(|ring| ring * 4).collect();
        let cut = Rings {
            points: &points,
            ring_ends: &ring_ends,
        };
        cure(&draw(&[cut], &screen, &edges), screen.pixels, [0.137; 2])
    };
    let block = over([2.0, 2.0], [10.0, 10.0]);
    let mut climb = Climb::new();
    climb.push(cured(std::slice::from_ref(&block)), 0.05);

    climb.push(
        cured(&[
            block,
            over([20.0, 20.0], [21.0, 21.0]),
            over([30.0, 30.0], [32.0, 31.0]),
        ]),
        0.05,
    );
    let found = climb.finish();

    assert_eq!(found.islands.len(), 1, "{:?}", found.islands);
    let two_pixels = 2.0 * 0.137 * 0.137;
    assert!(
        (found.islands[0].area_mm2 - two_pixels).abs() < 1e-9,
        "{:?}",
        found.islands
    );
}

#[test]
fn a_point_is_an_island_once_it_has_grown_and_a_grain_at_the_rim_is_none() {
    let screen = Screen {
        pixels: [40, 40],
        size_mm: [4.0; 2],
        mirrored: false,
    };
    let edges = Edges {
        smooth: false,
        faintest_grey: 0,
        blur_mm: 0.0,
    };
    let cured = |rings: &[Vec<Vec2>]| {
        let points = rings.concat();
        let ring_ends: Vec<u32> = (1..=rings.len() as u32).map(|ring| ring * 4).collect();
        let cut = Rings {
            points: &points,
            ring_ends: &ring_ends,
        };
        cure(&draw(&[cut], &screen, &edges), screen.pixels, [0.1; 2])
    };
    let block = solid([0.2, 0.2], [1.0, 1.0]);
    let mut climb = Climb::new();
    climb.push(cured(std::slice::from_ref(&block)), 0.05);
    // A pixel two pixels off the block, which the next layer joins to it, and the point of a pin.
    climb.push(
        cured(&[
            block,
            solid([1.2, 0.2], [1.3, 0.3]),
            solid([3.0, 3.0], [3.1, 3.1]),
        ]),
        0.05,
    );
    for wide in [3.2, 3.3] {
        climb.push(
            cured(&[
                solid([0.2, 0.2], [1.4, 1.0]),
                solid([3.0, 3.0], [wide, wide]),
            ]),
            0.05,
        );
    }

    let islands = climb.finish().islands;
    assert_eq!(islands.len(), 1, "{islands:?}");
    assert_eq!(islands[0].layer, 2);
}
