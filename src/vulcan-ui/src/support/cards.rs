// SPDX-License-Identifier: AGPL-3.0-only
//! The card of one rule: closed, a sentence made from its values; open, its settings and the
//! sizes of its support type.

use egui::emath::round_to_decimals;
use vulcan_graph::{
    GestureId, Item, ItemKind, ObjectId, ParamDef, ParamType, Value, built_in_name,
};
use vulcan_profile::support::rule_items;
use vulcan_profile::{Group, Kind, fields};
use vulcan_support::RuleResult;

use super::rules::run;
use crate::editors::{Suffix, show_field_with, with_help};
use crate::invoke::edited;
use crate::profiles::{ProfileText, off_without_tines};
use crate::shape::paint;
use crate::strings::define_texts;
use crate::units::{DECIMALS, to_display};
use crate::{EditorEnv, FieldValue, PanelContext, Strings};

define_texts! {
    enum CardText {
        /// Placeholders: `type`, `shape`, `where`.
        Sentence => "support.sentence" = "{type} {shape} on {where}",
        Vertical => "support.vertical" = "vertical",
        Angled => "support.angled" = "angled",
        Tree => "support.tree" = "tree",
        Fin => "support.fin" = "fin",
        Islands => "support.islands" = "islands",
        Lowest => "support.lowest" = "lowest points",
        Painted => "support.painted" = "painted areas",
        /// Placeholder: `from`.
        Overhangs => "support.overhangs" = "overhangs from {from}°",
        /// Placeholders: `from`, `to`.
        OverhangsTo => "support.overhangs_to" = "overhangs from {from}° to {to}°",
        EdgesOfOverhangs => "support.edges_overhangs" = "edges of overhangs",
        EdgesOfIslands => "support.edges_islands" = "edges of islands",
        EdgesOfBoth => "support.edges_both" = "edges of overhangs and islands",
        /// Placeholders: `edges`, `from`, `to`.
        EdgesAngles => "support.edges_angles" = "{edges} from {from}° to {to}°",
        /// Placeholders: `what`, `from`.
        AreaOver => "support.area_over" = "{what} over {from} mm²",
        /// Placeholders: `what`, `to`.
        AreaUnder => "support.area_under" = "{what} under {to} mm²",
        /// Placeholders: `what`, `from`, `to`.
        AreaBetween => "support.area_between" = "{what} from {from} to {to} mm²",
        /// Placeholders: `what`, `from`.
        HeightAbove => "support.height_above" = "{what}, above {from} mm",
        /// Placeholders: `what`, `to`.
        HeightBelow => "support.height_below" = "{what}, below {to} mm",
        /// Placeholders: `what`, `from`, `to`.
        HeightBetween => "support.height_between" = "{what}, {from} to {to} mm high",
        /// Placeholder: `number`.
        Drag => "support.drag" = "Drag rule {number}",
        /// Placeholders: `number`, `sentence`.
        Rule => "support.rule" = "Rule {number}: {sentence}",
        Nothing => "support.nothing" = "Nothing to support",
        OneSupport => "support.one_support" = "1 support",
        /// Placeholder: `count`.
        Supports => "support.count" = "{count} supports",
        OneFin => "support.one_fin" = "1 fin",
        /// Placeholder: `count`.
        Fins => "support.fins" = "{count} fins",
        /// Placeholders: `fins`, `supports`.
        FinsAndSupports => "support.fins_and_supports" = "{fins}, {supports}",
        /// Placeholders: `made`, `area`.
        FinArea => "support.fin_area" = "{made}. Fins add up to {area} mm² to a layer.",
        FinsNeedArea => "support.fins_need_area"
            = "Fins need an area. Use Islands, Overhangs or a painted area.",
        FinToFin => "support.fin_to_fin" = "Fin to fin",
        JoinFill => "support.join_fill"
            = "Whether the supports that fill in may run into earlier ones.",
        On => "support.on" = "On",
        /// Placeholder: `number`.
        OnRule => "support.on_rule" = "Rule {number} on",
        Copy => "support.copy" = "Copy",
        /// Placeholder: `number`.
        CopyRule => "support.copy_rule" = "Copy rule {number}",
        Remove => "support.remove" = "Remove",
        /// Placeholder: `number`.
        RemoveRule => "support.remove_rule" = "Remove rule {number}",
        Where => "support.where" = "Where",
        Angles => "support.angles" = "Angles",
        Height => "support.height" = "Height",
        Area => "support.area" = "Area",
        To => "support.to" = "to",
        AddCondition => "support.add_condition" = "Add condition",
        AddConditionHelp => "support.add_condition_help" = "Limits the rule by height or area.",
        Type => "support.type" = "Type",
        /// Placeholder: `name`.
        TypeChanged => "support.type_changed" = "{name}, changed",
        EditType => "support.edit_type" = "Edit type",
        More => "support.more" = "More",
        NewTypeName => "support.new_type_name" = "Type name",
        SaveType => "support.save_type" = "Save new type",
        SaveTypeHelp => "support.save_type_help" = "Keeps these sizes as a type of your own.",
        LeanUpTo => "support.lean" = "Lean up to",
    }
}

