// SPDX-License-Identifier: AGPL-3.0-only
//! The rules of a Supports step: how far its work is, the list they came from and a card for each.

use vulcan_graph::eval::StepState;
use vulcan_graph::scene::{self, SUPPORTS};
use vulcan_graph::{
    Document, GestureId, Item, Message, ObjectId, ParamValues, Value, built_in_name,
};
use vulcan_profile::Kind;
use vulcan_profile::support::rule_items;
use vulcan_support::Maker;

use super::cards::{self, Card, KnownType};
use super::shown_model;
use crate::editors::take_cancelled_gestures;
use crate::lists::is_kind;
use crate::panel_context::scrolled_rows;
use crate::properties::setting_rows;
use crate::shell_mod::command_id;
use crate::strings::define_texts;
use crate::theme;
use crate::{PanelContext, PanelView, Strings};

define_texts! {
    pub(super) enum RulesText {
        SelectModel => "support.select_model" = "Select a model to support.",
        NoSupports => "support.no_supports" = "No supports yet",
        AddSupports => "support.add" = "Add supports",
        /// Placeholder: `percent`.
        Working => "support.working" = "{percent}%",
        Stop => "support.stop" = "Stop",
        Update => "support.update" = "Update",
        UpdateHelp => "support.update_help" = "Makes these supports again, the way this version of Vulcan does.",
        Older => "support.older" = "Made by an older version.",
        OneByHand => "support.one_by_hand" = "1 support added by hand.",
        /// Placeholder: `count`.
        ByHand => "support.by_hand" = "{count} supports added by hand.",
        RuleList => "support.rule_list" = "Rule list",
        RuleListHelp => "support.rule_list_help"
            = "A saved set of rules for placing supports. Choose one, or save your own.",
        /// Placeholder: `name`.
        Changed => "support.list_changed" = "{name}, changed",
        SaveAs => "support.save_as" = "Save as…",
        Profiles => "support.profiles" = "Profiles…",
        Name => "support.list_name" = "Name",
        Save => "support.save" = "Save",
        Cancel => "support.cancel" = "Cancel",
        AddRule => "support.add_rule" = "Add rule",
        AddRuleHelp => "support.add_rule_help"
            = "Adds a rule for where supports (thin struts that hold the model up) go.",
    }
}

/// The key of the message of a step a person stopped.
const STOPPED: &str = "graph.stopped";

/// How often the bar of a step at work is drawn again.
const REFRESH: std::time::Duration = std::time::Duration::from_millis(100);

/// The width of the bar of a step at work, in logical pixels.
const BAR_WIDTH: f32 = 70.0;

/// A dragged item of a step's list: the step and the item's number.
pub(super) struct Dragged(pub(super) ObjectId, pub(super) u32);

/// The view of the Rules panel.
pub(super) struct RulesView;

impl PanelView for RulesView {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let session = cx.session();
        let strings = cx.strings();
        let document = session.editor().document();
        let selected = session.selected_step();
        let model = shown_model(session);
        theme::panel(ui, |ui| {
            let Some(model) = model else {
                ui.weak(strings.text(RulesText::SelectModel));
                return;
            };
            let chain = scene::steps_of(document, model);
            let supports = |step: &ObjectId| is_kind(document, *step, SUPPORTS);
            // The selected Supports step, else the first one of the model.
            let step = selected
                .filter(|step| chain.contains(step) && supports(step))
                .or_else(|| chain.iter().copied().find(supports));
            let Some(step) = step else {
                ui.label(strings.text(RulesText::NoSupports));
                if ui.button(strings.text(RulesText::AddSupports)).clicked() {
                    let models = Value::RefList(vec![model]);
                    run(cx, "support.add", vec![("models", models)], None);
                }
                return;
            };
            scrolled_rows(ui, |ui| {
                rule_cards(ui, cx, model, step);
                ui.separator();
                setting_rows(ui, cx, &[step], false);
            });
        });
    }
}

/// Queues the command `id` with `settings`.
pub(super) fn run(
    cx: &mut PanelContext<'_>,
    id: &str,
    settings: Vec<(&str, Value)>,
    gesture: Option<GestureId>,
) {
    let settings: ParamValues = settings
        .into_iter()
        .map(|(name, value)| (built_in_name(name), value))
        .collect();
    cx.run_command(command_id(id), settings, gesture);
}

