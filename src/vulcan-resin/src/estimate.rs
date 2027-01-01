// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! What a print takes: its time and its resin.

use crate::print::{LayerFacts, Moves, PrintSettings, Row, TimesWay};

#[cfg(test)]
mod tests;

impl PrintSettings {
    /// How long layer `index` is lit, seconds: the bottom exposure for the bottom layers, then
    /// even steps over the transition layers, then the normal exposure.
    pub fn exposure_of_layer_s(&self, index: u32) -> f64 {
        if index < self.bottom_layers {
            return self.bottom_exposure_s;
        }
        let step = index - self.bottom_layers;
        if step >= self.transition_layers {
            return self.exposure_s;
        }
        let fraction = f64::from(step + 1) / (f64::from(self.transition_layers) + 1.0);
        self.bottom_exposure_s + (self.exposure_s - self.bottom_exposure_s) * fraction
    }

    /// The lowest layer from which on every layer is lit for the normal exposure.
    pub fn first_full_layer(&self) -> u32 {
        if self.bottom_exposure_s == self.exposure_s {
            0
        } else {
            self.bottom_layers + self.transition_layers
        }
    }

    /// The movement of layer `index`.
    pub fn moves_of_layer(&self, index: u32) -> &Moves {
        if index < self.bottom_layers {
            &self.bottom
        } else {
            &self.normal
        }
    }
}

/// How far the plate lifts before a layer is lit again, millimetres.
const AGAIN_LIFT_MM: f64 = 0.1;

/// The rows of a print of `layers` layers that has every later picture in every layer from
/// [`first_full_layer`](PrintSettings::first_full_layer) on. They state no places in a file.
pub fn rows_for(settings: &PrintSettings, layers: u32) -> Vec<Row> {
    let later = settings.exposures.added_s.len() as u8;
    let first_full = settings.first_full_layer();
    (0..layers)
        .flat_map(|layer| {
            let last = if layer < first_full { 0 } else { later };
            (0..=last).map(move |time| Row {
                layer,
                time,
                end: 0,
            })
        })
        .collect()
}

/// Seconds until the layers of `rows` are printed: the sum of [`layer_times_s`].
pub fn print_time_s(settings: &PrintSettings, rows: &[Row]) -> f64 {
    layer_times_s(settings, rows).iter().sum()
}

/// Seconds each layer of `rows` takes, from the bottom: its exposure, the three rests and the
/// travel of every stage, then what its later pictures add. A layer lit again adds, for each such
/// row, its exposure, a lift of 0.1 mm and the way back, and the rests round the lift. A second
/// picture adds its time to every layer from
/// [`first_full_layer`](PrintSettings::first_full_layer) on.
///
/// The formula is Encrust's. Acceleration and the printer's own overheads are not in it, so the
/// result is approximate.
pub fn layer_times_s(settings: &PrintSettings, rows: &[Row]) -> Vec<f64> {
    // A speed that is not filled in adds no time.
    let travel_s = |height_mm: f64, speed_mm_s: f64| {
        if speed_mm_s > 0.0 {
            height_mm / speed_mm_s
        } else {
            0.0
        }
    };
    let exposures = &settings.exposures;
    let first_full = settings.first_full_layer();
    let mut times = Vec::new();
    // The rows of one layer stand together, the one of its first picture ahead.
    for row in rows {
        let moves = settings.moves_of_layer(row.layer);
        if row.time == 0 {
            let rests_s =
                moves.rest_before_exposure_s + moves.rest_before_lift_s + moves.rest_after_lift_s;
            let moving_s: f64 = moves
                .stages()
                .iter()
                .map(|stage| {
                    travel_s(stage.height_mm, stage.up_mm_s)
                        + travel_s(stage.height_mm, stage.down_mm_s)
                })
                .sum();
            let second_s = match exposures.way {
                TimesWay::Second if row.layer >= first_full => {
                    exposures.added_s.first().copied().unwrap_or(0.0)
                }
                _ => 0.0,
            };
            times.push(settings.exposure_of_layer_s(row.layer) + rests_s + moving_s + second_s);
        } else if exposures.way == TimesWay::Again
            && let Some(layer_s) = times.last_mut()
        {
            let [near, _] = moves.stages();
            *layer_s += exposures.added_s[usize::from(row.time) - 1]
                + travel_s(AGAIN_LIFT_MM, near.up_mm_s)
                + travel_s(AGAIN_LIFT_MM, near.down_mm_s)
                + moves.rest_before_lift_s
                + moves.rest_after_lift_s;
        }
    }
    times
}

/// Resin the layers cure, millilitres: the lit area of each times the layer height.
pub fn resin_ml(layers: &[LayerFacts], layer_mm: f64) -> f64 {
    let area_mm2: f64 = layers.iter().map(|layer| layer.area_mm2).sum();
    area_mm2 * layer_mm / 1000.0
}
