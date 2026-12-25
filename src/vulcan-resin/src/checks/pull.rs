// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! What a piece of a layer pulls on the film.
//!
//! Algorithm: `F = A (a + b r)`, the area `A` and the reach `r = sqrt(A^3 / (8 pi^2 I_p))`
//! read off the area's polar moment `I_p`, so no perimeter is traced. Source: Encrust's pull
//! law, fitted to the disc and star pulls of Pan et al. (Rapid Prototyping Journal 23(2), 2017).
//! Chosen because Stefan's squeeze film alone puts a disc several times past such a star and a
//! thin strip at next to nothing.

use std::f64::consts::PI;

/// Pull per square millimetre of cured area whatever its shape, N/mm^2: set so a 100 cm^2
/// disc pulls about 100 N, the order users report.
const PULL_N_PER_MM2: f64 = 1.95e-3;
/// Pull per square millimetre and millimetre of reach, N/mm^3: the suction of resin drawn
/// in from the edge, against the area's own pull as measured by Pan et al.
/// (Rapid Prototyping Journal 23(2), 2017).
const PULL_N_PER_MM3: f64 = 0.146 * PULL_N_PER_MM2;

/// What a piece of `area_mm2`, with `polar_mm4` its second moment about its own centre, pulls
/// on the film as the plate lifts it, newtons. The numbers rest on published pulls and one
/// print of one resin, and are known to about a factor of three.
pub(super) fn pull_n(area_mm2: f64, polar_mm4: f64) -> f64 {
    area_mm2 * (PULL_N_PER_MM2 + PULL_N_PER_MM3 * reach_mm(area_mm2, polar_mm4))
}

/// How far resin is drawn in from the piece's edge, millimetres: its area over its
/// perimeter for a disc, within a fifth of it for a square or a strip.
fn reach_mm(area_mm2: f64, polar_mm4: f64) -> f64 {
    (area_mm2.powi(3) / (8.0 * PI * PI * polar_mm4)).sqrt()
}
