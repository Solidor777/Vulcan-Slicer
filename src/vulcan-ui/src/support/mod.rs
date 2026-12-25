// SPDX-License-Identifier: AGPL-3.0-only
//! The panels of the Support workspace: the rules, the islands and the hand edits.

use std::sync::Arc;

use vulcan_graph::ObjectId;

use crate::shell_mod::panel_id;
use crate::{PanelContext, PanelView, UiMod, UiRegistrar, UiRegistryError};

pub(crate) mod cards;
mod rules;
#[cfg(test)]
mod tests;

pub(crate) use rules::rule_cards;

/// The ids of the panels.
const PANELS: [&str; 3] = ["support.rules", "support.islands", "support.edits"];

/// Draws the Rules, Islands and Hand edits panels.
pub(crate) struct SupportUiMod;

impl UiMod for SupportUiMod {
    fn namespace(&self) -> &str {
        "support"
    }

    fn register_ui(&self, registrar: &mut UiRegistrar<'_>) -> Result<(), UiRegistryError> {
        for id in PANELS {
            registrar.panel_view(
                &panel_id(id),
                Arc::new(move || -> Box<dyn PanelView> {
                    if id == "support.rules" {
                        Box::new(rules::RulesView)
                    } else {
                        Box::new(EmptyView)
                    }
                }),
            )?;
        }
        Ok(())
    }
}

/// A panel with nothing in it.
struct EmptyView;

impl PanelView for EmptyView {
    fn ui(&mut self, _ui: &mut egui::Ui, _cx: &mut PanelContext<'_>) {}
}

/// An item of a Supports or Edit supports step that the next click in the view puts anew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RePlace {
    /// The step that holds the item.
    pub step: ObjectId,
    /// The item's number.
    pub item: u32,
    /// Whether the click has to hit a support rather than the model.
    pub on_support: bool,
}

/// The id under which the window keeps the item to put anew.
const RE_PLACE: &str = "support.re_place";

/// Asks for an item to be put anew by the next click in the view, or takes the request back.
pub(crate) fn ask_re_place(ctx: &egui::Context, wanted: Option<RePlace>) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique(RE_PLACE), wanted));
}

/// The item the next click in the view puts anew.
pub(crate) fn asked_re_place(ctx: &egui::Context) -> Option<RePlace> {
    ctx.data(|data| data.get_temp::<Option<RePlace>>(egui::Id::unique(RE_PLACE)))
        .flatten()
}

/// Where the window keeps the rule under the pointer, with the frame it was seen in.
fn pointed_id() -> egui::Id {
    egui::Id::unique("support.pointed_rule")
}

/// Records that the pointer is over the card of rule `item` of `step` in this frame.
fn point_at_rule(ctx: &egui::Context, step: ObjectId, item: u32) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|data| data.insert_temp(pointed_id(), (frame, step, item)));
}

/// The step and the number of the rule whose card is under the pointer.
pub(crate) fn pointed_rule(ctx: &egui::Context) -> Option<(ObjectId, u32)> {
    let seen = ctx.data(|data| data.get_temp::<(u64, ObjectId, u32)>(pointed_id()));
    // The reader may be drawn before the cards, so the frame before counts.
    seen.filter(|&(frame, _, _)| frame + 1 >= ctx.cumulative_frame_nr())
        .map(|(_, step, item)| (step, item))
}