/// A support type a rule can name, and the step that holds it.
#[derive(Clone, Copy)]
pub(super) struct KnownType<'a> {
    pub(super) holder: ObjectId,
    pub(super) item: &'a Item,
}

/// What one card shows.
pub(super) struct Card<'a> {
    pub(super) step: ObjectId,
    pub(super) item: &'a Item,
    /// The place in the list, from 1.
    pub(super) place: usize,
    /// What the rule made; none while that is not known.
    pub(super) made: Option<&'a RuleResult>,
    pub(super) types: &'a [KnownType<'a>],
}

/// The text an item holds as `setting`, or the choice; empty when it has none.
pub(super) fn text<'a>(item: &'a Item, setting: &str) -> &'a str {
    match item.values.get(&built_in_name(setting)) {
        Some(Value::Text(text) | Value::Choice(text)) => text,
        _ => "",
    }
}

/// The number an item holds as `setting`, as it is shown; 0 when it has none.
fn shown_number(item: &Item, setting: &str) -> f64 {
    match item.values.get(&built_in_name(setting)) {
        Some(&Value::Number { value, unit }) => {
            round_to_decimals(to_display(unit, value), DECIMALS)
        }
        _ => 0.0,
    }
}

/// What a rule does, in words.
pub(crate) fn sentence(strings: &Strings, item: &Item) -> String {
    let shape = strings.text(match text(item, "shape") {
        "vertical" => CardText::Vertical,
        "angled" => CardText::Angled,
        "fin" => CardText::Fin,
        _ => CardText::Tree,
    });
    let angle = |setting| shown_number(item, setting);
    let (from, to) = (angle("angle_from"), angle("angle_to"));
    let (from_text, to_text) = (from.to_string(), to.to_string());
    let angles = [("from", from_text.as_str()), ("to", to_text.as_str())];
    let mut place = match item.kind.as_str() {
        "islands" => strings.text(CardText::Islands).to_owned(),
        "lowest" => strings.text(CardText::Lowest).to_owned(),
        "painted" => strings.text(CardText::Painted).to_owned(),
        "overhangs" if to >= 90.0 => strings.format(CardText::Overhangs, &angles[..1]),
        "overhangs" => strings.format(CardText::OverhangsTo, &angles),
        _ => {
            let of = text(item, "of");
            let edges = strings.text(match of {
                "islands" => CardText::EdgesOfIslands,
                "both" => CardText::EdgesOfBoth,
                _ => CardText::EdgesOfOverhangs,
            });
            // The angles pick rims of overhangs, and are worth naming when they were changed.
            if of == "islands" || (from == 45.0 && to >= 90.0) {
                edges.to_owned()
            } else {
                let args = [("edges", edges), angles[0], angles[1]];
                strings.format(CardText::EdgesAngles, &args)
            }
        }
    };
    let area = [
        CardText::AreaOver,
        CardText::AreaUnder,
        CardText::AreaBetween,
    ];
    let height = [
        CardText::HeightAbove,
        CardText::HeightBelow,
        CardText::HeightBetween,
    ];
    for (from, to, [over, under, between]) in [
        ("area_from", "area_to", area),
        ("height_from", "height_to", height),
    ] {
        let (from, to) = (shown_number(item, from), shown_number(item, to));
        let key = match (from > 0.0, to > 0.0) {
            (true, false) => over,
            (false, true) => under,
            (true, true) => between,
            (false, false) => continue,
        };
        let (from, to) = (from.to_string(), to.to_string());
        let args = [("what", place.as_str()), ("from", &from), ("to", &to)];
        place = strings.format(key, &args);
    }
    let args = [
        ("type", text(item, "type")),
        ("shape", shape),
        ("where", &place),
    ];
    strings.format(CardText::Sentence, &args)
}

