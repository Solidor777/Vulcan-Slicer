// SPDX-License-Identifier: AGPL-3.0-only
//! The hand edits of a model: those that lost their place first, then all in the order they are
//! done.

use glam::DAffine3;
use vulcan_geom::Spot;
use vulcan_graph::scene::{self, EDIT_SUPPORTS};
use vulcan_graph::{Item, ObjectId, Value, built_in_name};
use vulcan_support::edit::{find_fin, names};
use vulcan_support::{EditState, Maker};

use super::cards::{self, grip};
use super::rules::{Dragged, RulesText, drop_dragged, progress, run};
use super::{RePlace, ask_re_place, asked_re_place, shown_model};
use crate::lists::is_kind;
use crate::panel_context::scrolled_rows;
use crate::strings::define_texts;
use crate::theme::{self, Role};
use crate::view3d::spot_value;
use crate::{PanelContext, PanelView, Strings};

#[cfg(test)]
mod tests;

define_texts! {
    enum EditsText {
        NoEdits => "support.no_edits" = "No hand edits",
        /// Placeholder: `name`.
        Added => "support.edit_added" = "Added, {name}",
        /// Placeholder: `distance`.
        MovedTip => "support.edit_moved_tip" = "Moved tip {distance} mm",
        MovedFoot => "support.edit_moved_foot" = "Moved foot",
        /// Placeholder: `count`.
        Removed => "support.edit_removed" = "Removed {count}",
        /// Placeholders: `count`, `name`.
        Retyped => "support.edit_retyped" = "Changed {count} to {name}",
        Braced => "support.edit_braced" = "Braced 2",
        /// Placeholder: `number`.
        DrawnFin => "support.edit_drawn_fin" = "Draw fin {number}",
        MovedFin => "support.edit_moved_fin" = "Move fin",
        /// Placeholder: `length`.
        NoRoom => "support.edit_no_room" = "{length} mm of it has no room",
        /// Placeholders: `edit`, `lost`, `of`.
        Lost => "support.edit_lost" = "{edit}: {lost} of {of} lost",
        /// Placeholder: `distance`.
        Moved => "support.edit_moved" = "moved {distance} mm",
        Confirm => "support.edit_confirm" = "Confirm",
        RePlace => "support.edit_re_place" = "Re-place",
        Remove => "support.edit_remove" = "Remove",
        ClickPlace => "support.click_new_place" = "Click the new place on the model.",
        ClickSupport => "support.click_new_support" = "Click the support to use instead.",
        /// Placeholder: `number`.
        Drag => "support.drag_edit" = "Drag edit {number}",
        /// Placeholder: `number`.
        On => "support.edit_on" = "Edit {number} on",
        /// Placeholder: `number`.
        ConfirmEdit => "support.confirm_edit" = "Confirm edit {number}",
        /// Placeholder: `number`.
        RePlaceEdit => "support.re_place_edit" = "Re-place edit {number}",
        /// Placeholder: `number`.
        RemoveEdit => "support.remove_edit" = "Remove edit {number}",
    }
}

/// The view of the Hand edits panel.
pub(super) struct EditsView;

impl PanelView for EditsView {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let model = shown_model(cx.session());
        theme::panel(ui, |ui| {
            let Some(model) = model else {
                ui.weak(cx.strings().text(RulesText::SelectModel));
                return;
            };
            let document = cx.session().editor().document();
            let steps: Vec<ObjectId> = scene::steps_of(document, model)
                .into_iter()
                .filter(|&step| is_kind(document, step, EDIT_SUPPORTS))
                .collect();
            scrolled_rows(ui, |ui| edit_list(ui, cx, model, &steps));
        });
    }
}

/// One hand edit as a row shows it.
#[derive(Clone, Copy)]
struct Entry<'a> {
    step: ObjectId,
    item: &'a Item,
    /// Its place in the step's list, from 1.
    number: usize,
    /// How it fared; none for one that is off or whose step has no result.
    state: Option<EditState>,
    /// The first of its own parts that was not done, which can then be given a new place.
    lost_part: Option<u32>,
    /// How much of the line of a drawn or moved fin has no wall, millimetres.
    missing_mm: f32,
    /// Its place among the drawn fins of its step, from 1.
    drawn: usize,
    /// The ends that the fin of a drawn or moved fin's edit has now, also after it was moved
    /// again.
    standing: Option<[Spot; 2]>,
}

