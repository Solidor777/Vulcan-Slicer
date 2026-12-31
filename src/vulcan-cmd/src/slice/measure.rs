// SPDX-License-Identifier: AGPL-3.0-only
//! Reading a layer as the plate is seen from above and measuring on it.

use super::LayerRuns;

/// What a measurement on a layer gives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Measured {
    /// The distance between two places, millimetres.
    Distance(f64),
    /// The width of the wall at one place, millimetres; none where nothing cures.
    Wall(Option<f64>),
}

/// `size` greys of a layer from the pixel `from`, `step` pixels apart, row by row, as the plate
/// is seen from above. `mirrored` says that the screen holds the layer flipped along X.
pub fn seen_greys(
    runs: &LayerRuns,
    mirrored: bool,
    mut from: [f64; 2],
    step: [f64; 2],
    size: [u32; 2],
) -> Vec<u8> {
    // Of a mirrored screen the flipped part is read and each row turned around.
    if mirrored {
        from[0] = f64::from(runs.width()) - from[0] - f64::from(size[0]) * step[0];
    }
    let mut grey = runs.picture(from, step, size);
    if mirrored {
        for row in grey.chunks_exact_mut(size[0] as usize) {
            row.reverse();
        }
    }
    grey
}

/// The distance between two places of a layer, millimetres. The places are in pixels of
/// `pixel_mm` millimetres across and down.
pub fn distance_mm(from: [f64; 2], to: [f64; 2], pixel_mm: [f64; 2]) -> f64 {
    let [across, down] = [0, 1].map(|axis| (to[axis] - from[axis]) * pixel_mm[axis]);
    across.hypot(down)
}

/// The width of the wall at `place`, in pixels from the top left as the plate is seen from above:
/// the shorter of the lit stretches across and along through its pixel, millimetres. None where
/// the pixel is dark.
pub fn wall_mm(
    runs: &LayerRuns,
    mirrored: bool,
    place: [f64; 2],
    pixel_mm: [f64; 2],
) -> Option<f64> {
    // Left of the layer or above it there is nothing.
    if place[0] < 0.0 || place[1] < 0.0 {
        return None;
    }
    let size = [runs.width(), runs.height()];
    let pixel = place.map(f64::floor);
    let stretch = |axis: usize| {
        let mut from = pixel;
        from[axis] = 0.0;
        let mut line = [1; 2];
        line[axis] = size[axis];
        let line = seen_greys(runs, mirrored, from, [1.0; 2], line);
        let at = pixel[axis] as usize;
        line.get(at).filter(|&&grey| grey > 0)?;
        let before = line[..at]
            .iter()
            .rev()
            .take_while(|&&grey| grey > 0)
            .count();
        let after = line[at..].iter().take_while(|&&grey| grey > 0).count();
        Some((before + after) as f64 * pixel_mm[axis])
    };
    Some(stretch(0)?.min(stretch(1)?))
}