/// What a rule made, in words: its fins and supports, and what the fins add to a layer.
pub(super) fn made_line(strings: &Strings, made: &RuleResult) -> String {
    let counted = |count: u32, one, many| match count {
        1 => strings.text(one).to_owned(),
        _ => strings.format(many, &[("count", &count.to_string())]),
    };
    let supports = || counted(made.tips, CardText::OneSupport, CardText::Supports);
    if made.fins == 0 {
        return match made.tips {
            0 => strings.text(CardText::Nothing).to_owned(),
            _ => supports(),
        };
    }
    let mut what = counted(made.fins, CardText::OneFin, CardText::Fins);
    if made.tips > 0 {
        let args = [("fins", what.as_str()), ("supports", &supports())];
        what = strings.format(CardText::FinsAndSupports, &args);
    }
    let area = format!("{:.0}", made.fin_layer_mm2);
    strings.format(CardText::FinArea, &[("made", &what), ("area", &area)])
}

/// Draws the handle, named `name`, that drags `payload` to another place in its list.
pub(super) fn grip<P: std::any::Any + Send + Sync>(ui: &mut egui::Ui, name: &str, payload: P) {
    let grip = ui.add(
        egui::Label::new("::")
            .selectable(false)
            .sense(egui::Sense::drag()),
    );
    grip.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    grip.dnd_set_drag_payload(payload);
}

/// Draws one card and returns where it is. `drag` is what its grip carries.
pub(super) fn card<P: std::any::Any + Send + Sync>(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    card: &Card<'_>,
    drag: P,
) -> egui::Rect {
    let strings = cx.strings();
    let item = card.item;
    let number = card.place.to_string();
    let args = [("number", number.as_str())];
    let open_id = ui.make_persistent_id(("support.open", item.number));
    let mut open: bool = ui.data(|data| data.get_temp(open_id)).unwrap_or_default();
    let frame = egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let grip_name = strings.format(CardText::Drag, &args);
            grip(ui, &grip_name, drag);
            ui.label(&number);
            let sentence = sentence(strings, item);
            let name = strings.format(CardText::Rule, &[args[0], ("sentence", &sentence)]);
            let button = egui::Button::selectable(open, sentence).wrap();
            if ui.add(button).accessible_name(name).clicked() {
                open = !open;
            }
        });
        // The line is there also while the count is not known, and as high as the last one known,
        // so that nothing below it moves and every field keeps its id while the step runs.
        let line_id = ui.make_persistent_id(("support.made", item.number));
        let line = match card.made {
            Some(made) => {
                let line = made_line(strings, made);
                ui.data_mut(|data| data.insert_temp(line_id, line.clone()));
                line
            }
            None => ui.data(|data| data.get_temp(line_id)).unwrap_or_default(),
        };
        let line = egui::Label::new(egui::RichText::new(line).weak());
        ui.add_visible(card.made.is_some(), line);
        ui.horizontal_wrapped(|ui| {
            let mut on = item.on;
            let response = ui.checkbox(&mut on, strings.text(CardText::On));
            if response
                .accessible_name(strings.format(CardText::OnRule, &args))
                .changed()
            {
                change(
                    cx,
                    card,
                    "step.switch_item",
                    vec![("on", Value::Bool(on))],
                    None,
                );
            }
            for (text, name, command) in [
                (CardText::Copy, CardText::CopyRule, "step.copy_item"),
                (CardText::Remove, CardText::RemoveRule, "step.remove_item"),
            ] {
                let button = ui.button(strings.text(text));
                if button
                    .accessible_name(strings.format(name, &args))
                    .clicked()
                {
                    change(cx, card, command, Vec::new(), None);
                }
            }
        });
        if item.kind.as_str() == "painted" {
            paint::on_card(ui, cx, card.step, painted_rules(cx, card.step));
        }
        if open {
            ui.separator();
            place(ui, cx, card);
            ui.separator();
            support(ui, cx, card);
        }
    });
    ui.data_mut(|data| data.insert_temp(open_id, open));
    frame.response.rect
}

/// How many painted rules the step `step` has.
fn painted_rules(cx: &PanelContext<'_>, step: ObjectId) -> usize {
    let object = cx.session().editor().document().object(step);
    match object.and_then(|object| object.value(&built_in_name("rules"))) {
        Some(Value::Items(rules)) => rules
            .iter()
            .filter(|rule| rule.kind.as_str() == "painted")
            .count(),
        _ => 0,
    }
}

