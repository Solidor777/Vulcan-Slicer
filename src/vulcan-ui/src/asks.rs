// SPDX-License-Identifier: AGPL-3.0-only
//! What the window asks for before it runs a command from a menu, the search or a key, so that a
//! person can complete every command those offer.

use vulcan_cmd::plate::{machine, picked_resin, print_settings, times_way};
use vulcan_cmd::{CommandDef, CommandId, Session};
use vulcan_graph::scene::{self, BOOLEAN, GROUP, HOLLOW, MODEL, OTHER_PIECE, SKIN, SLICE};
use vulcan_graph::{
    Catalog, ChoiceOption, Document, KindSchema, Message, ObjectId, ParamDef, ParamType,
    ParamValues, QualifiedName, Unit, Value, built_in_name,
};

use crate::graph::name_of;
use crate::invoke::ParamPrompt;
use crate::lists::is_kind;
use crate::panel_context::PanelEffect;
use crate::properties::slice_step;
use crate::shape;
use crate::shell_mod::command_id;
use crate::strings::define_texts;
use crate::view3d::{HoleRef, NO_OTHER_MODEL};
use crate::{GraphUiMod, Strings, View3dUiMod};

define_texts! {
    pub(crate) enum AskText {
        /// The choice that takes objects out of their group.
        NoParent => "asks.no_parent" = "None (take out of group)",
        /// The name a new fold starts with.
        FoldName => "asks.fold_name" = "Fold",
        /// The line above the settings of Exposure test for a printer with two times.
        TwoTimes => "asks.two_times" = "This printer can test two times at once.",
    }
}

/// What a command needs before it runs.
pub(crate) enum Asked {
    /// The command can run with these settings. When it cannot act on the selection, the run
    /// says why.
    Run(ParamValues),
    /// The person is asked first.
    Prompt(Box<ParamPrompt>),
    /// Another command runs in its place, with these settings.
    Instead(CommandId, ParamValues),
}

/// Whether running `command` from an entry asks for something before it does anything.
pub(crate) fn opens_question(command: &CommandId) -> bool {
    let asking = [
        "file.open",
        "file.save_as",
        "file.import",
        "file.export",
        "slice.save",
        "step.replace_file",
        "step.add",
        "step.rename",
        "step.set_colour",
        "object.rename",
        "object.group",
        "object.set_parent",
        "object.scale",
        "object.set_colour",
        "object.copy",
        "graph.fold",
        "plate.exposure_test",
    ];
    asking.contains(&command.to_string().as_str())
}

/// The two models of a selection that holds two models and nothing else: the one chosen last,
/// which a combination keeps, and the other.
fn chosen_pair(session: &Session) -> Option<(ObjectId, ObjectId)> {
    let document = session.editor().document();
    match *session.selection().ids() {
        [other, kept] if is_kind(document, other, MODEL) && is_kind(document, kept, MODEL) => {
            Some((kept, other))
        }
        _ => None,
    }
}

/// What an entry of the menu bar does. Join, Subtract and Intersect take the other model from the
/// next click in the view while one model is selected. Every other entry, and those without one,
/// runs its command and asks for what that lacks, as the search does.
pub(crate) fn menu_effect(session: &Session, command: CommandId) -> PanelEffect {
    let document = session.editor().document();
    let model = session.selection().primary();
    let combines = match command.to_string().as_str() {
        "shape.join" => Some("join"),
        "shape.subtract" => Some("subtract"),
        "shape.intersect" => Some("intersect"),
        _ => None,
    };
    let one = chosen_pair(session).is_none()
        && model.is_some_and(|model| is_kind(document, model, MODEL));
    match combines.filter(|_| one) {
        Some(way) => {
            let way = Value::Choice(way.to_owned());
            let settings = ParamValues::from([(built_in_name("do"), way)]);
            PanelEffect::Invoke(command_id("view.pick_other"), settings)
        }
        None => PanelEffect::Invoke(command, ParamValues::new()),
    }
}