/// The list of items that `step` holds as `setting`.
fn items<'a>(document: &'a Document, step: ObjectId, setting: &str) -> &'a [Item] {
    let object = document.object(step);
    match object.and_then(|object| object.value(&built_in_name(setting))) {
        Some(Value::Items(items)) => items,
        _ => &[],
    }
}

/// The types the rules of `step` can name: those of the steps before it in its model, then its
/// own, the first of each name.
fn known_types(document: &Document, model: ObjectId, step: ObjectId) -> Vec<KnownType<'_>> {
    let mut known: Vec<KnownType<'_>> = Vec::new();
    for holder in scene::steps_of(document, model) {
        for item in items(document, holder, "types") {
            if known
                .iter()
                .all(|known| cards::text(item, "name") != cards::text(known.item, "name"))
            {
                known.push(KnownType { holder, item });
            }
        }
        if holder == step {
            break;
        }
    }
    known
}

/// Draws the rules of the Supports step `step` of `model`, and queues a command for each change.
pub(crate) fn rule_cards(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    model: ObjectId,
    step: ObjectId,
) {
    let document = cx.session().editor().document();
    ui.push_id(("support.cards", step), |ui| {
        head(ui, cx, model, step);
        by_hand(ui, cx, model);
        let rules = items(document, step, "rules");
        let types = known_types(document, model, step);
        // Counts are of the result as it is, so there are none until the step is done.
        let ready = cx.evaluator().state(model, step).state == StepState::Ready;
        let supports = ready
            .then(|| cx.evaluator().supports(model, Some(step)).ok().flatten())
            .flatten();
        // The supports as they end up, where a later step can take a rule's support away.
        let stand = supports
            .as_ref()
            .and_then(|_| cx.evaluator().supports(model, None).ok().flatten());
        let drawn: Vec<(u32, egui::Rect)> = rules
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let made = supports.as_ref().and_then(|supports| {
                    let results = &supports.set.rules;
                    let mut made = results
                        .iter()
                        .find(|result| result.rule == item.number)?
                        .clone();
                    if let Some(stand) = &stand {
                        let own = Maker::Rule {
                            pass: supports.set.passes - 1,
                            rule: item.number,
                        };
                        let tips = stand.set.tips.iter().filter(|tip| tip.maker == own);
                        made.tips = u32::try_from(tips.count()).unwrap_or(u32::MAX);
                    }
                    Some(made)
                });
                let card = Card {
                    step,
                    item,
                    place: index + 1,
                    made: made.as_ref(),
                    types: &types,
                };
                let drag = Dragged(step, item.number);
                let rect = ui
                    .push_id(item.number, |ui| cards::card(ui, cx, &card, drag))
                    .inner;
                if ui.rect_contains_pointer(rect) {
                    super::point_at_rule(ui.ctx(), step, item.number);
                }
                (item.number, rect)
            })
            .collect();
        add_rule(ui, cx, step);
        let order: Vec<u32> = rules.iter().map(|rule| rule.number).collect();
        drop_dragged(ui, cx, step, "rules", &order, &drawn);
    });
    for gesture in take_cancelled_gestures(ui.ctx()) {
        cx.cancel_gesture(gesture);
    }
}

/// Says how many supports of `model` were put by hand, which no rule lists.
fn by_hand(ui: &mut egui::Ui, cx: &PanelContext<'_>, model: ObjectId) {
    let Ok(Some(supports)) = cx.evaluator().supports(model, None) else {
        return;
    };
    let tips = supports.set.tips.iter();
    let count = tips
        .filter(|tip| matches!(tip.maker, Maker::Hand { .. }))
        .count();
    let strings = cx.strings();
    match count {
        0 => {}
        1 => {
            ui.label(strings.text(RulesText::OneByHand));
        }
        _ => {
            let count = count.to_string();
            ui.label(strings.format(RulesText::ByHand, &[("count", &count)]));
        }
    }
}

