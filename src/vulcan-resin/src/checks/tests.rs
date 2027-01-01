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

/// Gives `climb` the next layer as a check does, with what it reaches beyond the one under it.
fn take(climb: &mut Climb, layer: Cured, thickness_mm: f64) {
    let beyond = Beyond::of(&layer, climb.newest(), &Default::default(), 0.0);
    climb.push(layer, beyond, thickness_mm);
}

/// Ten layers of one block, joined from layer 5 on by `late`.
fn joined_late(late: Vec<Vec2>) -> Findings {
    let block = solid([2.0, 2.0], [7.0, 7.0]);
    let mut climb = Climb::new(PIXEL_MM, 0.5);
    for index in 0..10 {
        let mut rings = vec![block.clone()];
        if index >= 5 {
            rings.push(late.clone());
        }
        take(&mut climb, layer(&rings), 0.5);
    }
    climb.finish()
}

#[test]
fn a_block_that_starts_in_the_air_is_an_island() {
    let found = joined_late(solid([15.0, 4.0], [19.0, 8.0]));

    assert_eq!(found.islands.len(), 1, "{:?}", found.islands);
    let island = &found.islands[0];
    assert_eq!(island.layers, 5..6);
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
        let mut climb = Climb::new(PIXEL_MM, 0.5);
        for index in 0..40 {
            let mut rings = vec![solid([5.0, 5.0], [25.0, 25.0])];
            if index < 38 {
                rings.push(cavity([6.0, 6.0], [24.0, 24.0]));
            }
            if drilled && index < 4 {
                rings.push(cavity([4.0, 14.0], [7.0, 16.0]));
            }
            take(&mut climb, layer(&rings), 0.5);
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
    let mut climb = Climb::new(PIXEL_MM, 0.5);
    for index in 0..14 {
        let mut rings = vec![solid([5.0, 5.0], [17.0, 17.0])];
        rings.extend(inside(index));
        take(&mut climb, layer(&rings), 0.5);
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
    let mut climb = Climb::new([0.1; 2], 0.05);
    take(&mut climb, cured(std::slice::from_ref(&block)), 0.05);
    // A pixel two pixels off the block, which the next layer joins to it, and the point of a pin.
    take(
        &mut climb,
        cured(&[
            block,
            solid([1.2, 0.2], [1.3, 0.3]),
            solid([3.0, 3.0], [3.1, 3.1]),
        ]),
        0.05,
    );
    for wide in [3.2, 3.3] {
        take(
            &mut climb,
            cured(&[
                solid([0.2, 0.2], [1.4, 1.0]),
                solid([3.0, 3.0], [wide, wide]),
            ]),
            0.05,
        );
    }

    let islands = climb.finish().islands;
    assert_eq!(islands.len(), 1, "{islands:?}");
    assert_eq!(islands[0].layers, 2..3);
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
    let mut climb = Climb::new([0.137; 2], 0.05);
    take(&mut climb, cured(std::slice::from_ref(&block)), 0.05);

    take(
        &mut climb,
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

/// The side of a pixel and the height of a layer of the fine screen, millimetres.
const FINE_MM: f64 = 0.05;

/// The layer of `rings` on a screen 20 mm square with pixels of `FINE_MM`.
fn fine(rings: &[Vec<Vec2>]) -> Cured {
    let screen = Screen {
        pixels: [400, 400],
        size_mm: [20.0, 20.0],
        mirrored: false,
    };
    let edges = Edges {
        smooth: false,
        faintest_grey: 0,
        blur_mm: 0.0,
    };
    let points = rings.concat();
    let ring_ends: Vec<u32> = (1..=rings.len() as u32).map(|ring| ring * 4).collect();
    let cut = Rings {
        points: &points,
        ring_ends: &ring_ends,
    };
    cure(&draw(&[cut], &screen, &edges), screen.pixels, [FINE_MM; 2])
}

/// What a climb over `layers` of the fine screen finds.
fn fine_climb(layers: impl IntoIterator<Item = Vec<Vec<Vec2>>>) -> Findings {
    let mut climb = Climb::new([FINE_MM; 2], FINE_MM);
    for rings in layers {
        take(&mut climb, fine(&rings), FINE_MM);
    }
    climb.finish()
}

#[test]
fn a_wide_layer_on_a_thin_tip_is_no_island() {
    let tip = solid([9.8, 9.8], [10.15, 10.15]);
    let wide = solid([5.0, 5.0], [15.0, 15.0]);

    let found = fine_climb([vec![tip], vec![wide]]);

    assert!(found.islands.is_empty(), "{:?}", found.islands);
    assert_eq!(found.overhangs.len(), 1);
}

#[test]
fn a_piece_that_barely_touches_is_an_island() {
    let block = solid([2.0, 2.0], [4.0, 4.0]);
    // It shares the pixel at the block's corner.
    let small = solid([3.95, 3.95], [4.95, 4.95]);

    let found = fine_climb([vec![block], vec![small]]);

    assert_eq!(found.islands.len(), 1, "{:?}", found.islands);
}

#[test]
fn a_ledge_past_the_reach_is_an_overhang() {
    let depth_mm = 6.0;
    let ledge = |past_mm: f32| {
        let wall = solid([2.0, 2.0], [4.0, 8.0]);
        let wide = solid([2.0, 2.0], [4.0 + past_mm, 8.0]);
        fine_climb([vec![wall], vec![wide]])
    };

    let found = ledge(5.0);

    let [overhang] = &found.overhangs[..] else {
        panic!("one overhang, not {:?}", found.overhangs);
    };
    assert!(
        (overhang.area_mm2 / (3.5 * depth_mm) - 1.0).abs() < 0.05,
        "{} mm2",
        overhang.area_mm2
    );
    // The free edge runs from y 2 to 8 at x 9.
    let [x, y] = overhang.at_mm;
    assert!(
        (x - 9.0).abs() < 0.2 && (y - 5.0).abs() < 0.2,
        "the middle of the free edge, got {:?}",
        overhang.at_mm
    );
    assert_eq!(ledge(1.4).overhangs, []);
}

#[test]
fn a_tilted_underside_is_one_overhang() {
    // A block whose underside goes on 2 mm further on each layer, and 3 mm on the last one.
    let ends = [4.0, 6.0, 8.0, 10.0, 12.0, 15.0];
    let found = fine_climb(ends.map(|end| vec![solid([2.0, 2.0], [end, 8.0])]));

    let [overhang] = &found.overhangs[..] else {
        panic!("one overhang, not {:?}", found.overhangs);
    };
    assert_eq!(overhang.layers, 1..6);
    // Its farthest spot stands with the layer it is on.
    assert_eq!(overhang.layer, 5);
    assert!(overhang.at_mm[0] > 14.0, "{:?}", overhang.at_mm);
}

#[test]
fn an_island_says_how_many_layers_part_it() {
    let block = solid([2.0, 2.0], [4.0, 4.0]);
    let parted = |empty: usize| {
        let mut layers = vec![vec![block.clone()]];
        layers.extend(std::iter::repeat_n(Vec::new(), empty));
        layers.push(vec![block.clone()]);
        let found = fine_climb(layers);
        let [island] = &found.islands[..] else {
            panic!("one island, not {:?}", found.islands);
        };
        (island.gap_layers, found.lit)
    };

    assert_eq!(parted(2), (Some(2), vec![true, false, false, true]));
    assert_eq!(parted(3).0, None);
}

#[test]
fn a_cup_knows_its_ends_and_cells() {
    // A bowl: a floor of four layers, then walls round a hollow of 5 x 5 mm.
    let found = fine_climb((0..40).map(|index| {
        let mut rings = vec![solid([2.0, 2.0], [9.0, 9.0])];
        if index >= 4 {
            rings.push(cavity([3.0, 3.0], [8.0, 8.0]));
        }
        rings
    }));

    let [cup] = &found.cups[..] else {
        panic!("one cup, not {:?}", found.cups);
    };
    assert_eq!(cup.layers, 4..40);
    // Rows run from the top of the screen, 20 mm up.
    let row = ((20.0 - 5.5) / FINE_MM) as u32;
    assert!(cup.extent.holds(20, (5.5 / FINE_MM) as u32, row));
    assert!(!cup.extent.holds(20, (2.5 / FINE_MM) as u32, row));
}