/// Why the entry of Join, Subtract or Intersect is greyed: a model is selected and there is no
/// other one. `None` for every other command and state.
pub(crate) fn no_other_model(session: &Session, command: &CommandId) -> Option<Message> {
    let combines = ["shape.join", "shape.subtract", "shape.intersect"];
    if !combines.contains(&command.to_string().as_str()) {
        return None;
    }
    let document = session.editor().document();
    let selected = session.selection().primary();
    let model = selected.filter(|&model| is_kind(document, model, MODEL))?;
    let alone = !has_other_model(document, model);
    let key = QualifiedName::parse(NO_OTHER_MODEL).expect("a built-in message key is valid");
    alone.then(|| Message::new(key))
}

/// Whether there is a model beside `model`.
pub(crate) fn has_other_model(document: &Document, model: ObjectId) -> bool {
    document
        .objects()
        .any(|object| object.id() != model && is_kind(document, object.id(), MODEL))
}

/// The step types that can be added after another step, with Hollow and Skin last.
pub(crate) fn addable_kinds(catalog: &Catalog) -> impl Iterator<Item = &KindSchema> {
    let mut kinds: Vec<&KindSchema> = catalog
        .kinds()
        .filter(|kind| {
            let id = kind.id.to_string();
            // The Slice step stands on its plate and follows no step. A Boolean and an Other
            // piece come with what they read, from commands of their own.
            id.starts_with("step.")
                && ![SLICE, BOOLEAN, OTHER_PIECE].contains(&id.as_str())
                && kind.params.get(&built_in_name("input")).is_some()
        })
        .collect();
    kinds.sort_by_key(|kind| {
        let id = kind.id.to_string();
        [HOLLOW, SKIN].iter().position(|&last| last == id)
    });
    kinds.into_iter()
}

