// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors

use super::*;

fn runs_of(width: u32, greys: &[(u32, u8)]) -> LayerRuns {
    let mut builder = LayerRuns::builder(width, 1);
    for &(length, grey) in greys {
        builder.push(length, grey);
    }
    builder.finish()
}

/// Every pixel of a layer in reading order.
fn expanded(layer: &LayerRuns) -> Vec<u8> {
    layer
        .runs()
        .flat_map(|run| std::iter::repeat_n(run.grey, run.length as usize))
        .collect()
}

#[test]
fn a_pixel_lit_at_any_grey_counts_as_lit() {
    assert_eq!(runs_of(8, &[(2, 0), (3, 1), (1, 0), (2, 255)]).lit_px(), 5);
}

#[test]
fn a_layer_nobody_wrote_to_is_one_dark_run() {
    let layer = LayerRuns::builder(4, 2).finish();
    assert_eq!(
        layer.runs().collect::<Vec<_>>(),
        [Run { length: 8, grey: 0 }]
    );
    assert_eq!(layer.lit_px(), 0);
}

#[test]
fn neighbouring_runs_of_one_grey_are_merged() {
    let mut builder = LayerRuns::builder(4, 1);
    builder.push(1, 200);
    builder.push(2, 200);
    let layer = builder.finish();

    assert_eq!(
        layer.runs().collect::<Vec<_>>(),
        [
            Run {
                length: 3,
                grey: 200
            },
            Run { length: 1, grey: 0 }
        ]
    );
}

#[test]
fn padding_skips_to_a_position_and_never_backwards() {
    let mut builder = LayerRuns::builder(4, 2);
    builder.pad_to(5);
    builder.push(1, 255);
    // Already past pixel 3, so this adds nothing.
    builder.pad_to(3);
    builder.push(1, 255);
    let layer = builder.finish();

    assert_eq!(
        expanded(&layer),
        &[0, 0, 0, 0, 0, 255, 255, 0],
        "the two lit pixels sit where they were pushed"
    );
}

#[test]
fn runs_past_the_end_of_the_layer_are_dropped() {
    let mut builder = LayerRuns::builder(2, 1);
    builder.push(100, 255);
    let layer = builder.finish();

    assert_eq!(
        layer.runs().collect::<Vec<_>>(),
        [Run {
            length: 2,
            grey: 255
        }]
    );
    assert_eq!(expanded(&layer), &[255, 255]);
}

#[test]
fn two_layers_are_joined_pixel_by_pixel() {
    let own = runs_of(6, &[(2, 0), (3, 100), (1, 200)]);
    let other = runs_of(6, &[(1, 50), (2, 0), (2, 255), (1, 0)]);

    assert_eq!(expanded(&own.where_lit(&other)), [0, 0, 0, 100, 100, 0]);
    assert_eq!(expanded(&own.where_dark(&other)), [0, 0, 100, 0, 0, 200]);
    assert_eq!(
        expanded(&own.brightest(&other)),
        [50, 0, 100, 255, 255, 200]
    );
}

#[test]
fn area_px_counts_a_half_lit_pixel_as_a_half() {
    let mut builder = LayerRuns::builder(2, 2);
    builder.push(1, 255);
    builder.push(1, 128);
    let layer = builder.finish();

    assert!((layer.area_px() - 1.502).abs() < 1e-3);
}

#[test]
fn area_px_of_a_screen_sized_layer_does_not_overflow() {
    let mut builder = LayerRuns::builder(8520, 4320);
    builder.push(8520 * 4320, 255);
    let layer = builder.finish();

    let expected = f64::from(8520u32 * 4320);
    assert!((layer.area_px() - expected).abs() < expected * 1e-6);
}
