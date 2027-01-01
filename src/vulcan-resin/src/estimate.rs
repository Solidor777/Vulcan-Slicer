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

    /// The lowest layer above the bottom and transition layers. From it on every layer is lit for
    /// the normal exposure, and it is the lowest that can have more than one time, also where the
    /// bottom exposure equals the normal one.
    pub fn first_full_layer(&self) -> u32 {
        self.bottom_layers + self.transition_layers
    }

    /// The light power of layer `index`, 0 to 1.
    pub fn light_power_of_layer(&self, index: u32) -> f64 {
        if index < self.bottom_layers {
            self.bottom_light_power
        } else {
            self.light_power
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

/// What one layer takes.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerTiming {
    /// The whole of the layer, seconds.
    pub time_s: f64,
    /// The exposure each of its later pictures adds, seconds, in the order they are lit.
    pub added_s: Vec<f64>,
}

/// Seconds until the layers of `rows` are printed: the sum over [`layer_timings`].
pub fn print_time_s(settings: &PrintSettings, rows: &[Row]) -> f64 {
    let layers = layer_timings(settings, rows);
    layers.iter().map(|layer| layer.time_s).sum()
}

/// What each layer of `rows` takes, from the bottom. Its time is its exposure, the three rests
/// and the travel of every stage, then what its later pictures add. A layer lit again adds, for
/// each such row, its exposure, rests and travel, as that row has them. A second picture adds its
/// time to every layer from [`first_full_layer`](PrintSettings::first_full_layer) on.
///
/// The formula is Encrust's. Acceleration and the printer's own overheads are not in it, so the
/// result is approximate.
pub fn layer_timings(settings: &PrintSettings, rows: &[Row]) -> Vec<LayerTiming> {
    // A speed that is not filled in adds no time.
    let travel_s = |height_mm: f64, speed_mm_s: f64| {
        if speed_mm_s > 0.0 {
            height_mm / speed_mm_s
        } else {
            0.0
        }
    };
    // The exposure of a row, its rests and its travel.
    let row_s = |row: Row| {
        let (lit_s, moves) = settings.of_row(row);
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
        lit_s + rests_s + moving_s
    };
    let exposures = &settings.exposures;
    let first_full = settings.first_full_layer();
    let mut layers: Vec<LayerTiming> = Vec::new();
    // The rows of one layer stand together, the one of its first picture ahead.
    for &row in rows {
        if row.time == 0 {
            let second = exposures.way == TimesWay::Second && row.layer >= first_full;
            let second_s = exposures.added_s.first().copied().filter(|_| second);
            layers.push(LayerTiming {
                time_s: row_s(row) + second_s.unwrap_or(0.0),
                added_s: second_s.into_iter().collect(),
            });
        } else if exposures.way == TimesWay::Again
            && let Some(layer) = layers.last_mut()
        {
            layer.time_s += row_s(row);
            layer.added_s.push(settings.of_row(row).0);
        }
    }
    layers
}

/// Resin the layers cure, millilitres: the lit area of each times the layer height.
pub fn resin_ml(layers: &[LayerFacts], layer_mm: f64) -> f64 {
    let area_mm2: f64 = layers.iter().map(|layer| layer.area_mm2).sum();
    area_mm2 * layer_mm / 1000.0
}