/// Queues the item command `id` on the rule of `card`.
fn change(
    cx: &mut PanelContext<'_>,
    card: &Card<'_>,
    id: &str,
    own: Vec<(&str, Value)>,
    gesture: Option<GestureId>,
) {
    change_item(cx, card.step, "rules", card.item.number, id, own, gesture);
}

/// Queues the item command `id` on the item `number` of the list `setting` of `step`.
fn change_item(
    cx: &mut PanelContext<'_>,
    step: ObjectId,
    setting: &str,
    number: u32,
    id: &str,
    own: Vec<(&str, Value)>,
    gesture: Option<GestureId>,
) {
    let mut settings = vec![
        ("step", Value::Ref(Some(step))),
        ("setting", Value::Text(setting.to_owned())),
        ("item", Value::Int(i64::from(number))),
    ];
    settings.extend(own);
    run(cx, id, settings, gesture);
}

/// Draws the field of the setting `def` of `item`, named `name`, and returns its change.
pub(crate) fn field(
    ui: &mut egui::Ui,
    strings: &Strings,
    def: &ParamDef,
    item: &Item,
    name: &str,
) -> Option<(Value, Option<GestureId>)> {
    let current = FieldValue::Single(item.values.get(&def.name)?.clone());
    let env = EditorEnv {
        strings,
        enabled: true,
    };
    // The editor draws in a ui of its own, which a wrapping row moves to the next line only when
    // told how wide it will be.
    let size = ui.spacing().interact_size;
    let size = egui::vec2(2.0 * size.x, size.y);
    let shown = ui.allocate_ui(size, |ui| {
        show_field_with(ui, def, &current, &env, Suffix::Shown)
    });
    let (change, response) = shown.inner;
    with_help(response.accessible_name(name), &def.help);
    change.map(|change| (edited(&current, &change.edit), change.gesture))
}

/// Draws the field of the rule's setting `def` and queues its change.
fn rule_field(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    card: &Card<'_>,
    def: &ParamDef,
    name: &str,
) {
    if let Some((value, gesture)) = field(ui, cx.strings(), def, card.item, name) {
        let setting = Value::Text(def.name.as_str().to_owned());
        let own = vec![("name", setting), ("value", value)];
        change(cx, card, "step.set_item", own, gesture);
    }
}

/// Where the rule applies: the kind of spot and the limits on it.
fn place(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, card: &Card<'_>) {
    let strings = cx.strings();
    let item = card.item;
    let kinds = rule_items();
    let Some(kind) = kinds.iter().find(|kind| kind.id == item.kind) else {
        return;
    };
    let def = |setting: &str| kind.params.get(&built_in_name(setting));
    ui.horizontal_wrapped(|ui| {
        let name = strings.text(CardText::Where);
        ui.label(name);
        egui::ComboBox::from_id_salt("where")
            .selected_text(&kind.label)
            .show_ui(ui, |ui| {
                for other in &kinds {
                    let selected = other.id == kind.id;
                    if ui.selectable_label(selected, &other.label).clicked() && !selected {
                        let wanted = Value::Text(other.id.as_str().to_owned());
                        change(cx, card, "step.change_item", vec![("kind", wanted)], None);
                    }
                }
            })
            .response
            .accessible_name(name);
    });
    if let Some(of) = def("of") {
        ui.horizontal_wrapped(|ui| {
            with_help(ui.label(&of.label), &of.help);
            rule_field(ui, cx, card, of, &of.label);
        });
    }
    let pair = |ui: &mut egui::Ui,
                cx: &mut PanelContext<'_>,
                label: CardText,
                [from, to]: [&ParamDef; 2]| {
        ui.horizontal_wrapped(|ui| {
            ui.label(strings.text(label));
            rule_field(ui, cx, card, from, &from.label);
            ui.label(strings.text(CardText::To));
            rule_field(ui, cx, card, to, &to.label);
        });
    };
    if let (Some(from), Some(to)) = (def("angle_from"), def("angle_to")) {
        pair(ui, cx, CardText::Angles, [from, to]);
    }
    let mut hidden = Vec::new();
    for (label, from, to) in [
        (CardText::Height, "height_from", "height_to"),
        (CardText::Area, "area_from", "area_to"),
    ] {
        let (Some(from_def), Some(to_def)) = (def(from), def(to)) else {
            continue;
        };
        let id = ui.make_persistent_id((from, item.number));
        let added: bool = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        if added || shown_number(item, from) != 0.0 || shown_number(item, to) != 0.0 {
            pair(ui, cx, label, [from_def, to_def]);
        } else {
            hidden.push((label, id));
        }
    }
    if !hidden.is_empty() {
        let added = ui.menu_button(strings.text(CardText::AddCondition), |ui| {
            for (label, id) in hidden {
                if ui.button(strings.text(label)).clicked() {
                    ui.data_mut(|data| data.insert_temp(id, true));
                }
            }
        });
        added
            .response
            .on_hover_text(strings.text(CardText::AddConditionHelp));
    }
}

