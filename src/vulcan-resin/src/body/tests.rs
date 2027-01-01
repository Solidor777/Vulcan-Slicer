// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::raster::Run;

#[test]
fn cells_grow_until_the_body_holds_its_most_faces() {
    // A board of single pixels: 32 of the 64 of an 8 x 8 screen.
    let runs = (0..64).map(|at| Run {
        length: 1,
        grey: if (at / 8 + at % 8) % 2 == 0 { 255 } else { 0 },
    });
    let runs = LayerRuns::from_runs(8, 8, runs);
    let layer = CellGrid::new([8, 8], false).layer(&runs, &[], &[]);

    let fine = body_within(vec![layer.clone()], [1.0, 1.0], [1.0, 1.0], 0.5, 500);
    let coarse = body_within(vec![layer], [1.0, 1.0], [1.0, 1.0], 0.5, 50);

    assert_eq!(fine.cell_mm, [1.0, 1.0]);
    assert_eq!(fine.gaps_mm(), None);
    assert_eq!(coarse.gaps_mm(), Some(2.0));
    assert_eq!(fine.cured.faces.len(), 32 * 12);
    assert_eq!(coarse.cell_mm, [2.0, 2.0]);
    // Every cell of 2 x 2 pixels holds one that is cured, so one box is left.
    assert_eq!(coarse.cured.faces.len(), 12);
}

/// A layer of a screen of 8 x 8 pixels with the pixels lit that `lit` says, by column and row.
fn layer_of(lit: impl Fn(u32, u32) -> bool) -> LayerCells {
    let runs = (0..64).map(|at| Run {
        length: 1,
        grey: if lit(at % 8, at / 8) { 255 } else { 0 },
    });
    let runs = LayerRuns::from_runs(8, 8, runs);
    CellGrid::new([8, 8], false).layer(&runs, &[], &[])
}

#[test]
fn faces_that_meet_share_their_corners() {
    // Steps whose faces are merged to different lengths, so that corners of one face lie on
    // sides of another: a wide foot, a narrower middle and a post.
    let layers = vec![
        layer_of(|_, _| true),
        layer_of(|x, y| x < 6 && y > 1),
        layer_of(|x, y| x < 6 && y > 1),
        layer_of(|x, y| x == 2 && y == 4),
    ];

    let body = body_within(layers, [1.0, 1.0], [1.0, 1.0], 0.5, 10_000);

    // Every side of a triangle is gone along the other way as often.
    let mesh = &body.cured;
    let mut sides: BTreeMap<[[u32; 3]; 2], i32> = BTreeMap::new();
    for face in &mesh.faces {
        let [a, b, c] = face.map(|at| mesh.vertices[at as usize].to_array().map(f32::to_bits));
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let (key, way) = if from < to {
                ([from, to], 1)
            } else {
                ([to, from], -1)
            };
            *sides.entry(key).or_default() += way;
        }
    }
    assert!(sides.values().all(|&ways| ways == 0));
}

#[test]
fn the_cells_of_a_layer_take_no_spare_room() {
    // Rows of pixels that fall into the same cells.
    let runs = LayerRuns::from_runs(
        4096,
        64,
        (0..64).flat_map(|_| [(100, 255), (3996, 0)].map(|(length, grey)| Run { length, grey })),
    );

    let layer = CellGrid::new([4096, 64], false).layer(&runs, &[], &[]);

    assert_eq!(layer.cured.len(), 32);
    assert_eq!(layer.cured.capacity(), 32);
}
