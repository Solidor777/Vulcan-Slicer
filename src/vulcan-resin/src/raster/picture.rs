// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors

use std::ops::Range;

use super::runs::LayerRuns;

impl LayerRuns {
    /// A picture of part of the layer, `size` dots row by row, one grey each. Its first dot
    /// starts at `from_px`, in pixels from the first pixel of the layer, and a dot spans
    /// `px_per_dot` pixels across and down.
    ///
    /// A dot takes the brightest pixel under it, not the average, so a one-pixel wall stays
    /// visible. With more than one dot per pixel the dots repeat pixels. Dots off the layer are
    /// dark.
    pub fn picture(&self, from_px: [f64; 2], px_per_dot: [f64; 2], size: [u32; 2]) -> Vec<u8> {
        let across = under(from_px[0], px_per_dot[0], size[0], self.width());
        let down = under(from_px[1], px_per_dot[1], size[1], self.height());
        let dots_a_row = size[0] as usize;
        let mut dots = vec![0; dots_a_row * size[1] as usize];

        let width = u64::from(self.width());
        let first = down.first().map_or(0, |rows| u64::from(rows.start) * width);
        let past = down.last().map_or(0, |rows| u64::from(rows.end) * width);

        let mut at = 0u64;
        for run in self.runs() {
            let end = at + u64::from(run.length);
            let mut pixel = at.max(first);
            at = end;
            if run.grey == 0 {
                continue;
            }
            // The run is in reading order and may cross rows, so it is walked a row at a time.
            while pixel < end.min(past) {
                let row = pixel / width;
                let stop = end.min((row + 1) * width);
                let columns = (pixel - row * width) as u32..(stop - row * width) as u32;
                let hit = overlapping(&across, columns);
                for dot_row in overlapping(&down, row as u32..row as u32 + 1) {
                    let start = dot_row * dots_a_row;
                    for dot in &mut dots[start + hit.start..start + hit.end] {
                        *dot = run.grey.max(*dot);
                    }
                }
                pixel = stop;
            }
        }
        dots
    }
}

/// For each of `dots` dots along one axis, the pixels under it, clipped to the layer's `pixels`.
/// Zoomed out, a dot holds the pixels whose centre it spans, so every pixel is under one dot;
/// zoomed in, the pixel under the dot's centre.
fn under(from_px: f64, px_per_dot: f64, dots: u32, pixels: u32) -> Vec<Range<u32>> {
    let edge = |dot: f64| from_px + dot * px_per_dot;
    let clipped = |pixel: f64| pixel.clamp(0.0, f64::from(pixels)) as u32;
    (0..dots)
        .map(f64::from)
        .map(|dot| {
            let (first, past) = if px_per_dot < 1.0 {
                let centre = edge(dot + 0.5).floor();
                (centre, centre + 1.0)
            } else {
                ((edge(dot) - 0.5).ceil(), (edge(dot + 1.0) - 0.5).ceil())
            };
            clipped(first)..clipped(past)
        })
        .collect()
}

/// The dots whose pixels meet `pixels`; `spans` rise from dot to dot.
fn overlapping(spans: &[Range<u32>], pixels: Range<u32>) -> Range<usize> {
    spans.partition_point(|span| span.end <= pixels.start)
        ..spans.partition_point(|span| span.start < pixels.end)
}