/// The row above the cards. The list and the work of the step share it, so that the cards do not
/// move each time the step runs.
fn head(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, model: ObjectId, step: ObjectId) {
    let naming_id = ui.make_persistent_id("support.naming");
    ui.horizontal_wrapped(|ui| {
        list_menu(ui, cx, step, naming_id);
        progress(ui, cx, model, step);
    });
    naming_row(ui, cx, step, naming_id);
}

/// How far the work of the step is, and what can be done about it.
pub(super) fn progress(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    model: ObjectId,
    step: ObjectId,
) {
    let strings = cx.strings();
    let info = cx.evaluator().state(model, step);
    let target = || vec![("step", Value::Ref(Some(step)))];
    let stopped = Message::parse(STOPPED).expect("a built-in message key is valid");
    match info.state {
        StepState::Running { progress } => {
            let percent = format!("{:.0}", progress * 100.0);
            let text = strings.format(RulesText::Working, &[("percent", &percent)]);
            ui.add(
                egui::ProgressBar::new(progress)
                    .text(text)
                    .desired_width(BAR_WIDTH),
            );
            if ui.button(strings.text(RulesText::Stop)).clicked() {
                run(cx, "step.stop", target(), None);
            }
            ui.ctx().request_repaint_after(REFRESH);
        }
        StepState::Failed(why)
            if why == stopped && ui.button(strings.text(RulesText::Update)).clicked() =>
        {
            run(cx, "step.run_again", target(), None);
        }
        _ => {}
    }
    if info.older_version {
        ui.label(older_text(strings))
            .on_hover_text(strings.text(RulesText::UpdateHelp));
        work_again_button(ui, cx, step);
    }
}

/// What is said of a step whose result an older version of the program made.
pub(crate) fn older_text(strings: &Strings) -> &str {
    strings.text(RulesText::Older)
}

/// The button that has such a step worked out by this version.
pub(crate) fn work_again_button(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, step: ObjectId) {
    let strings = cx.strings();
    let button = ui.button(strings.text(RulesText::Update));
    if button
        .on_hover_text(strings.text(RulesText::UpdateHelp))
        .clicked()
    {
        let target = vec![("step", Value::Ref(Some(step)))];
        run(cx, "step.update", target, None);
    }
}

/// The drop-down of the rule lists. Choosing "Save as" opens the naming row kept at `naming_id`.
fn list_menu(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, step: ObjectId, naming_id: egui::Id) {
    let strings = cx.strings();
    let document = cx.session().editor().document();
    let held = document
        .object(step)
        .and_then(|object| object.value(&built_in_name("rule_list")));
    let list = match held {
        Some(Value::Text(list)) => list.as_str(),
        _ => "",
    };
    // The library is locked only while its names are read.
    let (names, changed) = {
        let library = cx.library();
        let lists = library.all(Kind::SupportRules);
        let names: Vec<String> = lists.iter().map(|list| list.name.clone()).collect();
        let changed = library
            .get(Kind::SupportRules, list)
            .is_some_and(|profile| {
                let rules = profile.values.get(&built_in_name("rules"));
                !matches!(rules, Some(Value::Items(rules)) if rules.as_slice() == items(document, step, "rules"))
            });
        (names, changed)
    };
    let shown = if list.is_empty() {
        strings.text(RulesText::RuleList).to_owned()
    } else if changed {
        strings.format(RulesText::Changed, &[("name", list)])
    } else {
        list.to_owned()
    };
    let name = strings.text(RulesText::RuleList);
    egui::ComboBox::from_id_salt("support.list")
        .selected_text(shown)
        .truncate()
        .show_ui(ui, |ui| {
            for other in &names {
                if ui.selectable_label(other == list, other).clicked() {
                    let settings = vec![
                        ("step", Value::Ref(Some(step))),
                        ("name", Value::Text(other.clone())),
                    ];
                    run(cx, "support.use_rules", settings, None);
                }
            }
            ui.separator();
            if ui.button(strings.text(RulesText::SaveAs)).clicked() {
                ui.data_mut(|data| data.insert_temp(naming_id, Some(String::new())));
            }
            if ui.button(strings.text(RulesText::Profiles)).clicked() {
                cx.invoke(command_id("app.profiles"));
            }
        })
        .response
        .accessible_name(name)
        .on_hover_text(strings.text(RulesText::RuleListHelp));
}

