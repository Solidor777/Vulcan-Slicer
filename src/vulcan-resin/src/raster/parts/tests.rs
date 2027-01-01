// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the parts of a layer.

use glam::Vec2;

use super::*;
use crate::raster::{Edges, Rings, Screen, draw};

const SCREEN: Screen = Screen {
    pixels: [24, 12],
    size_mm: [24.0, 12.0],
    mirrored: false,
};

const SMOOTH: Edges = Edges {
    smooth: true,
    faintest_grey: 1,
    blur_mm: 0.0,
};

/// Boxes given as [left, near, right, far] in millimetres, drawn together.
fn boxes(boxes: &[[f32; 4]]) -> LayerRuns {
    let points: Vec<Vec2> = boxes
        .iter()
        .flat_map(|&[left, near, right, far]| {
            [[left, near], [right, near], [right, far], [left, far]].map(Vec2::from)
        })
        .collect();
    let ring_ends: Vec<u32> = (1..=boxes.len() as u32).map(|ring| ring * 4).collect();
    let rings = Rings {
        points: &points,
        ring_ends: &ring_ends,
    };
    draw(&[rings], &SCREEN, &SMOOTH)
}

/// Every pixel of a layer in reading order.
fn expanded(layer: &LayerRuns) -> Vec<u8> {
    layer
        .runs()
        .flat_map(|run| std::iter::repeat_n(run.grey, run.length as usize))
        .collect()
}

#[test]
fn every_pixel_gets_the_time_of_its_part() {
    let third = 1.0 / 3.0;
    let model = [2.0 + third, 2.0 + third, 12.0 + third, 8.0 + third];
    let support = [9.0 + third, 4.0 + third, 20.0 + third, 10.0 + third];
    let models = boxes(&[model]);
    let supports = boxes(&[support]);
    let whole = boxes(&[model, support]);
    let dark = boxes(&[]);
    let model_s = 2.0;

    for support_s in [3.0, 1.5] {
        let (first_s, added_s, models_more, supports_more) = if support_s > model_s {
            (model_s, support_s - model_s, &dark, &supports)
        } else {
            (support_s, model_s - support_s, &models, &dark)
        };
        let later = later_picture(&whole, &models, models_more, supports_more);
        assert_eq!(whole.brightest(&later), whole, "supports of {support_s} s");

        let pixels = expanded(&whole)
            .into_iter()
            .zip(expanded(&models))
            .zip(expanded(&later));
        for (at, ((in_whole, in_model), in_later)) in pixels.enumerate() {
            let seconds = f64::from(u8::from(in_whole > 0)) * first_s
                + f64::from(u8::from(in_later > 0)) * added_s;
            let expected = match (in_model > 0, in_whole > 0) {
                (true, _) => model_s,
                (false, true) => support_s,
                (false, false) => 0.0,
            };
            assert_eq!(seconds, expected, "pixel {at}, supports of {support_s} s");
        }
    }
}
