// SPDX-License-Identifier: AGPL-3.0-only
//! Which pixels of a layer belong to which part, for parts that are lit for different times.

use super::LayerRuns;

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

#[cfg(test)]
mod tests;
