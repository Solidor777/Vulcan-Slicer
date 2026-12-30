// SPDX-License-Identifier: AGPL-3.0-only

mod analytic_areas;

use glam::Vec2;

use super::*;

/// 8 x 4 pixels of 1 mm.
const SCREEN: Screen = Screen {
    pixels: [8, 4],
    size_mm: [8.0, 4.0],
    mirrored: false,
};

const SMOOTH: Edges = Edges {
    smooth: true,
    faintest_grey: 0,
    blur_mm: 0.0,
};

/// The corners and ring ends of rectangles given as `[x0, y0, x1, y1]` in millimetres, each with
/// the solid on its left.
fn rectangles(boxes: &[[f32; 4]]) -> (Vec<Vec2>, Vec<u32>) {
    let mut points = Vec::new();
    let mut ring_ends = Vec::new();
    for &[x0, y0, x1, y1] in boxes {
        points.extend([(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(Vec2::from));
        ring_ends.push(points.len() as u32);
    }
    (points, ring_ends)
}

/// Draws one cut for each list of rectangles.
fn drawn(cuts: &[&[[f32; 4]]], edges: Edges) -> LayerRuns {
    let shapes: Vec<_> = cuts.iter().map(|boxes| rectangles(boxes)).collect();
    let rings: Vec<Rings<'_>> = shapes
        .iter()
        .map(|(points, ring_ends)| Rings { points, ring_ends })
        .collect();
    draw(&rings, &SCREEN, &edges)
}

/// Every pixel of a layer, row by row.
fn pixels(runs: &LayerRuns) -> Vec<u8> {
    runs.picture([0.0, 0.0], [1.0; 2], [runs.width(), runs.height()])
}

/// The row from 1 to 2 mm, the third from the far edge.
fn row(runs: &LayerRuns) -> Vec<u8> {
    pixels(runs)[16..24].to_vec()
}

#[test]
fn a_half_covered_pixel_is_half_grey() {
    let layer = drawn(&[&[[1.0, 1.0, 2.5, 2.0]]], SMOOTH);
    assert_eq!(row(&layer), [0, 255, 128, 0, 0, 0, 0, 0]);
}

#[test]
fn edges_off_gives_only_black_and_white() {
    let hard = Edges {
        smooth: false,
        ..SMOOTH
    };
    // Pixel 2 has its centre outside, pixel 4 inside.
    let layer = drawn(&[&[[1.0, 1.0, 2.4, 2.0], [4.4, 1.0, 5.0, 2.0]]], hard);
    assert_eq!(row(&layer), [0, 255, 0, 0, 255, 0, 0, 0]);
}

#[test]
fn the_faintest_grey_lifts_a_faint_pixel() {
    let lifted = Edges {
        faintest_grey: 100,
        ..SMOOTH
    };
    let layer = drawn(&[&[[1.0, 1.0, 2.05, 2.0]]], lifted);
    assert_eq!(row(&layer), [0, 255, 100, 0, 0, 0, 0, 0]);
}

#[test]
fn a_mirrored_screen_flips_a_layer_left_to_right() {
    let (points, ring_ends) = rectangles(&[[1.0, 1.0, 2.5, 2.0]]);
    let rings = Rings {
        points: &points,
        ring_ends: &ring_ends,
    };
    let screen = Screen {
        mirrored: true,
        ..SCREEN
    };

    let layer = draw(&[rings], &screen, &SMOOTH);
    assert_eq!(row(&layer), [0, 0, 0, 0, 0, 128, 255, 0]);
}

#[test]
fn a_blur_leaves_no_pixel_under_the_faintest_grey() {
    let edges = Edges {
        faintest_grey: 100,
        blur_mm: 1.0,
        ..SMOOTH
    };
    let layer = drawn(&[&[[0.0, 0.0, 4.0, 4.0]]], edges);
    assert_eq!(row(&layer)[2..6], [255, 170, 100, 0]);
}

#[test]
fn a_blur_of_one_pixel_spreads_an_edge() {
    let blurred = Edges {
        blur_mm: 1.0,
        ..SMOOTH
    };
    // Full height, so the two middle rows see only the edge at x = 4 mm.
    let layer = drawn(&[&[[0.0, 0.0, 4.0, 4.0]]], blurred);
    assert_eq!(row(&layer)[2..6], [255, 170, 85, 0]);
}

#[test]
fn four_cuts_give_their_mean() {
    let covered: &[[f32; 4]] = &[[1.0, 1.0, 2.0, 2.0]];
    let layer = drawn(&[covered, covered, covered, &[]], SMOOTH);
    assert_eq!(row(&layer), [0, 191, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn overlapping_rings_are_solid_and_a_cavity_is_empty() {
    // Two boxes that share pixels 2 and 3, and in them a ring running the other way.
    let (mut points, mut ring_ends) = rectangles(&[[0.0, 1.0, 4.0, 2.0], [2.0, 1.0, 7.0, 2.0]]);
    points.extend([(5.0, 1.0), (5.0, 2.0), (6.0, 2.0), (6.0, 1.0)].map(Vec2::from));
    ring_ends.push(points.len() as u32);
    let rings = Rings {
        points: &points,
        ring_ends: &ring_ends,
    };

    let layer = draw(&[rings], &SCREEN, &SMOOTH);
    assert_eq!(row(&layer), [255, 255, 255, 255, 255, 0, 255, 0]);
}

#[test]
fn a_zoomed_out_picture_keeps_a_one_pixel_wall() {
    let layer = drawn(&[&[[5.0, 0.0, 6.0, 4.0]]], SMOOTH);
    assert_eq!(layer.picture([0.0, 0.0], [4.0; 2], [2, 1]), [0, 255]);
}