/// What `def` needs, or `None` when its own settings say what to ask.
pub(crate) fn ask(
    def: &CommandDef,
    session: &Session,
    strings: &Strings,
    graph: &GraphUiMod,
    view: &View3dUiMod,
    hole: Option<HoleRef>,
) -> Option<Asked> {
    let id = def.id.to_string();
    let document = session.editor().document();
    let step = session.selected_step();
    let nodes: Vec<ObjectId> = session
        .selection()
        .ids()
        .iter()
        .copied()
        .filter(|&node| is_node(document, node))
        .collect();
    let title = def.label.clone();
    let prompt = |command: &str, fields, fixed: ParamValues| {
        let command = command_id(command);
        let prompt = ParamPrompt::asking(command, title.clone(), fields, fixed);
        Asked::Prompt(Box::new(prompt))
    };
    let run = |name: &str, value| Asked::Run(ParamValues::from([(built_in_name(name), value)]));
    let field = |name: &str, start: Option<Value>| {
        let mut field = def
            .params
            .get(&built_in_name(name))
            .expect("a built-in setting")
            .clone();
        field.default = start;
        field
    };
    let one = |name: &str, value| ParamValues::from([(built_in_name(name), value)]);
    Some(match id.as_str() {
        "object.rename" | "step.rename" => {
            let (command, setting, target) = match step {
                Some(step) => ("step.rename", "step", Some(step)),
                None if id == "object.rename" => {
                    ("object.rename", "object", session.selection().primary())
                }
                None => ("step.rename", "step", None),
            };
            let Some(target) = target else {
                return Some(run("name", Value::Text(String::new())));
            };
            let present = Value::Text(name_of(session, target));
            prompt(
                command,
                vec![(field("name", Some(present)), Vec::new())],
                one(setting, Value::Ref(Some(target))),
            )
        }
        // Delete takes the picked hole, not the step that holds it.
        "object.delete" if hole.is_some() => {
            let hole = hole?;
            let settings = [
                ("step", Value::Ref(Some(hole.step))),
                ("setting", Value::Text("holes".to_owned())),
                ("item", Value::Int(hole.item.into())),
            ];
            let settings = settings
                .into_iter()
                .map(|(name, value)| (built_in_name(name), value))
                .collect();
            Asked::Instead(command_id("step.remove_item"), settings)
        }
        "object.delete" | "step.remove" if graph.marked_steps(step).len() > 1 => {
            let steps = Value::RefList(graph.marked_steps(step));
            Asked::Instead(command_id("step.remove"), one("steps", steps))
        }
        "object.group" if !nodes.is_empty() => {
            let start = def
                .params
                .get(&built_in_name("name"))
                .and_then(|d| d.default.clone());
            prompt(
                &id,
                vec![(field("name", start), Vec::new())],
                ParamValues::new(),
            )
        }
        "object.set_parent" if !nodes.is_empty() => prompt(
            &id,
            vec![parent_field(session, strings, &nodes)],
            ParamValues::new(),
        ),
        "object.scale" if !nodes.is_empty() => {
            let factors = ["x", "y", "z"].map(|axis| {
                let start = def
                    .params
                    .get(&built_in_name(axis))
                    .and_then(|d| d.default.clone());
                (field(axis, start), Vec::new())
            });
            prompt(&id, factors.into(), ParamValues::new())
        }
        "object.set_colour" => match nodes.first() {
            Some(&node) => {
                let start = Some(present_colour(document, node));
                prompt(
                    &id,
                    vec![(field("colour", start), Vec::new())],
                    ParamValues::new(),
                )
            }
            None => run("colour", Value::Text(String::new())),
        },
        "step.set_colour" => match step {
            Some(step) => {
                let start = Some(present_colour(document, step));
                prompt(
                    &id,
                    vec![(field("colour", start), Vec::new())],
                    one("step", Value::Ref(Some(step))),
                )
            }
            None => run("colour", Value::Text(String::new())),
        },
        "step.add" => {
            let model = session.selection().primary();
            if !model.is_some_and(|model| is_kind(document, model, MODEL)) {
                return Some(run("kind", Value::Text(String::new())));
            }
            let kinds = addable_kinds(session.editor().catalog())
                .map(|kind| (kind.label.clone(), Value::Text(kind.id.to_string())));
            let kind = choice_field("kind", &field("kind", None), kinds);
            let mut fixed = one("model", Value::Ref(model));
            // The new step follows the selected one, when that is a step of this model.
            let chain = model.map(|model| scene::steps_of(document, model));
            if let (Some(step), Some(chain)) = (step, chain)
                && chain.contains(&step)
            {
                fixed.insert(built_in_name("after"), Value::Ref(Some(step)));
            }
            prompt(&id, vec![kind], fixed)
        }
        "shape.join" | "shape.subtract" | "shape.intersect" => {
            if let Some((kept, other)) = chosen_pair(session) {
                let mut settings = one("model", Value::Ref(Some(kept)));
                settings.insert(built_in_name("with"), Value::Ref(Some(other)));
                return Some(Asked::Run(settings));
            }
            let model = session
                .selection()
                .primary()
                .filter(|&model| is_kind(document, model, MODEL));
            let fixed = model.map_or_else(ParamValues::new, |model| {
                one("model", Value::Ref(Some(model)))
            });
            let with = other_model(session, &field("with", None), model);
            // With no other model there is nothing to ask, and the run says what is missing.
            if with.1.is_empty() {
                return Some(Asked::Run(fixed));
            }
            prompt(&id, vec![with], fixed)
        }
        "shape.set_tool" => {
            let step = step?;
            let model = shape::owner(session, step)?;
            let mut fixed = one("model", Value::Ref(Some(model)));
            fixed.insert(built_in_name("step"), Value::Ref(Some(step)));
            let with = other_model(session, &field("with", None), Some(model));
            if with.1.is_empty() {
                return Some(Asked::Run(fixed));
            }
            prompt(&id, vec![with], fixed)
        }
        // Copy and cut take the marked steps, and with no step selected the models and groups.
        "clipboard.copy" | "clipboard.cut" if step.is_some() => {
            run("steps", Value::RefList(graph.marked_steps(step)))
        }
        "graph.fold" => {
            let steps = Value::RefList(graph.marked_steps(step));
            if step.is_none() {
                return Some(Asked::Run(ParamValues::from([
                    (built_in_name("steps"), steps),
                    (built_in_name("name"), Value::Text(String::new())),
                ])));
            }
            let start = Value::Text(strings.text(AskText::FoldName).to_owned());
            prompt(
                &id,
                vec![(field("name", Some(start)), Vec::new())],
                one("steps", steps),
            )
        }
        "graph.unfold" => run("steps", Value::RefList(graph.marked_steps(step))),
        "graph.tidy" => run("model", Value::Ref(graph.tidied_level())),
        // The view's bar asks how many.
        "object.copy" if !nodes.is_empty() => {
            Asked::Instead(command_id("view.copy"), ParamValues::new())
        }
        "plate.arrange" => Asked::Run(view.arrange_settings()),
        "plate.exposure_test" => {
            let (plate, _) = slice_step(document)?;
            let start = |name: &str| def.params.get(&built_in_name(name))?.default.clone();
            let resin_s = print_settings(document, plate).map(|print| Value::Number {
                value: print.exposure_s,
                unit: Unit::Second,
            });
            let way = machine(document, plate).map(|machine| times_way(&machine));
            let two = way.and_then(|way| way.most_times()) == Some(2);
            let count = if two {
                Some(Value::Int(2))
            } else {
                start("count")
            };
            let fields = [
                ("first", resin_s),
                ("step", start("step")),
                ("count", count),
            ];
            let fields = fields.map(|(name, start)| (field(name, start), Vec::new()));
            let model = session
                .selection()
                .primary()
                .filter(|&model| is_kind(document, model, MODEL));
            let fixed = model.map_or_else(ParamValues::new, |model| {
                one("object", Value::Ref(Some(model)))
            });
            let mut prompt =
                ParamPrompt::asking(def.id.clone(), title.clone(), fields.into(), fixed);
            prompt.note = two.then(|| strings.text(AskText::TwoTimes).to_owned());
            Asked::Prompt(Box::new(prompt))
        }
        "profile.save_from_project" => {
            let (plate, _) = slice_step(document)?;
            let resin = picked_resin(document, plate).map(|resin| Value::Text(resin.name));
            let mut fixed = one("kind", Value::Choice("resin".to_owned()));
            fixed.insert(built_in_name("plate"), Value::Ref(Some(plate)));
            prompt(&id, vec![(field("name", resin), Vec::new())], fixed)
        }
        _ => return None,
    })
}

