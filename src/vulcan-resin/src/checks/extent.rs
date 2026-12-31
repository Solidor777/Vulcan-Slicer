// SPDX-License-Identifier: AGPL-3.0-only
//! Where a finding is, as squares of whole pixels in steps of whole layers.

/// The least width and depth of a cell and the least height of a step, millimetres: fine enough
/// to draw a finding, coarse enough to hold a large one in little room.
const CELL_MM: f64 = 0.2;

/// The size of one cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cells {
    /// Pixels of one cell along x and y.
    pub px: [u32; 2],
    /// Layers of one step.
    pub layers: u32,
}

impl Cells {
    /// The fewest whole pixels and layers of 0.2 mm or more, for pixels of `pixel_mm`
    /// millimetres along x and y and layers of `layer_mm` millimetres.
    pub fn of(pixel_mm: [f64; 2], layer_mm: f64) -> Cells {
        Cells {
            px: pixel_mm.map(|pixel| fewest(CELL_MM, pixel)),
            layers: fewest(CELL_MM, layer_mm),
        }
    }
}

/// The fewest parts of `part_mm` that make `whole_mm` or more, at least one. A quotient that
/// is whole but for rounding counts as whole.
pub(super) fn fewest(whole_mm: f64, part_mm: f64) -> u32 {
    (whole_mm / part_mm - 1e-9).ceil().max(1.0) as u32
}

/// Cells side by side in one row of one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRun {
    /// The step, counted from 0 at the lowest layer.
    pub step: u32,
    /// The row of cells, counted from the top of the screen.
    pub row: u32,
    /// The first cell of the run.
    pub x0: u32,
    /// The cell past the last one of the run.
    pub x1: u32,
}

/// The cells that a finding reaches into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extent {
    /// The size of one cell.
    pub cells: Cells,
    /// The runs of cells, sorted by step, row and first cell. Runs of one row do not touch.
    pub runs: Vec<CellRun>,
}

impl Extent {
    /// The runs of the step that `layer` is in.
    pub fn on_layer(&self, layer: u32) -> &[CellRun] {
        let step = layer / self.cells.layers;
        let start = self.runs.partition_point(|run| run.step < step);
        let end = self.runs.partition_point(|run| run.step <= step);
        &self.runs[start..end]
    }

    /// Whether the pixel `x_px`, `y_px` of `layer`, rows counted from the top of the screen, is
    /// in a cell of the finding.
    pub fn holds(&self, layer: u32, x_px: u32, y_px: u32) -> bool {
        let [x, row] = [x_px / self.cells.px[0], y_px / self.cells.px[1]];
        let runs = self.on_layer(layer);
        let past = runs.partition_point(|run| (run.row, run.x0) <= (row, x));
        past > 0 && runs[past - 1].row == row && x < runs[past - 1].x1
    }

    /// An extent of no cells.
    pub(super) fn new(cells: Cells) -> Extent {
        Extent {
            cells,
            runs: Vec::new(),
        }
    }

    /// Adds the cells under `pixels` of `layer`, each a row and the pixels `x0..x1` of it. No
    /// layer below the step of an earlier call may follow it.
    pub(super) fn add(&mut self, layer: u32, pixels: impl IntoIterator<Item = (u32, u32, u32)>) {
        let step = layer / self.cells.layers;
        let start = self.runs.partition_point(|run| run.step < step);
        let [across, down] = self.cells.px;
        self.runs
            .extend(pixels.into_iter().map(|(row, x0, x1)| CellRun {
                step,
                row: row / down,
                x0: x0 / across,
                x1: (x1 - 1) / across + 1,
            }));
        self.tidy(start);
    }

    /// Takes in the cells of `other`, which has cells of the same size.
    pub(super) fn join(&mut self, mut other: Extent) {
        if other.runs.is_empty() {
            return;
        }
        self.runs.append(&mut other.runs);
        self.tidy(0);
    }

    /// Sorts the runs from `start` on and makes one of those that overlap or touch.
    fn tidy(&mut self, start: usize) {
        self.runs[start..].sort_unstable_by_key(|run| (run.step, run.row, run.x0));
        let mut kept = start;
        for next in start..self.runs.len() {
            let run = self.runs[next];
            if kept > start {
                let last = &mut self.runs[kept - 1];
                if (last.step, last.row) == (run.step, run.row) && run.x0 <= last.x1 {
                    last.x1 = last.x1.max(run.x1);
                    continue;
                }
            }
            self.runs[kept] = run;
            kept += 1;
        }
        self.runs.truncate(kept);
    }
}
