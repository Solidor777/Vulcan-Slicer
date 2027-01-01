// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! The code of a layer in a `.cxdlp` file: its lit pixels as upright runs of one grey, column by
//! column, each six bytes with the first row, the last row, the column and the grey. Translated
//! from UVtools (AGPL-3.0), `CrealityCXDLPFile.cs`.

use crate::checks::cure;
use crate::raster::{LayerRuns, Run};

/// Bytes of one run.
pub(super) const LINE_BYTES: usize = 6;

/// An upright run: its column, first row, last row and grey.
type Line = (u32, u32, u32, u8);

/// The lit pixels of the largest piece of `runs`, the number of runs, the runs and a delimiter.
pub(super) fn encode(runs: &LayerRuns) -> Vec<u8> {
    let pixels = [runs.width(), runs.height()];
    let largest = cure(runs, pixels, [1.0, 1.0])
        .pieces()
        .iter()
        .map(|piece| piece.lit_pixels)
        .max()
        .unwrap_or(0);
    let lines = lines(runs);
    let mut out = Vec::with_capacity(10 + lines.len() * LINE_BYTES);
    out.extend_from_slice(&(largest as u32).to_be_bytes());
    out.extend_from_slice(&(lines.len() as u32).to_be_bytes());
    for (x, first, last, grey) in lines {
        // 13 bits of the first row, 13 of the last and 14 of the column.
        let place = u64::from(first) << 27 | u64::from(last) << 14 | u64::from(x);
        out.extend_from_slice(&place.to_be_bytes()[3..]);
        out.push(grey);
    }
    out.extend_from_slice(&[0x0D, 0x0A]);
    out
}

/// The upright runs of `runs`, by column, then by row. The rows are walked from the top, and only
/// the columns whose grey differs from the row above are touched.
fn lines(runs: &LayerRuns) -> Vec<Line> {
    let width = runs.width();
    let mut rest = runs.runs();
    let mut run = Run { length: 0, grey: 0 };
    // Each row as stretches of one grey: where each ends and its grey.
    let mut above = vec![(width, 0)];
    let mut here = Vec::new();
    // The row where the run that is open in each column starts.
    let mut since = vec![0; width as usize];
    let mut lines = Vec::new();
    // One dark row past the screen closes the runs that reach its end.
    for row in 0..=runs.height() {
        here.clear();
        let mut x = 0;
        while x < width {
            if run.length == 0 {
                run = rest.next().unwrap_or(Run {
                    length: width - x,
                    grey: 0,
                });
            }
            let taken = run.length.min(width - x);
            x += taken;
            run.length -= taken;
            here.push((x, run.grey));
        }
        let (mut x, mut up, mut down) = (0, 0, 0);
        while x < width {
            let ((up_end, up_grey), (down_end, down_grey)) = (above[up], here[down]);
            let end = up_end.min(down_end);
            if up_grey != down_grey {
                for column in x..end {
                    let first = &mut since[column as usize];
                    if up_grey > 0 {
                        lines.push((column, *first, row - 1, up_grey));
                    }
                    *first = row;
                }
            }
            x = end;
            up += usize::from(up_end == end);
            down += usize::from(down_end == end);
        }
        std::mem::swap(&mut above, &mut here);
    }
    lines.sort_unstable();
    lines
}

/// The runs in reading order of a screen of `pixels` that holds the upright runs of `data`.
/// `None` when a run does not lie on the screen.
pub(super) fn decode(data: &[u8], pixels: [u32; 2]) -> Option<Vec<Run>> {
    let [width, height] = pixels.map(|side| side as usize);
    let mut screen = vec![0; width * height];
    for &[a, b, c, d, e, grey] in data.as_chunks::<LINE_BYTES>().0 {
        let place = u64::from_be_bytes([0, 0, 0, a, b, c, d, e]);
        let first = (place >> 27) as usize & 0x1FFF;
        let last = (place >> 14) as usize & 0x1FFF;
        let x = place as usize & 0x3FFF;
        if x >= width || first > last || last >= height {
            return None;
        }
        for row in first..=last {
            screen[row * width + x] = grey;
        }
    }
    let runs = screen.chunk_by(|a, b| a == b).map(|run| Run {
        length: run.len() as u32,
        grey: run[0],
    });
    Some(runs.collect())
}