/// What the rule puts there: the type, the shape and the spacing.
fn support(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, card: &Card<'_>) {
    let strings = cx.strings();
    let item = card.item;
    let kinds = rule_items();
    let Some(kind) = kinds.iter().find(|kind| kind.id == item.kind) else {
        return;
    };
    if let Some(def) = kind.params.get(&built_in_name("type")) {
        type_row(ui, cx, card, def);
    }
    let fin = text(item, "shape") == "fin";
    if let Some(def) = kind.params.get(&built_in_name("shape")) {
        shape_row(ui, cx, card, def, &kinds);
        if fin {
            ui.weak(strings.text(ProfileText::FinUntried));
        }
    }
    for setting in ["lean", "spacing", "join"] {
        let Some(def) = kind.params.get(&built_in_name(setting)) else {
            continue;
        };
        if setting == "lean" && text(item, "shape") != "angled" {
            continue;
        }
        let mut def = def.clone();
        if fin && setting == "join" {
            strings.text(CardText::JoinFill).clone_into(&mut def.help);
        }
        let label = match setting {
            "lean" => strings.text(CardText::LeanUpTo),
            "spacing" if fin => strings.text(CardText::FinToFin),
            _ => def.label.as_str(),
        };
        ui.horizontal_wrapped(|ui| {
            with_help(ui.label(label), &def.help);
            rule_field(ui, cx, card, &def, label);
        });
    }
}

/// The drop-down of shapes. It lists every shape a kind of rule has, those that the rule's own
/// kind cannot take greyed.
fn shape_row(
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    card: &Card<'_>,
    def: &ParamDef,
    kinds: &[ItemKind],
) {
    let strings = cx.strings();
    let options = |def: &ParamDef| match &def.ty {
        ParamType::Choice { options } => options.clone(),
        _ => Vec::new(),
    };
    let own = options(def);
    let all = kinds
        .iter()
        .filter_map(|kind| kind.params.get(&def.name))
        .map(options)
        .max_by_key(Vec::len)
        .unwrap_or_default();
    let wanted = text(card.item, "shape");
    let shown = all.iter().find(|option| option.id == wanted);
    ui.horizontal_wrapped(|ui| {
        with_help(ui.label(&def.label), &def.help);
        let shape = egui::ComboBox::from_id_salt("shape")
            .selected_text(shown.map_or("", |option| option.label.as_str()))
            .show_ui(ui, |ui| {
                for option in &all {
                    let offered = own.iter().any(|own| own.id == option.id);
                    let selected = option.id == wanted;
                    let button = egui::Button::selectable(selected, &option.label);
                    let response = ui.add_enabled(offered, button);
                    // Only fins are left out of some kinds.
                    let response =
                        response.on_disabled_hover_text(strings.text(CardText::FinsNeedArea));
                    if response.clicked() && !selected {
                        let own = vec![
                            ("name", Value::Text(def.name.as_str().to_owned())),
                            ("value", Value::Choice(option.id.clone())),
                        ];
                        change(cx, card, "step.set_item", own, None);
                    }
                }
            })
            .response
            .accessible_name(&def.label);
        with_help(shape, &def.help);
    });
}

