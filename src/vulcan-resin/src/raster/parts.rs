// SPDX-License-Identifier: AGPL-3.0-only
//! Which pixels of a layer belong to which part, for parts that are lit for different times.

use super::{LayerRuns, Run};

/// The pixels of `whole` that a later exposure lights, each at its grey in `whole`. `models` are
/// all models of the layer drawn alone; `models_more` and `supports_more` are the models and the
/// supports that the exposure is for. A pixel of any model goes by the models alone, so where a
/// support meets a model it gets the model's time. All four are of one size.
pub fn later_picture(
    whole: &LayerRuns,
    models: &LayerRuns,
    models_more: &LayerRuns,
    supports_more: &LayerRuns,
) -> LayerRuns {
    let supports = whole.where_dark(models).where_lit(supports_more);
    whole.where_lit(models_more).brightest(&supports)
}

/// `whole` with each part in the grey of its own time, for parts that are lit once together.
/// `later` are the pictures of [`later_picture`], each holding all pixels of the next. A pixel in
/// none of them is drawn at `shades[0]` of 255, one in picture `k`, counted from 1, at
/// `shades[k]` at most. A grey becomes its share of the shade, and a lit pixel stays lit: it goes
/// below `least`, the least grey the file holds as lit, only where its own grey does.
///
/// `shades` rise from the first to the last and are at least one.
pub fn dimmed(whole: &LayerRuns, later: &[LayerRuns], shades: &[u8], least: u8) -> LayerRuns {
    let shaded = |runs: &LayerRuns, shade: u8| {
        let greys = runs.runs().map(|run| {
            let share = (u16::from(run.grey) * u16::from(shade) + 127) / 255;
            Run {
                length: run.length,
                grey: (share as u8).max(least.min(run.grey)),
            }
        });
        LayerRuns::from_runs(runs.width(), runs.height(), greys)
    };
    let darkest = shaded(whole, shades[0]);
    later
        .iter()
        .zip(shades.iter().skip(1))
        .fold(darkest, |drawn, (picture, &shade)| {
            drawn.brightest(&shaded(&whole.where_lit(picture), shade))
        })
}

#[cfg(test)]
mod tests;
