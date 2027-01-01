// SPDX-License-Identifier: AGPL-3.0-only
use glam::Vec2;

use super::*;
use crate::checks::{Climb, cure};
use crate::raster::{Edges, Rings, Screen, draw};

/// Pixels along each side of the screen.
const SIDE: u32 = 40;
/// The side of one pixel, millimetres.
const PIXEL_MM: f64 = 0.05;

/// A block that stands on the plate.
const BLOCK: ([u32; 4], u8) = ([2, 2, 12, 12], 255);
/// A speck of 0.02125 mm2 with a grey edge, away from the block.
const SPECK: [([u32; 4], u8); 2] = [([30, 30, 34, 32], 255), ([34, 30, 35, 32], 64)];
/// A speck of 0.02 mm2 within the block's outline.
const DOT: ([u32; 4], u8) = ([4, 4, 8, 6], 255);

/// A layer of boxes `[x0, y0, x1, y1]` of one grey each, apart from one another.
fn layer(boxes: &[([u32; 4], u8)]) -> LayerRuns {
    let runs = (0..SIDE * SIDE).map(|at| {
        let (x, y) = (at % SIDE, at / SIDE);
        let grey = boxes
            .iter()
            .find(|([x0, y0, x1, y1], _)| (*x0..*x1).contains(&x) && (*y0..*y1).contains(&y))
            .map_or(0, |&(_, grey)| grey);
        Run { length: 1, grey }
    });
    LayerRuns::from_runs(SIDE, SIDE, runs)
}

/// The block, then three layers of the speck, each on the one before.
fn speck() -> Vec<LayerRuns> {
    let speck = layer(&SPECK);
    vec![layer(&[BLOCK]), speck.clone(), speck.clone(), speck]
}

/// The block, `empty` layers with nothing and the block again.
fn gap(empty: usize) -> Vec<LayerRuns> {
    let mut layers = vec![layer(&[BLOCK])];
    layers.extend(vec![layer(&[]); empty]);
    layers.push(layer(&[BLOCK]));
    layers
}

/// The block, two empty layers and a speck over the block.
fn joined_speck() -> Vec<LayerRuns> {
    vec![layer(&[BLOCK]), layer(&[]), layer(&[]), layer(&[DOT])]
}

fn repaired(settings: RepairSettings, layers: &[LayerRuns]) -> Vec<Repaired> {
    let mut repairer = Repairer::new(settings);
    let reads_pieces = settings.join_layers > 0 || settings.speck_mm2 > 0.0;
    let mut done: Vec<Repaired> = layers
        .iter()
        .flat_map(|layer| {
            let cured =
                reads_pieces.then(|| cure(layer, [layer.width(), layer.height()], [PIXEL_MM; 2]));
            repairer.push(layer.clone(), cured, Vec::new())
        })
        .collect();
    done.extend(repairer.finish());
    done
}

fn specks_of(speck_mm2: f64) -> RepairSettings {
    RepairSettings {
        speck_mm2,
        ..RepairSettings::default()
    }
}

fn joining() -> RepairSettings {
    RepairSettings {
        join_layers: 2,
        skip_empty: true,
        ..RepairSettings::default()
    }
}

#[test]
fn a_speck_and_what_stood_on_it_go() {
    let layers = speck();
    let done = repaired(specks_of(0.03), &layers);
    assert_eq!(done.iter().map(|done| done.repair.specks).sum::<u32>(), 3);
    assert!(done[1..].iter().all(|done| done.runs.lit_px() == 0));
    let kept = repaired(specks_of(0.01), &layers);
    assert!(kept.iter().map(|done| &done.runs).eq(&layers));
}

#[test]
fn a_gap_of_two_layers_is_joined_and_three_is_not() {
    let done = repaired(joining(), &gap(2));
    assert_eq!(done[3].repair.joins, 1);
    assert!(done.iter().all(|done| done.runs == layer(&[BLOCK])));
    assert!(done.iter().all(|done| !done.repair.skipped));

    let layers = gap(3);
    let done = repaired(joining(), &layers);
    assert!(done.iter().all(|done| done.repair.joins == 0));
    assert!(done.iter().map(|done| &done.runs).eq(&layers));
    let skipped: Vec<bool> = done.iter().map(|done| done.repair.skipped).collect();
    assert_eq!(skipped, [false, true, true, true, false]);
}

#[test]
fn a_joined_piece_is_not_removed() {
    let settings = RepairSettings {
        speck_mm2: 0.03,
        ..joining()
    };
    let done = repaired(settings, &joined_speck());
    assert_eq!((done[3].repair.joins, done[3].repair.specks), (1, 0));
    assert!(done[1..].iter().all(|done| done.runs == layer(&[DOT])));
}

#[test]
fn apply_gives_the_repaired_layer() {
    let settings = RepairSettings {
        speck_mm2: 0.03,
        ..joining()
    };
    for layers in [speck(), gap(2), gap(3), joined_speck()] {
        for (original, done) in layers.iter().zip(repaired(settings, &layers)) {
            assert_eq!(apply(original, &done.repair), done.runs);
        }
    }
}