/// The drop-down of support types, and the sizes of the one the rule names.
fn type_row(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, card: &Card<'_>, def: &ParamDef) {
    let strings = cx.strings();
    let wanted = text(card.item, "type");
    let held = card
        .types
        .iter()
        .find(|known| text(known.item, "name") == wanted);
    let mut names: Vec<String> = card
        .types
        .iter()
        .map(|known| text(known.item, "name").to_owned())
        .collect();
    // The library is locked only while it is read.
    let changed = {
        let library = cx.library();
        for profile in library.all(Kind::SupportType) {
            if !names.contains(&profile.name) {
                names.push(profile.name.clone());
            }
        }
        let profile = library.get(Kind::SupportType, wanted);
        held.zip(profile).is_some_and(|(held, profile)| {
            fields(Kind::SupportType).iter().any(|field| {
                let name = &field.def.name;
                held.item.values.get(name) != profile.values.get(name)
            })
        })
    };
    let editing_id = ui.make_persistent_id(("support.edit_type", card.item.number));
    let mut editing: bool = ui
        .data(|data| data.get_temp(editing_id))
        .unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        let name = strings.text(CardText::Type);
        with_help(ui.label(name), &def.help);
        let shown = if changed {
            strings.format(CardText::TypeChanged, &[("name", wanted)])
        } else {
            wanted.to_owned()
        };
        let picked = egui::ComboBox::from_id_salt("type")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for other in &names {
                    if ui.selectable_label(other == wanted, other).clicked() && other != wanted {
                        let settings = vec![
                            ("step", Value::Ref(Some(card.step))),
                            ("item", Value::Int(i64::from(card.item.number))),
                            ("name", Value::Text(other.clone())),
                        ];
                        run(cx, "support.use_type", settings, None);
                    }
                }
            })
            .response
            .accessible_name(name);
        with_help(picked, &def.help);
        let button = egui::Button::selectable(editing, strings.text(CardText::EditType));
        if ui.add_enabled(held.is_some(), button).clicked() {
            editing = !editing;
        }
    });
    ui.data_mut(|data| data.insert_temp(editing_id, editing));
    if let Some(held) = held.filter(|_| editing) {
        ui.indent("type_fields", |ui| type_fields(ui, cx, card, *held));
    }
}

/// The sizes of a type, written to the step that holds it, and saving them under a new name.
fn type_fields(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, card: &Card<'_>, held: KnownType<'_>) {
    let strings = cx.strings();
    let mut row = |ui: &mut egui::Ui, def: &ParamDef| {
        ui.horizontal_wrapped(|ui| {
            with_help(ui.label(&def.label), &def.help);
            if let Some((value, gesture)) = field(ui, strings, def, held.item, &def.label) {
                let setting = Value::Text(def.name.as_str().to_owned());
                let own = vec![("name", setting), ("value", value)];
                let number = held.item.number;
                let command = "step.set_item";
                change_item(cx, held.holder, "types", number, command, own, gesture);
            }
        });
    };
    let all = fields(Kind::SupportType);
    let of = |group| all.iter().filter(move |field| field.group == Some(group));
    for field in all
        .iter()
        .filter(|field| !matches!(field.group, Some(Group::Fin | Group::More)))
    {
        row(ui, &field.def);
    }
    ui.weak(strings.text(ProfileText::Fin));
    for field in of(Group::Fin) {
        let off = off_without_tines(&held.item.values, &field.def.name);
        let shown = ui.add_enabled_ui(!off, |ui| row(ui, &field.def));
        if off {
            shown
                .response
                .on_disabled_hover_text(strings.text(ProfileText::TinesOff));
        }
    }
    ui.collapsing(strings.text(CardText::More), |ui| {
        for field in of(Group::More) {
            row(ui, &field.def);
        }
    });
    let id = ui.make_persistent_id("support.new_type");
    let mut new: String = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    let taken = cx.library().get(Kind::SupportType, &new).is_some();
    ui.horizontal_wrapped(|ui| {
        let hint = strings.text(CardText::NewTypeName);
        let edit = egui::TextEdit::singleline(&mut new)
            .hint_text(hint)
            .char_limit(255)
            .desired_width(140.0);
        ui.add(edit).accessible_name(hint);
        let save = egui::Button::new(strings.text(CardText::SaveType));
        let saved = ui
            .add_enabled(!new.is_empty() && !taken, save)
            .on_hover_text(strings.text(CardText::SaveTypeHelp));
        if saved.clicked() {
            let settings = vec![
                ("step", Value::Ref(Some(card.step))),
                ("type", Value::Text(text(held.item, "name").to_owned())),
                ("name", Value::Text(new.clone())),
            ];
            run(cx, "support.save_type", settings, None);
            new.clear();
        }
    });
    ui.data_mut(|data| data.insert_temp(id, new));
}
