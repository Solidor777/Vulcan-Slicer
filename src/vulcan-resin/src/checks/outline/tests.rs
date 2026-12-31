// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::checks::cure;
use crate::raster::{LayerRuns, Run};

/// A layer of 10 by 10 pixels of 0.05 by 0.1 mm with a ring 8 pixels across whose hollow is 4.
fn ring() -> Cured {
    let lit = |at: u32| {
        let (x, y) = (at % 10, at / 10);
        let within = |from: u32, to: u32| (from..to).contains(&x) && (from..to).contains(&y);
        within(1, 9) && !within(3, 7)
    };
    let runs = (0..100).map(|at| Run {
        length: 1,
        grey: if lit(at) { 255 } else { 0 },
    });
    cure(&LayerRuns::from_runs(10, 10, runs), [10, 10], [0.05, 0.1])
}

#[test]
fn a_ring_has_one_piece_and_one_hollow() {
    let cured = ring();
    let found = outlines(&cured);
    let [piece, hollow] = found[..] else {
        panic!("{found:?}");
    };
    assert!(!piece.hollow && hollow.hollow);
    assert_eq!(piece.around_px, [[1, 1], [9, 9]]);
    assert_eq!(hollow.around_px, [[3, 3], [7, 7]]);
    assert!((piece.area_mm2 - 48.0 * 0.005).abs() < 1e-9);
    assert!((hollow.area_mm2 - 16.0 * 0.005).abs() < 1e-9);
    let off = [0, 1].map(|axis| (piece.middle_px[axis] - 5.0).abs());
    assert!(off[0] < 1e-9 && off[1] < 1e-9, "{:?}", piece.middle_px);
    // The circle runs through the corners of a box 0.4 mm wide and 0.8 mm deep.
    let (centre, radius) = piece.circle_px;
    assert!((centre[0] - 5.0).abs() < 1e-9 && (centre[1] - 5.0).abs() < 1e-9);
    assert!((radius * 0.05 - 0.2_f64.hypot(0.4)).abs() < 1e-9);

    let rings = borders(&cured);
    assert!(enclosed(&rings[0]).0 > 0.0 && enclosed(&rings[1]).0 < 0.0);
    let filled: f64 = triangles(&rings)
        .iter()
        .map(|triangle| enclosed(triangle).0.abs() / 2.0)
        .sum();
    assert!((filled - 48.0).abs() < 1e-3, "{filled}");
}

#[test]
fn the_fill_leaves_every_hollow_of_a_piece_open() {
    // A plate 12 by 22 pixels with two hollows 6 across, one above the other.
    let lit = |at: u32| {
        let (x, y) = (at % 14, at / 14);
        let hollow = |from: u32| (4..10).contains(&x) && (from..from + 6).contains(&y);
        (1..13).contains(&x) && (1..23).contains(&y) && !hollow(4) && !hollow(14)
    };
    let runs = (0..14 * 24).map(|at| Run {
        length: 1,
        grey: if lit(at) { 255 } else { 0 },
    });
    let cured = cure(&LayerRuns::from_runs(14, 24, runs), [14, 24], [0.05; 2]);
    let filled: f64 = triangles(&borders(&cured))
        .iter()
        .map(|triangle| enclosed(triangle).0.abs() / 2.0)
        .sum();
    assert!((filled - 192.0).abs() < 1e-6, "{filled}");
}

#[test]
fn pieces_that_touch_at_a_corner_keep_their_own_borders() {
    let runs = [(1, 255), (2, 0), (1, 255)].map(|(length, grey)| Run { length, grey });
    let cured = cure(&LayerRuns::from_runs(2, 2, runs), [2, 2], [1.0; 2]);
    let rings = borders(&cured);
    assert_eq!(rings.len(), 2);
    assert!(rings.iter().all(|ring| ring.len() == 4));
}