impl Entry<'_> {
    fn is_lost(&self) -> bool {
        matches!(self.state, Some(EditState::Lost { .. }))
    }

    fn is_done(&self) -> bool {
        matches!(self.state, Some(EditState::Held | EditState::Moved { .. }))
    }
}

/// The two places the settings `settings` of the edit `item` hold.
fn spot_pair(item: &Item, settings: [&str; 2]) -> Option<[Spot; 2]> {
    let [first, second] = settings.map(|setting| {
        let value = item.values.get(&built_in_name(setting));
        value.and_then(Value::as_spot)
    });
    Some([first?, second?])
}

/// Where the fin with the ends `ends` is once the moves among `later` are done: each move that
/// names it, by places within the reach of a fin's name, takes it on. `frame` takes imported
/// coordinates to the plate.
fn moved_on(mut ends: [Spot; 2], later: &[Entry<'_>], frame: &DAffine3) -> [Spot; 2] {
    let near = |one: Spot, other: Spot| names(one, other, frame);
    let moves = later
        .iter()
        .filter(|entry| entry.item.kind.as_str() == "move_fin" && entry.is_done());
    for entry in moves {
        let from = spot_pair(entry.item, ["first", "second"]);
        let to = spot_pair(entry.item, ["to_first", "to_second"]);
        if let (Some([first, second]), Some(to)) = (from, to)
            && (near(first, ends[0]) && near(second, ends[1])
                || near(first, ends[1]) && near(second, ends[0]))
        {
            ends = to;
        }
    }
    ends
}

/// Draws the hand edits of the Edit supports steps `steps` of `model`, and queues a command for
/// each change.
pub(crate) fn edit_list(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    model: ObjectId,
    steps: &[ObjectId],
) {
    let strings = cx.strings();
    let document = cx.session().editor().document();
    let mut entries = Vec::new();
    // The supports of the model as they end up.
    let held = cx.evaluator().supports(model, None).ok().flatten();
    for &step in steps {
        ui.push_id(("support.edit_step", step), |ui| {
            ui.horizontal_wrapped(|ui| progress(ui, cx, model, step));
        });
        let Some(object) = document.object(step) else {
            continue;
        };
        // A step that is off passes on what came into it, with the states of an earlier step.
        let supports = (object.value(&built_in_name("on")) != Some(&Value::Bool(false)))
            .then(|| cx.evaluator().supports(model, Some(step)).ok().flatten())
            .flatten();
        let Some(Value::Items(items)) = object.value(&built_in_name("edits")) else {
            continue;
        };
        // A moved fin keeps the maker of the edit that drew it.
        let pass = supports
            .as_ref()
            .and_then(|supports| supports.set.passes.checked_sub(1));
        let mut drawn = 0;
        entries.extend(items.iter().enumerate().map(|(index, item)| {
            drawn += usize::from(item.kind.as_str() == "add_fin");
            let standing = pass.and_then(|pass| {
                let maker = Maker::Hand {
                    pass,
                    edit: item.number,
                };
                let fins = &held.as_ref()?.set.fins;
                let fin = fins.iter().find(|fin| fin.maker == maker)?;
                (item.kind.as_str() == "add_fin").then_some(fin.ends)
            });
            let result = supports.as_ref().and_then(|supports| {
                let results = &supports.set.edits;
                results.iter().find(|result| result.edit == item.number)
            });
            Entry {
                step,
                item,
                number: index + 1,
                state: result.map(|result| result.state).filter(|_| item.on),
                lost_part: result.and_then(|result| result.lost.first().copied()),
                missing_mm: result.map_or(0.0, |result| result.missing_mm),
                drawn,
                standing,
            }
        }));
    }
    let frame = cx.evaluator().frames().end(model);
    for index in 0..entries.len() {
        let entry = entries[index];
        if entry.item.kind.as_str() != "move_fin" || !entry.is_done() {
            continue;
        }
        let Some(to) = spot_pair(entry.item, ["to_first", "to_second"]) else {
            continue;
        };
        let now = moved_on(to, &entries[index + 1..], &frame);
        entries[index].standing = held.as_ref().and_then(|supports| {
            let (fin, _) = find_fin(&supports.set, now, &frame)?;
            Some(supports.set.fins[fin].ends)
        });
    }
    if let Some(asked) = asked_re_place(ui.ctx()).filter(|asked| steps.contains(&asked.step)) {
        let text = if asked.on_support {
            EditsText::ClickSupport
        } else {
            EditsText::ClickPlace
        };
        ui.label(strings.text(text));
    }
    if entries.is_empty() {
        ui.weak(strings.text(EditsText::NoEdits));
        return;
    }
    for &entry in entries.iter().filter(|entry| entry.is_lost()) {
        row(ui, cx, model, entry);
    }
    let drawn: Vec<(ObjectId, u32, egui::Rect)> = entries
        .iter()
        .filter(|entry| !entry.is_lost())
        .map(|&entry| {
            let rect = row(ui, cx, model, entry);
            (entry.step, entry.item.number, rect)
        })
        .collect();
    for &step in steps {
        let of_step = entries.iter().filter(|entry| entry.step == step);
        let order: Vec<u32> = of_step.map(|entry| entry.item.number).collect();
        let rows: Vec<(u32, egui::Rect)> = drawn
            .iter()
            .filter(|(of, ..)| *of == step)
            .map(|&(_, number, rect)| (number, rect))
            .collect();
        drop_dragged(ui, cx, step, "edits", &order, &rows);
    }
}

/// Draws one hand edit and returns where it is. One that lost its place stands out of order, so it
/// has no grip.
fn row(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    model: ObjectId,
    entry: Entry<'_>,
) -> egui::Rect {
    let Entry {
        step,
        item,
        number,
        state,
        lost_part,
        missing_mm,
        drawn,
        standing,
    } = entry;
    let strings = cx.strings();
    let number = number.to_string();
    let args = [("number", number.as_str())];
    let target = || {
        vec![
            ("step", Value::Ref(Some(step))),
            ("item", Value::Int(i64::from(item.number))),
        ]
    };
    let in_list = || {
        let mut settings = target();
        settings.push(("setting", Value::Text("edits".to_owned())));
        settings
    };
    let button = |ui: &mut egui::Ui, text: EditsText, name: EditsText| {
        ui.button(strings.text(text))
            .accessible_name(strings.format(name, &args))
            .clicked()
    };
    ui.push_id((step, item.number), |ui| {
        ui.horizontal_wrapped(|ui| {
            if !entry.is_lost() {
                let name = strings.format(EditsText::Drag, &args);
                grip(ui, &name, Dragged(step, item.number));
            }
            let mut on = item.on;
            let name = strings.format(EditsText::On, &args);
            if ui.checkbox(&mut on, "").accessible_name(name).changed() {
                let mut settings = in_list();
                settings.push(("on", Value::Bool(on)));
                run(cx, "step.switch_item", settings, None);
            }
            let edit = sentence(strings, cx, model, item, drawn);
            // The words of a drawn or moved fin are clicked to select it.
            let ends = standing
                .map(|ends| ends.map(spot_value).to_vec())
                .or_else(|| fin_ends(item));
            let chosen = cx.session().supports();
            let selected = chosen.model == Some(model)
                && ends.as_ref().is_some_and(|ends| {
                    let spots = ends.iter().map(Value::as_spot);
                    let mut fins = chosen.fins.iter();
                    fins.any(|fin| fin.map(Some).into_iter().eq(spots.clone()))
                });
            let words = |ui: &mut egui::Ui, cx: &mut PanelContext<'_>, text: egui::RichText| {
                let Some(ends) = ends else {
                    ui.label(text);
                    return;
                };
                if ui.selectable_label(selected, text).clicked() {
                    let settings = vec![
                        ("model", Value::Ref(Some(model))),
                        ("fins", Value::List(ends)),
                    ];
                    run(cx, "support.select", settings, None);
                }
            };
            match state {
                Some(EditState::Lost { lost, of, .. }) => {
                    let (lost, of) = (lost.to_string(), of.to_string());
                    let args = [("edit", edit.as_str()), ("lost", &lost), ("of", &of)];
                    let colour = theme::colour(ui.ctx(), Role::Lost);
                    let lost = strings.format(EditsText::Lost, &args);
                    words(ui, cx, egui::RichText::new(lost).color(colour));
                    if lost_part.is_some() && button(ui, EditsText::RePlace, EditsText::RePlaceEdit)
                    {
                        // An added support, the target of a moved tip and the end of a fin are
                        // put on the model; every other part names a support and is put anew on
                        // one. The parts of a removal or a change of type are its supports, then
                        // its fins.
                        let on_support = match item.kind.as_str() {
                            "add" | "add_fin" | "move_fin" => false,
                            "move_tip" => lost_part != Some(1),
                            "remove" | "set_type" => lost_part
                                .is_some_and(|part| (part as usize) < listed(item, "spots")),
                            _ => true,
                        };
                        let kind = item.kind.as_str();
                        let wanted = RePlace {
                            project: cx.session().project(),
                            step,
                            item: item.number,
                            on_support,
                            fin_end: !on_support && !matches!(kind, "add" | "move_tip"),
                        };
                        ask_re_place(ui.ctx(), Some(wanted));
                        // The click that answers is no dab of the brush.
                        let select = Value::Choice("select".to_owned());
                        run(cx, "view.tool", vec![("tool", select)], None);
                    }
                    if button(ui, EditsText::Remove, EditsText::RemoveEdit) {
                        run(cx, "support.remove_lost", target(), None);
                    }
                }
                Some(EditState::Moved { by_mm }) => {
                    words(ui, cx, edit.into());
                    let distance = format!("{by_mm:.1}");
                    ui.weak(strings.format(EditsText::Moved, &[("distance", &distance)]));
                    if button(ui, EditsText::Confirm, EditsText::ConfirmEdit) {
                        run(cx, "support.confirm", target(), None);
                    }
                }
                Some(EditState::Held) | None => words(ui, cx, edit.into()),
            }
            if missing_mm > 0.5 {
                let length = format!("{missing_mm:.1}");
                ui.weak(strings.format(EditsText::NoRoom, &[("length", &length)]));
            }
        })
        .response
        .rect
    })
    .inner
}

