// SPDX-License-Identifier: AGPL-3.0-only
use glam::Vec2;

use super::*;
use crate::checks::cure;
use crate::raster::{Edges, Rings, Screen, draw};

const PIXELS: [u32; 2] = [300, 300];
const PIXEL_MM: [f64; 2] = [0.1, 0.1];
const SCREEN_MM: [f64; 2] = [30.0, 30.0];

/// The ring of a box from `low` to `high`: counter-clockwise a solid, else a cavity.
fn ring(low: [f32; 2], high: [f32; 2], solid: bool) -> Vec<Vec2> {
    let mut ring = vec![
        Vec2::new(low[0], low[1]),
        Vec2::new(high[0], low[1]),
        Vec2::new(high[0], high[1]),
        Vec2::new(low[0], high[1]),
    ];
    if !solid {
        ring.reverse();
    }
    ring
}

/// The layer of `rings` as a screen, mirrored or not, shows it.
fn layer(rings: &[Vec<Vec2>], mirrored: bool) -> Cured {
    let screen = Screen {
        pixels: PIXELS,
        size_mm: SCREEN_MM,
        mirrored,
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

#[test]
fn a_thin_post_beside_a_wide_block_stays_calm() {
    let rings = [
        ring([2.0, 3.0], [3.5, 4.5], true),
        ring([10.0, 8.0], [25.0, 23.0], true),
    ];
    for mirrored in [false, true] {
        let mut grip = Grip::new(SCREEN_MM, PIXEL_MM, mirrored, 0.5, 4);
        for _ in 0..4 {
            grip.push(layer(&rings, mirrored));
        }
        let volume = grip.finish();
        let post = volume.pull_n([2.5, 3.5, 1.0]);
        let block = volume.pull_n([17.0, 15.0, 1.0]);
        assert!(post > 0.0 && block > post * 20.0, "{post} {block}");
        assert_eq!(volume.pull_n([2.5, 25.0, 1.0]), 0.0);
        assert_eq!(volume.largest_n(), block);
    }
}

/// A box 20 mm each way with walls of 1 mm and a post inside it, on a floor of `floor` solid
/// layers and under a roof of two. The vent goes through one wall on the first layers above the
/// floor. The pull of the wall and of the post 10 mm up, and of the roof.
fn hollow_box(floor: u32, vented: bool) -> [f64; 3] {
    let mut grip = Grip::new(SCREEN_MM, PIXEL_MM, false, 0.5, 40);
    for index in 0..40 {
        let mut rings = vec![ring([5.0, 5.0], [25.0, 25.0], true)];
        if (floor..38).contains(&index) {
            rings.push(ring([6.0, 6.0], [24.0, 24.0], false));
            rings.push(ring([14.0, 14.0], [15.5, 15.5], true));
        }
        if vented && (floor..floor + 4).contains(&index) {
            rings.push(ring([4.0, 14.0], [7.0, 16.0], false));
        }
        grip.push(layer(&rings, false));
    }
    let volume = grip.finish();
    [
        volume.pull_n([5.5, 20.5, 10.0]),
        volume.pull_n([14.5, 14.5, 10.0]),
        volume.pull_n([10.5, 10.5, 19.5]),
    ]
}

/// A full vacuum over 18 mm each way less the post, newtons.
const CUP_N: f64 = (18.0 * 18.0 - 1.5 * 1.5) * 0.101;

#[test]
fn the_wall_of_a_cup_is_pulled_harder_than_with_a_vent() {
    let [sealed, post, _] = hollow_box(0, false);
    let [vented, post_beside_vent, _] = hollow_box(0, true);
    assert!((sealed - vented - CUP_N).abs() < 0.5, "{sealed} {vented}");
    assert_eq!(post, post_beside_vent);
}

#[test]
fn a_hollow_closed_all_round_pulls_until_it_is_closed() {
    let [closed, _, roof] = hollow_box(2, false);
    let [vented, _, roof_beside_vent] = hollow_box(2, true);
    assert!((closed - vented - CUP_N).abs() < 0.5, "{closed} {vented}");
    assert_eq!(roof, roof_beside_vent);
}
