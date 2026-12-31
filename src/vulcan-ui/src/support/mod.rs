// SPDX-License-Identifier: AGPL-3.0-only
//! The panels of the Support workspace: the rules and the hand edits.

use std::sync::Arc;

use vulcan_cmd::{Issue, IssueKind, IssueList, Session};
use vulcan_graph::eval::StepState;
use vulcan_graph::scene::{self, EDIT_SUPPORTS, MODEL, SUPPORTS};
use vulcan_graph::{ObjectId, Value, built_in_name};

use crate::lists::{is_kind, model_of};
use crate::panel_context::PanelEnv;
use crate::shell_mod::panel_id;
use crate::{PanelView, UiMod, UiRegistrar, UiRegistryError};

pub(crate) mod cards;
mod edits;
mod rules;
#[cfg(test)]
mod tests;

pub(crate) use edits::edit_list;
pub(crate) use rules::{older_text, rule_cards, work_again_button};

/// The model the panels are about: the selected one, else the one of the selected step.
pub(crate) fn shown_model(session: &Session) -> Option<ObjectId> {
    let document = session.editor().document();
    session
        .selection()
        .primary()
        .filter(|&id| is_kind(document, id, MODEL))
        .or_else(|| model_of(document, session.selected_step()?))
}

/// How many supports the shown model has and their volume, as the last step that is on and makes
/// supports says it; none while that step has no result.
pub(crate) fn supports_line(env: PanelEnv<'_>) -> Option<String> {
    let session = env.session();
    let document = session.editor().document();
    let model = shown_model(session)?;
    let step = scene::steps_of(document, model)
        .into_iter()
        .rfind(|&step| {
            let on = document
                .object(step)
                .and_then(|object| object.value(&built_in_name("on")));
            on != Some(&Value::Bool(false))
                && (is_kind(document, step, SUPPORTS) || is_kind(document, step, EDIT_SUPPORTS))
        })?;
    let info = env.engine.evaluator().state(model, step);
    (info.state == StepState::Ready).then_some(info.facts)
}

/// The islands of `model` in `list` that are not hidden.
pub(crate) fn islands_of(list: &IssueList, model: ObjectId) -> impl Iterator<Item = &Issue> {
    list.issues.iter().filter(move |issue| {
        issue.kind == IssueKind::Island && issue.model == Some(model) && !issue.hidden
    })
}

/// The ids of the panels.
const PANELS: [&str; 2] = ["support.rules", "support.edits"];

/// Draws the Rules and Hand edits panels.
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
                    match id {
                        "support.rules" => Box::new(rules::RulesView),
                        _ => Box::new(edits::EditsView),
                    }
                }),
            )?;
        }
        Ok(())
    }
}

/// An edit of an Edit supports step that the next click in the view puts anew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RePlace {
    /// The project the step is in, as `Session::project` numbers it.
    pub project: u64,
    /// The step that holds the item.
    pub step: ObjectId,
    /// The item's number.
    pub item: u32,
    /// Whether the click has to hit a support rather than the model.
    pub on_support: bool,
    /// Whether the click puts an end of a fin.
    pub fin_end: bool,
}

impl RePlace {
    /// Whether the edit is still there: its project is the open one and its step still lists it.
    pub(crate) fn stands(&self, session: &Session) -> bool {
        let document = session.editor().document();
        let held = document
            .object(self.step)
            .and_then(|step| step.value(&built_in_name("edits")));
        session.project() == self.project
            && matches!(held, Some(Value::Items(edits))
                if edits.iter().any(|edit| edit.number == self.item))
    }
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
