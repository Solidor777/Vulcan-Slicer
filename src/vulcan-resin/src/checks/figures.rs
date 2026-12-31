// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! The figures of each layer, and how they change from one layer to the next.
//!
//! Algorithm: the change of area, the shift of the middle, sudden growth, and a risk that weighs
//! each change against the 95th percentile of the changes of the same print. Source: translated
//! from UVtools (AGPL-3.0), `LayerMechanicalAnalysis.cs`. Chosen because it needs only the area and the
//! middle of each layer.

#[cfg(test)]
mod tests;

use super::Cured;

/// The area of the layer below, square millimetres, at or below which a change of area is not
/// counted, as where the tip of a support starts.
const MIN_BELOW_MM2: f64 = 0.05;
/// The change of area, square millimetres, that a change has to exceed to be counted.
const MIN_CHANGE_MM2: f64 = 4.0;
/// The growth, as a share of the layer below, from which it is sudden.
const SUDDEN_GROWTH: f64 = 0.35;
/// The percentile of the changes that are not 0, by which every change is divided.
const SCALE_PERCENTILE: f64 = 95.0;
/// The most a divided change counts.
const MOST_SCALED: f64 = 5.0;
/// The weight of the divided change of area in the risk.
const AREA_WEIGHT: f64 = 0.6;
/// The weight of the divided shift in the risk.
const SHIFT_WEIGHT: f64 = 0.4;

/// What one layer cures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerFigure {
    /// The cured area, square millimetres.
    pub area_mm2: f64,
    /// The middle of the cured area, millimetres from the screen's lower left corner; `None` on
    /// an empty layer.
    pub middle_mm: Option<[f64; 2]>,
    /// The peel force, newtons, as [`Cured::pull_n`] gives it.
    pub pull_n: f64,
}

/// How each layer differs from the one below it. Every list has an entry for each layer, except
/// `growth`.
#[derive(Debug, Clone, PartialEq)]
pub struct Changes {
    /// The change of area, percent of the layer below. 0 on the first layer, where the layer
    /// below cures 0.05 mm2 or less, and where the area changes by 4 mm2 or less.
    pub area_percent: Vec<f64>,
    /// How far the middle moves, millimetres. 0 on the first layer, and where this layer or the
    /// one below is empty.
    pub shift_mm: Vec<f64>,
    /// The change of area and the shift together, each divided by the value that 95 % of its
    /// values other than 0 stay under and capped at 5, then weighed 0.6 and 0.4. It compares
    /// the layers of one print only.
    pub risk: Vec<f64>,
    /// The layers that grow suddenly, counted from 0 at the lowest: the layer below cures more
    /// than 0.05 mm2, and the area grows by more than 4 mm2 and at least 35 %.
    pub growth: Vec<u32>,
}

/// How unusual the change to a layer is among those of its print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskLevel {
    /// A risk below 1.
    None,
    /// A risk from 1.
    Low,
    /// A risk from 2.
    Medium,
    /// A risk from 3.
    High,
}

impl Cured {
    /// The area, middle and peel force of the whole layer.
    pub fn figure(&self) -> LayerFigure {
        let mut area_mm2 = 0.0;
        let mut moment = [0.0; 2];
        for piece in self.pieces() {
            area_mm2 += piece.area_mm2;
            moment[0] += piece.area_mm2 * piece.centre_mm[0];
            moment[1] += piece.area_mm2 * piece.centre_mm[1];
        }
        LayerFigure {
            area_mm2,
            middle_mm: (!self.pieces().is_empty())
                .then(|| self.lower_left([moment[0] / area_mm2, moment[1] / area_mm2])),
            // A sum over no pieces is -0.0; adding 0.0 gives an empty layer 0.
            pull_n: self.pull_n() + 0.0,
        }
    }
}

/// How the layers of `figures`, from the lowest up, differ each from the one below.
pub fn changes(figures: &[LayerFigure]) -> Changes {
    let mut area_percent = vec![0.0; figures.len()];
    let mut shift_mm = vec![0.0; figures.len()];
    let mut growth = Vec::new();
    for (layer, pair) in (1u32..).zip(figures.windows(2)) {
        let (below, here) = (&pair[0], &pair[1]);
        let at = layer as usize;
        if let (Some(from), Some(to)) = (below.middle_mm, here.middle_mm) {
            shift_mm[at] = (to[0] - from[0]).hypot(to[1] - from[1]);
        }
        let change_mm2 = here.area_mm2 - below.area_mm2;
        if below.area_mm2 <= MIN_BELOW_MM2 || change_mm2.abs() <= MIN_CHANGE_MM2 {
            continue;
        }
        area_percent[at] = change_mm2 / below.area_mm2 * 100.0;
        if change_mm2 / below.area_mm2 >= SUDDEN_GROWTH {
            growth.push(layer);
        }
    }

    let area_scale = scale(&area_percent);
    let shift_scale = scale(&shift_mm);
    let risk = area_percent
        .iter()
        .zip(&shift_mm)
        .map(|(&area, &shift)| {
            AREA_WEIGHT * scaled(area, area_scale) + SHIFT_WEIGHT * scaled(shift, shift_scale)
        })
        .collect();
    Changes {
        area_percent,
        shift_mm,
        risk,
        growth,
    }
}

/// The level of a risk of [`Changes::risk`].
pub fn risk_level(risk: f64) -> RiskLevel {
    if risk >= 3.0 {
        RiskLevel::High
    } else if risk >= 2.0 {
        RiskLevel::Medium
    } else if risk >= 1.0 {
        RiskLevel::Low
    } else {
        RiskLevel::None
    }
}

/// The percentile [`SCALE_PERCENTILE`] of the sizes of the `values` that are not 0, read
/// between the two nearest ranks; 0 when all are 0.
fn scale(values: &[f64]) -> f64 {
    let mut sizes: Vec<f64> = values
        .iter()
        .filter(|&&value| value != 0.0)
        .map(|value| value.abs())
        .collect();
    if sizes.is_empty() {
        return 0.0;
    }
    sizes.sort_unstable_by(f64::total_cmp);
    let rank = SCALE_PERCENTILE / 100.0 * (sizes.len() - 1) as f64;
    let lower = rank.floor() as usize;
    let upper = (lower + 1).min(sizes.len() - 1);
    sizes[lower] + (sizes[upper] - sizes[lower]) * (rank - lower as f64)
}

/// The size of `value` divided by `scale`, capped at [`MOST_SCALED`]; 0 when `scale` is 0.
fn scaled(value: f64, scale: f64) -> f64 {
    if scale <= 0.0 {
        return 0.0;
    }
    (value.abs() / scale).min(MOST_SCALED)
}