/// One asked setting, and for a choice the value each option stands for.
pub(crate) type Field = (ParamDef, Vec<(String, Value)>);

/// A required choice in place of `real`, each option a text and the value it stands for.
fn choice_field(
    name: &str,
    real: &ParamDef,
    options: impl Iterator<Item = (String, Value)>,
) -> Field {
    let (options, values) = options
        .enumerate()
        .map(|(index, (label, value))| {
            let id = format!("option_{index}");
            (
                ChoiceOption {
                    id: id.clone(),
                    label,
                },
                (id, value),
            )
        })
        .unzip();
    let field = ParamDef {
        name: built_in_name(name),
        label: real.label.clone(),
        ty: ParamType::Choice { options },
        default: None,
        help: real.help.clone(),
    };
    (field, values)
}

/// The choice of a model other than `own`, in place of the setting `real`.
fn other_model(session: &Session, real: &ParamDef, own: Option<ObjectId>) -> Field {
    let document = session.editor().document();
    let models = document
        .objects()
        .map(|object| object.id())
        .filter(|&other| is_kind(document, other, MODEL) && Some(other) != own)
        .map(|other| (name_of(session, other), Value::Ref(Some(other))));
    choice_field("with", real, models)
}

/// The choice of where `nodes` can go.
fn parent_field(session: &Session, strings: &Strings, nodes: &[ObjectId]) -> Field {
    let document = session.editor().document();
    let none = (strings.text(AskText::NoParent).to_owned(), Value::Ref(None));
    let parents = document
        .objects()
        .map(|object| object.id())
        .filter(|&parent| is_node(document, parent) && !nodes.contains(&parent))
        .filter(|&parent| {
            nodes
                .iter()
                .all(|&node| scene::check_parent(document, node, Some(parent)).is_ok())
        })
        .map(|parent| (name_of(session, parent), Value::Ref(Some(parent))));
    let real = ParamDef {
        name: built_in_name("parent"),
        label: "Parent".to_owned(),
        ty: ParamType::Ref {
            kinds: Vec::new(),
            optional: true,
        },
        default: None,
        help: String::new(),
    };
    choice_field("parent", &real, std::iter::once(none).chain(parents))
}

fn present_colour(document: &Document, id: ObjectId) -> Value {
    let present = document
        .object(id)
        .and_then(|object| object.value(&built_in_name("colour")));
    present
        .cloned()
        .unwrap_or_else(|| Value::Text(String::new()))
}

fn is_node(document: &Document, id: ObjectId) -> bool {
    is_kind(document, id, MODEL) || is_kind(document, id, GROUP)
}
