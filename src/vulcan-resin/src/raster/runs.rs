// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors

/// A stretch of neighbouring pixels sharing one grey.
///
/// Lengths are pixel counts in reading order, so a run may cross the end of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// Pixels in the stretch.
    pub length: u32,
    /// Their grey, from 0 for dark to 255 for full exposure.
    pub grey: u8,
}

/// One layer as runs of equal grey that cover the screen row by row. Runs keep the cost of a
/// layer proportional to its outlines, not to the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerRuns {
    width: u32,
    height: u32,
    runs: Vec<Run>,
}

impl LayerRuns {
    /// Starts an all-dark layer of `width` x `height` pixels, to be filled in reading order.
    pub(super) fn builder(width: u32, height: u32) -> RunsBuilder {
        RunsBuilder {
            width,
            height,
            runs: Vec::new(),
            emitted: 0,
        }
    }

    /// A layer of `width` x `height` pixels from `runs` in reading order, as one read back from a
    /// print file. Pixels the runs do not reach are dark, and what runs past the end is dropped.
    pub fn from_runs(width: u32, height: u32, runs: impl IntoIterator<Item = Run>) -> Self {
        let mut builder = Self::builder(width, height);
        for run in runs {
            builder.push(run.length, run.grey);
        }
        builder.finish()
    }

    /// Pixels in a row.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Rows in the layer.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The runs in reading order; their lengths add up to `width() * height()`.
    pub fn runs(&self) -> impl Iterator<Item = Run> {
        self.runs.iter().copied()
    }

    /// How many runs there are.
    pub(super) fn run_count(&self) -> usize {
        self.runs.len()
    }

    /// Pixels the layer lights at any grey.
    pub fn lit_px(&self) -> u64 {
        self.runs()
            .filter(|run| run.grey > 0)
            .map(|run| u64::from(run.length))
            .sum()
    }

    /// The box round the lit pixels: the first column and row, then one past the last of each.
    pub fn lit_bounds(&self) -> Option<[[u32; 2]; 2]> {
        let width = self.width;
        let mut bounds: Option<[[u32; 2]; 2]> = None;
        let mut at = 0;
        for run in self.runs() {
            let end = at + run.length;
            if run.grey > 0 {
                let (first, last) = (at / width, (end - 1) / width);
                // A run that goes on into another row reaches both sides of the screen.
                let (left, right) = if first == last {
                    (at % width, (end - 1) % width + 1)
                } else {
                    (0, width)
                };
                let [[x0, y0], [x1, y1]] = bounds.unwrap_or([[left, first], [right, last + 1]]);
                bounds = Some([
                    [x0.min(left), y0.min(first)],
                    [x1.max(right), y1.max(last + 1)],
                ]);
            }
            at = end;
        }
        bounds
    }

    /// The lit area in pixels: a fully lit pixel counts as one, a grey one as its share.
    pub fn area_px(&self) -> f64 {
        let total: u64 = self
            .runs()
            .map(|run| u64::from(run.length) * u64::from(run.grey))
            .sum();
        total as f64 / 255.0
    }

    /// This layer where `other`, of the same size, is lit at any grey; dark elsewhere.
    pub fn where_lit(&self, other: &Self) -> Self {
        self.joined(other, |own, theirs| if theirs > 0 { own } else { 0 })
    }

    /// This layer where `other`, of the same size, is dark; dark elsewhere.
    pub fn where_dark(&self, other: &Self) -> Self {
        self.joined(other, |own, theirs| if theirs == 0 { own } else { 0 })
    }

    /// The higher grey of this layer and `other`, of the same size, pixel by pixel.
    pub fn brightest(&self, other: &Self) -> Self {
        self.joined(other, u8::max)
    }

    /// The layer whose pixels are `grey` of this layer's and `other`'s, which is of the same
    /// size.
    fn joined(&self, other: &Self, grey: impl Fn(u8, u8) -> u8) -> Self {
        let mut builder = Self::builder(self.width, self.height);
        let (mut own, mut theirs) = (self.runs(), other.runs());
        let (mut a, mut b) = (own.next(), theirs.next());
        while let (Some(x), Some(y)) = (a, b) {
            let length = x.length.min(y.length);
            builder.push(length, grey(x.grey, y.grey));
            a = remainder(x, length).or_else(|| own.next());
            b = remainder(y, length).or_else(|| theirs.next());
        }
        builder.finish()
    }

    /// The mean of layers of one size, pixel by pixel, rounded to the nearest grey.
    pub(super) fn mean(layers: &[Self]) -> Self {
        let mut builder = Self::builder(layers[0].width, layers[0].height);
        let count = layers.len() as u32;
        let mut cursors: Vec<_> = layers.iter().map(Self::runs).collect();
        let mut here: Vec<Run> = cursors.iter_mut().filter_map(Iterator::next).collect();
        // The layers are one size, so their runs end together.
        while here.len() == layers.len() {
            let length = here.iter().map(|run| run.length).min().unwrap_or(0);
            let sum: u32 = here.iter().map(|run| u32::from(run.grey)).sum();
            builder.push(length, ((sum + count / 2) / count) as u8);
            here = here
                .into_iter()
                .zip(&mut cursors)
                .filter_map(|(run, cursor)| remainder(run, length).or_else(|| cursor.next()))
                .collect();
        }
        builder.finish()
    }

    /// The same layer with every lit pixel at `faintest` or above.
    pub(super) fn at_least(&self, faintest: u8) -> Self {
        let mut builder = Self::builder(self.width, self.height);
        for run in self.runs() {
            let grey = if run.grey == 0 {
                0
            } else {
                run.grey.max(faintest)
            };
            builder.push(run.length, grey);
        }
        builder.finish()
    }
}

/// Collects the runs of one layer in reading order. Neighbouring runs of the same grey merge as
/// they arrive, so a pixel at a time is fine.
#[derive(Debug)]
pub(super) struct RunsBuilder {
    width: u32,
    height: u32,
    runs: Vec<Run>,
    emitted: u32,
}

impl RunsBuilder {
    /// Appends `length` pixels of `grey`. Anything past the end of the layer is dropped.
    pub(super) fn push(&mut self, length: u32, grey: u8) {
        let length = length.min(self.remaining());
        if length == 0 {
            return;
        }
        match self.runs.last_mut() {
            Some(last) if last.grey == grey => last.length += length,
            _ => self.runs.push(Run { length, grey }),
        }
        self.emitted += length;
    }

    /// Leaves everything up to pixel `index` dark. A position already passed is ignored,
    /// which is what lets a caller skip whole rows without tracking where it is.
    pub(super) fn pad_to(&mut self, index: u32) {
        self.push(index.saturating_sub(self.emitted), 0);
    }

    /// Fills whatever is left with dark pixels and closes the layer. A printer may decode into an
    /// uncleared buffer, where short runs would print the previous layer's pixels.
    pub(super) fn finish(mut self) -> LayerRuns {
        self.push(self.remaining(), 0);
        LayerRuns {
            width: self.width,
            height: self.height,
            runs: self.runs,
        }
    }

    fn remaining(&self) -> u32 {
        pixel_count(self.width, self.height) - self.emitted
    }
}

/// Pixels of a screen.
fn pixel_count(width: u32, height: u32) -> u32 {
    (u64::from(width) * u64::from(height)).min(u64::from(u32::MAX)) as u32
}

/// What is left of `run` after `taken` pixels of it, or `None` when it is used up.
fn remainder(run: Run, taken: u32) -> Option<Run> {
    (run.length > taken).then(|| Run {
        length: run.length - taken,
        grey: run.grey,
    })
}

#[cfg(test)]
mod tests;