/// How many places the list `setting` of the edit `item` holds.
fn listed(item: &Item, setting: &str) -> usize {
    match item.values.get(&built_in_name(setting)) {
        Some(Value::List(spots)) => spots.len(),
        _ => 0,
    }
}

/// The two places that name the fin a drawn or moved fin's edit leaves standing.
fn fin_ends(item: &Item) -> Option<Vec<Value>> {
    let ends = match item.kind.as_str() {
        "add_fin" => ["first", "second"],
        "move_fin" => ["to_first", "to_second"],
        _ => return None,
    };
    ends.iter()
        .map(|end| item.values.get(&built_in_name(end)).cloned())
        .collect()
}

/// What the edit `item` of `model` did, in a few words.
fn sentence(
    strings: &Strings,
    cx: &PanelContext<'_>,
    model: ObjectId,
    item: &Item,
    drawn: usize,
) -> String {
    let value = |setting: &str| item.values.get(&built_in_name(setting));
    // A fin is named by two places.
    let count = || (listed(item, "spots") + listed(item, "fins") / 2).to_string();
    match item.kind.as_str() {
        "add" => strings.format(EditsText::Added, &[("name", cards::text(item, "type"))]),
        "move_tip" => {
            let at = |setting| match value(setting) {
                Some(&Value::Spot { at, .. }) => at,
                _ => Default::default(),
            };
            // Spots are in the model's imported coordinates, which its frame takes to the plate.
            let frame = cx.evaluator().frames().end(model);
            let moved = frame.transform_vector3(at("to") - at("spot")).length();
            let distance = format!("{moved:.1}");
            strings.format(EditsText::MovedTip, &[("distance", &distance)])
        }
        "move_foot" => strings.text(EditsText::MovedFoot).to_owned(),
        "add_fin" => strings.format(EditsText::DrawnFin, &[("number", &drawn.to_string())]),
        "move_fin" => strings.text(EditsText::MovedFin).to_owned(),
        "remove" => strings.format(EditsText::Removed, &[("count", &count())]),
        "set_type" => {
            let count = count();
            let args = [
                ("count", count.as_str()),
                ("name", cards::text(item, "type")),
            ];
            strings.format(EditsText::Retyped, &args)
        }
        _ => strings.text(EditsText::Braced).to_owned(),
    }
}