#[test]
fn a_joined_gap_takes_the_time_of_its_piece() {
    // Two loose pieces over the block after two empty layers, one of them in the first later
    // picture too.
    let long = ([4, 4, 8, 6], 255);
    let short = ([9, 4, 11, 6], 255);
    let layers = [
        layer(&[BLOCK]),
        layer(&[]),
        layer(&[]),
        layer(&[long, short]),
    ];
    let later = [layer(&[BLOCK]), layer(&[]), layer(&[]), layer(&[long])];
    let mut repairer = Repairer::new(joining());
    let mut done: Vec<Repaired> = layers
        .iter()
        .zip(&later)
        .flat_map(|(runs, later)| {
            let cured = cure(runs, [SIDE; 2], [PIXEL_MM; 2]);
            repairer.push(runs.clone(), Some(cured), vec![later.clone()])
        })
        .collect();
    done.extend(repairer.finish());

    assert_eq!(done[3].repair.joins, 2);
    for filled in &done[1..3] {
        assert_eq!(filled.runs, layer(&[long, short]));
        assert_eq!(filled.later, [layer(&[long])]);
    }
    for (original, done) in later.iter().zip(&done) {
        let applied = apply_later(std::slice::from_ref(original), &done.repair);
        assert_eq!(applied, done.later);
    }
}

#[test]
fn a_removed_speck_leaves_the_later_pictures() {
    let mut repairer = Repairer::new(specks_of(0.03));
    let lower = layer(&[BLOCK]);
    let upper = layer(&[BLOCK, SPECK[0]]);
    let mut done = Vec::new();
    for runs in [&lower, &upper] {
        let cured = cure(runs, [SIDE; 2], [PIXEL_MM; 2]);
        done.extend(repairer.push(runs.clone(), Some(cured), vec![runs.clone()]));
    }
    done.extend(repairer.finish());

    assert_eq!(done[1].later, std::slice::from_ref(&lower));
    assert_eq!(apply_later(&[upper], &done[1].repair), [lower]);
}

/// A layer with the boxes from `low` to `high`, millimetres, on the same screen.
fn drawn(boxes: &[([f32; 2], [f32; 2])], smooth: bool) -> LayerRuns {
    let screen = Screen {
        pixels: [SIDE; 2],
        size_mm: [f64::from(SIDE) * PIXEL_MM; 2],
        mirrored: false,
    };
    let edges = Edges {
        smooth,
        faintest_grey: 0,
        blur_mm: 0.0,
    };
    let points: Vec<Vec2> = boxes
        .iter()
        .flat_map(|&([x0, y0], [x1, y1])| {
            [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(Vec2::from_array)
        })
        .collect();
    let ring_ends: Vec<u32> = (1..=boxes.len() as u32).map(|ring| ring * 4).collect();
    let rings = Rings {
        points: &points,
        ring_ends: &ring_ends,
    };
    draw(&[rings], &screen, &edges)
}

#[test]
fn a_speck_the_check_shows_goes_with_smooth_edges() {
    let block = ([0.1, 0.1], [0.6, 0.6]);
    // Each side of the speck reaches 0.4 of the way into one more pixel.
    let speck = ([1.0, 1.0], [1.27, 1.22]);
    let layers = |smooth| [drawn(&[block], smooth), drawn(&[block, speck], smooth)];
    let mut climb = Climb::new([PIXEL_MM; 2], PIXEL_MM);
    for layer in layers(false) {
        let cured = cure(&layer, [SIDE; 2], [PIXEL_MM; 2]);
        let beyond = crate::checks::Beyond::of(&cured, climb.newest(), &Default::default(), 0.0);
        climb.push(cured, beyond, PIXEL_MM);
    }
    let shown_mm2 = climb.finish().islands[0].area_mm2;
    // The next hundredth above, as the button sets it.
    let limit_mm2 = (shown_mm2 * 100.0 - 1e-6).ceil() / 100.0;

    let done = repaired(specks_of(limit_mm2), &layers(true));

    assert_eq!(done[1].repair.specks, 1, "{limit_mm2} mm2");
    assert_eq!(done[1].runs, drawn(&[block], true));
}

#[test]
fn a_piece_over_a_skipped_gap_is_judged_against_the_last_lit_layer() {
    // Three empty layers, one more than is joined, then a speck that lies over the block.
    let layers = [
        layer(&[BLOCK]),
        layer(&[]),
        layer(&[]),
        layer(&[]),
        layer(&[DOT]),
    ];
    let settings = RepairSettings {
        speck_mm2: 0.03,
        ..joining()
    };

    let done = repaired(settings, &layers);

    assert_eq!(done[4].repair.specks, 0);
    assert_eq!(done[4].runs, layers[4]);
}
