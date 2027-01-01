// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Drawing the outlines of a layer as runs of equal grey, never as a full picture.
//!
//! A pixel is solid where the winding number round it is above zero, so overlapping rings join
//! and a ring running the other way leaves a cavity. Its grey is the share of it that is covered.

mod area;
mod blur;
mod fill;
mod parts;
mod picture;
mod runs;
mod scanline;

use glam::Vec2;

pub use parts::{dimmed, later_picture};
pub use runs::{LayerRuns, Run};

/// The exposure screen a layer is drawn for. The plate's origin is at a corner of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    /// Pixels along x, the plate's width, then along y, its depth. The first number counts
    /// across the plate as a person sees it, however the screen is mounted in the machine.
    pub pixels: [u32; 2],
    /// Width and depth of the lit area, millimetres.
    pub size_mm: [f64; 2],
    /// Whether the picture is flipped in x.
    pub mirrored: bool,
}

/// How the edge of a layer is written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edges {
    /// Grey by the covered share of a pixel; off, a pixel is lit or dark by its centre.
    pub smooth: bool,
    /// The lowest grey a lit pixel is given.
    pub faintest_grey: u8,
    /// Radius of the box filter that softens the edge, millimetres; 0 leaves it as drawn.
    pub blur_mm: f64,
}

/// The closed rings of one cut through the bodies.
#[derive(Debug, Clone, Copy)]
pub struct Rings<'a> {
    /// The corners of every ring, one ring after the other, millimetres. The solid is on the
    /// left of a ring, and rings may overlap.
    pub points: &'a [Vec2],
    /// For each ring, the index in `points` one past its last corner.
    pub ring_ends: &'a [u32],
}

/// Draws one layer from the outlines of its cuts. With several cuts a pixel takes the plain
/// mean of its covered shares; the blur and then the faintest grey apply to the result.
///
/// Rows run from the far edge of the plate (largest y) to the near edge, the order of the layer
/// images in a print file.
pub fn draw(cuts: &[Rings<'_>], screen: &Screen, edges: &Edges) -> LayerRuns {
    let drawn: Vec<LayerRuns> = cuts
        .iter()
        .map(|cut| fill::cut(*cut, screen, edges.smooth))
        .collect();
    let [radius_x, radius_y] = [0, 1].map(|axis| {
        let pitch_mm = screen.size_mm[axis] / f64::from(screen.pixels[axis]);
        (edges.blur_mm / pitch_mm).round() as u32
    });
    LayerRuns::mean(&drawn)
        .blurred(radius_x, radius_y)
        .at_least(edges.faintest_grey)
}

#[cfg(test)]
mod tests;
