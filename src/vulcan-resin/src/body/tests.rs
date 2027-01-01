// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::raster::Run;

#[test]
fn cells_grow_until_the_body_holds_its_most_triangles() {
    // A board of single pixels: 32 of the 64 of an 8 x 8 screen.
    let runs = (0..64).map(|at| Run {
        length: 1,
        grey: if (at / 8 + at % 8) % 2 == 0 { 255 } else { 0 },
    });
    let runs = LayerRuns::from_runs(8, 8, runs);
    let layer = CellGrid::new([8, 8], false).layer(&runs, &[], &[]);

    let fine = body_within(vec![layer.clone()], [1.0, 1.0], 0.5, 1000);
    let coarse = body_within(vec![layer], [1.0, 1.0], 0.5, 100);

    assert_eq!(fine.cell_mm, [1.0, 1.0]);
    assert_eq!(fine.cured.faces.len(), 32 * 12);
    assert_eq!(coarse.cell_mm, [2.0, 2.0]);
    // Every cell of 2 x 2 pixels holds one that is cured, so one box is left.
    assert_eq!(coarse.cured.faces.len(), 12);
}