/// Asks for the name the step's rules are saved under, while one is wanted.
fn naming_row(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, step: ObjectId, naming_id: egui::Id) {
    let strings = cx.strings();
    let mut naming: Option<String> = ui.data(|data| data.get_temp(naming_id)).unwrap_or_default();
    if let Some(wanted) = &mut naming {
        let mut done = false;
        let built_in = cx.library().is_built_in(Kind::SupportRules, wanted);
        ui.horizontal_wrapped(|ui| {
            let label = strings.text(RulesText::Name);
            ui.add(
                egui::TextEdit::singleline(wanted)
                    .char_limit(255)
                    .desired_width(140.0),
            )
            .accessible_name(label);
            let save = egui::Button::new(strings.text(RulesText::Save));
            if ui
                .add_enabled(!wanted.is_empty() && !built_in, save)
                .clicked()
            {
                let saved = vec![
                    ("step", Value::Ref(Some(step))),
                    ("name", Value::Text(wanted.clone())),
                ];
                run(cx, "support.save_rules", saved, None);
                done = true;
            }
            done |= ui.button(strings.text(RulesText::Cancel)).clicked();
        });
        if done {
            naming = None;
        }
    }
    ui.data_mut(|data| data.insert_temp(naming_id, naming));
}

/// The button that adds a rule of each kind.
fn add_rule(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, step: ObjectId) {
    let text = cx.strings().text(RulesText::AddRule);
    let help = cx.strings().text(RulesText::AddRuleHelp).to_owned();
    let menu = ui.menu_button(text, |ui| {
        for kind in rule_items() {
            if ui.button(&kind.label).clicked() {
                let settings = vec![
                    ("step", Value::Ref(Some(step))),
                    ("setting", Value::Text("rules".to_owned())),
                    ("kind", Value::Text(kind.id.as_str().to_owned())),
                    ("values", Value::Text("{}".to_owned())),
                ];
                run(cx, "step.add_item", settings, None);
            }
        }
    });
    menu.response.on_hover_text(help);
}

/// While an item of the list `setting` of `step` is dragged, marks where it would go; on release
/// moves it there. `order` holds the numbers of the whole list, `drawn` the rows on screen, in
/// the list's order.
pub(super) fn drop_dragged(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    step: ObjectId,
    setting: &str,
    order: &[u32],
    drawn: &[(u32, egui::Rect)],
) {
    let Some(dragged) = egui::DragAndDrop::payload::<Dragged>(ui.ctx()) else {
        return;
    };
    let Some(pointer) = ui.ctx().pointer_interact_pos() else {
        return;
    };
    let number = dragged.1;
    if dragged.0 != step || !ui.rect_contains_pointer(ui.clip_rect()) {
        return;
    }
    let others: Vec<_> = drawn.iter().filter(|(other, _)| *other != number).collect();
    let above = others
        .iter()
        .take_while(|(_, rect)| rect.center().y < pointer.y)
        .count();
    // The place in the list without the dragged item: before the row below the pointer, else
    // after the last row.
    let rest: Vec<u32> = order.iter().copied().filter(|&at| at != number).collect();
    let place = |row: u32| rest.iter().position(|&at| at == row);
    let to = match others.get(above) {
        Some((row, _)) => place(*row),
        None => others
            .last()
            .and_then(|(row, _)| place(*row).map(|at| at + 1)),
    };
    let Some(to) = to else {
        return;
    };
    if order.get(to) == Some(&number) {
        return;
    }
    if ui.input(|input| input.pointer.any_released()) {
        let settings = vec![
            ("step", Value::Ref(Some(step))),
            ("setting", Value::Text(setting.to_owned())),
            ("item", Value::Int(i64::from(number))),
            ("to", Value::Int(i64::try_from(to).unwrap_or(i64::MAX))),
        ];
        run(cx, "step.move_item", settings, None);
        return;
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    let line = match above.checked_sub(1) {
        Some(above) => others.get(above).map(|(_, rect)| rect.bottom()),
        None => others.first().map(|(_, rect)| rect.top()),
    };
    if let Some(y) = line {
        let stroke = ui.visuals().selection.stroke;
        ui.painter().hline(ui.clip_rect().x_range(), y, stroke);
    }
}
