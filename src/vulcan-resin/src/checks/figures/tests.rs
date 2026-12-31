// SPDX-License-Identifier: AGPL-3.0-only
use super::*;

/// The figures of layers of these areas, each with its middle this far along x, millimetres.
fn figures(layers: &[(f64, f64)]) -> Vec<LayerFigure> {
    layers
        .iter()
        .map(|&(area_mm2, x)| LayerFigure {
            area_mm2,
            middle_mm: (area_mm2 > 0.0).then_some([x, 0.0]),
            pull_n: 0.0,
        })
        .collect()
}

#[test]
fn growth_shift_and_risk_of_a_step() {
    let found = changes(&figures(&[
        (10.0, 0.0),
        (10.0, 0.0),
        (20.0, 1.0),
        (20.0, 1.0),
    ]));

    assert_eq!(found.area_percent, [0.0, 0.0, 100.0, 0.0]);
    assert_eq!(found.shift_mm, [0.0, 0.0, 1.0, 0.0]);
    assert_eq!(found.risk, [0.0, 0.0, 1.0, 0.0]);
    assert_eq!(found.growth, [2]);
}

#[test]
fn small_changes_and_first_tips_do_not_count() {
    let found = changes(&figures(&[(0.04, 0.0), (10.0, 0.0), (13.9, 0.0)]));

    assert_eq!(found.area_percent, [0.0, 0.0, 0.0]);
    assert!(found.growth.is_empty(), "{:?}", found.growth);
}

#[test]
fn an_empty_layer_has_no_middle_and_no_shift() {
    let found = changes(&figures(&[(10.0, 0.0), (0.0, 0.0), (10.0, 5.0)]));

    assert_eq!(found.shift_mm, [0.0, 0.0, 0.0]);
}
