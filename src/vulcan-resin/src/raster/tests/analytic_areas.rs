// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors

use glam::Vec2;

use super::super::*;
use super::pixels;

const PITCH_MM: f64 = 0.1;

const SCREEN: Screen = Screen {
    pixels: [200, 200],
    size_mm: [20.0, 20.0],
    mirrored: false,
};

/// A regular `corners`-gon of radius `radius` millimetres, wound counter-clockwise. Its area is
/// exactly `corners / 2 * radius^2 * sin(2 pi / corners)`.
fn polygon(centre: Vec2, radius: f32, corners: u32) -> (Vec<Vec2>, f64) {
    let step = std::f32::consts::TAU / corners as f32;
    let ring = (0..corners)
        .map(|i| centre + radius * Vec2::from_angle(step * i as f32))
        .collect();
    let area = f64::from(corners) / 2.0
        * f64::from(radius).powi(2)
        * (std::f64::consts::TAU / f64::from(corners)).sin();
    (ring, area)
}

fn layer(rings: &[&[Vec2]], smooth: bool) -> LayerRuns {
    let points = rings.concat();
    let ring_ends: Vec<u32> = rings
        .iter()
        .scan(0, |end, ring| {
            *end += ring.len() as u32;
            Some(*end)
        })
        .collect();
    let edges = Edges {
        smooth,
        faintest_grey: 0,
        blur_mm: 0.0,
    };
    let cut = Rings {
        points: &points,
        ring_ends: &ring_ends,
    };
    draw(&[cut], &SCREEN, &edges)
}

/// Area the layer exposes, in square millimetres.
fn exposed_mm2(runs: &LayerRuns) -> f64 {
    runs.area_px() * PITCH_MM * PITCH_MM
}

/// The grey of the pixel holding the plate point `x`, `y`, millimetres.
fn grey_at(runs: &LayerRuns, x: f64, y: f64) -> u8 {
    let column = (x / PITCH_MM) as usize;
    let row = ((20.0 - y) / PITCH_MM) as usize;
    pixels(runs)[row * 200 + column]
}

#[test]
fn a_disc_exposes_the_area_its_polygon_encloses() {
    let (disc, expected) = polygon(Vec2::new(10.03, 9.97), 5.03, 720);
    let found = exposed_mm2(&layer(&[&disc], true));

    let error = (found - expected).abs() / expected;
    assert!(
        error < 1e-4,
        "a 720-gon of radius 5.03 mm encloses {expected:.4} mm^2, got {found:.4} mm^2"
    );
}

#[test]
fn anti_aliasing_is_an_order_of_magnitude_more_accurate_than_binary() {
    let (disc, expected) = polygon(Vec2::new(10.03, 9.97), 5.03, 720);

    let error = |smooth| (exposed_mm2(&layer(&[&disc], smooth)) - expected).abs() / expected;
    let smooth = error(true);
    let binary = error(false);

    assert!(
        smooth * 10.0 < binary,
        "coverage shading was off by {smooth:.5}, binary by {binary:.5}"
    );
}

#[test]
fn exact_area_coverage_is_accurate_in_both_directions() {
    // A thin wedge is almost all near-horizontal edge, so its area is the strongest statement
    // about the vertical direction the rasteriser can make.
    let wedge = [
        Vec2::new(2.0, 2.0),
        Vec2::new(14.0, 2.0),
        Vec2::new(14.0, 2.37),
    ];
    // Half of a 12 mm by 0.37 mm rectangle.
    let expected = 0.5 * 12.0 * 0.37;
    let found = exposed_mm2(&layer(&[&wedge], true));

    assert!(
        (found - expected).abs() / expected < 1e-3,
        "a wedge of {expected:.4} mm^2, got {found:.4} mm^2"
    );
}

#[test]
fn a_hole_stays_dark_and_costs_its_own_area() {
    let (outer, outer_area) = polygon(Vec2::new(10.0, 10.0), 6.0, 360);
    let (mut hole, hole_area) = polygon(Vec2::new(10.0, 10.0), 2.0, 360);
    hole.reverse();

    let ring = layer(&[&outer, &hole], true);
    let found = exposed_mm2(&ring);
    let expected = outer_area - hole_area;
    assert!(
        (found - expected).abs() / expected < 1e-3,
        "ring of {expected:.4} mm^2, got {found:.4} mm^2"
    );
    assert_eq!(grey_at(&ring, 10.0, 10.0), 0, "the centre of the hole");
}

#[test]
fn two_overlapping_bodies_expose_their_union_not_their_difference() {
    let (left, area) = polygon(Vec2::new(8.0, 10.0), 4.0, 360);
    let (right, _) = polygon(Vec2::new(11.0, 10.0), 4.0, 360);

    let both = layer(&[&left, &right], true);
    let found = exposed_mm2(&both);
    assert!(
        found > area && found < area * 2.0,
        "two overlapping discs of {area:.3} mm^2 must expose their union, got {found:.3}"
    );
    // Even-odd would darken the lens where they overlap.
    assert_eq!(grey_at(&both, 9.55, 10.0), 255);
}

#[test]
fn the_picture_starts_at_the_far_edge_of_the_plate() {
    // A square at the plate origin must land in the last row.
    let square = [
        Vec2::new(0.0, 0.0),
        Vec2::new(2.0, 0.0),
        Vec2::new(2.0, 2.0),
        Vec2::new(0.0, 2.0),
    ];
    let found = pixels(&layer(&[&square], true));

    assert_eq!(
        found[199 * 200],
        255,
        "the first pixel of the last row is lit"
    );
    assert_eq!(found[0], 0, "the first row is not");
}
