// SPDX-License-Identifier: AGPL-3.0-only
//! The graph panel and the commands of the graph: wires, node positions and folds.

use std::sync::LazyLock;

use vulcan_graph::scene::{self, EDIT_SUPPORTS, FOLD, GROUP, MODEL, SUPPORTS};
use vulcan_graph::step::StepTypes;
use vulcan_graph::{
    Catalog, Document, KindId, Message, ObjectId, ParamName, ParamType, ParamValues, QualifiedName,
    Unit, Value,
};

use super::{
    def, is_step_kind, kind_of, link, links, model_of_step, name, reference, references, refused,
    register_kind, register_messages, schema, text, text_of,
};
use crate::{
    CommandContext, CommandDef, CommandError, CommandId, DockSide, Mod, PanelDef, PanelId,
    Registrar, RegistryError, Session,
};

const TEXTS: [(&str, &str); 8] = [
    ("graph.history_start", "Start"),
    (
        "graph.steps_only",
        "Only steps can be wired. Use Set parent for models and groups.",
    ),
    (
        "graph.positions",
        "Every moved node needs its starting position.",
    ),
    ("graph.neighbours", "Only neighbouring steps can be folded."),
    ("graph.mark_steps", "Mark steps next to each other first."),
    ("graph.folded", "A step is already folded. Unfold it first."),
    ("graph.nothing_folded", "Select a folded step first."),
    ("graph.cut_off", "Steps no longer part of {model}: {count}."),
];

/// The built-in step types, which say what a wire carries.
static STEP_TYPES: LazyLock<StepTypes> = LazyLock::new(|| {
    let mut types = StepTypes::new();
    vulcan_ops::register(&mut types);
    types
});

/// Registers the fold kind and the commands that work on the graph.
#[derive(Debug, Clone, Copy, Default)]
pub struct GraphMod;

impl GraphMod {
    /// The built-in step types, by which the frames of a document are worked out.
    pub(crate) fn step_types() -> &'static StepTypes {
        &STEP_TYPES
    }

    /// Whether the result of step `from` may feed `input` of step `to`, both of built-in step
    /// types.
    pub fn check_connect(
        document: &Document,
        from: ObjectId,
        to: ObjectId,
        input: &ParamName,
    ) -> Result<(), Message> {
        scene::check_connect(document, &STEP_TYPES, from, to, input)
    }
}

impl Mod for GraphMod {
    fn namespace(&self) -> &str {
        "graph"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let mut catalog = Catalog::default();
        scene::add_scene_kinds(&mut catalog).map_err(RegistryError::Catalog)?;
        let fold = KindId::parse(FOLD).expect("a built-in kind id is valid");
        if let Some(kind) = catalog.kind(&fold) {
            register_kind(registrar, kind)?;
        }
        register_messages(registrar, &scene::TEXTS)?;
        register_messages(registrar, &TEXTS)?;
        register_messages(registrar, &vulcan_graph::eval::TEXTS)?;
        for command in commands() {
            registrar.command(command)?;
        }
        registrar.panel(PanelDef {
            id: PanelId::parse("graph.view").expect("a built-in panel id is valid"),
            label: "Graph".to_owned(),
            default_dock: DockSide::Center,
        })
    }
}

fn command(
    id: &str,
    label: &str,
    run: fn(&mut CommandContext<'_>, &ParamValues) -> Result<(), CommandError>,
) -> CommandDef {
    let id = CommandId::parse(id).expect("a built-in command id is valid");
    CommandDef::new(id, label, run)
}

fn commands() -> Vec<CommandDef> {
    let numbers = |id: &str, label: &str, min_len, max_len, help: &str| {
        let ty = ParamType::List {
            item: Box::new(ParamType::Number {
                unit: Unit::Dimensionless,
                min: f64::MIN,
                max: f64::MAX,
            }),
            min_len,
            max_len,
        };
        def(id, label, ty, None, help)
    };
    let steps = || links("steps", "Steps", "The steps.");
    vec![
        command("graph.connect", "Connect steps", connect)
            .with_params(schema(vec![
                link("from", "From", "The step whose result is used."),
                link("to", "To", "The step that takes it."),
                text("input", "Input", "The name of the input."),
            ]))
            .internal(),
        command("graph.move_nodes", "Move nodes", move_nodes)
            .with_params(schema(vec![
                links("nodes", "Nodes", "The nodes to move."),
                numbers("by", "By", 2, 2, "How far, across and down."),
                numbers(
                    "from",
                    "From",
                    0,
                    usize::MAX,
                    "Where each node starts, two numbers each.",
                ),
            ]))
            .internal(),
        command("graph.tidy", "Tidy", tidy).with_params(schema(vec![link(
            "model",
            "Model",
            "The model whose steps to lay out; empty for the scene.",
        )])),
        command("graph.fold", "Fold steps", fold)
            .with_params(schema(vec![
                steps(),
                text("name", "Name", "What the fold is called."),
            ]))
            .with_enabled_because(
                has_neighbours,
                QualifiedName::parse("graph.mark_steps").expect("a built-in message key is valid"),
            ),
        command("graph.unfold", "Unfold steps", unfold)
            .with_params(schema(vec![steps()]))
            .with_enabled_because(
                has_folded,
                QualifiedName::parse("graph.nothing_folded")
                    .expect("a built-in message key is valid"),
            ),
        command("graph.open_fold", "Open or close fold", open_fold)
            .with_params(schema(vec![
                def(
                    "fold",
                    "Fold",
                    ParamType::Ref {
                        kinds: vec![KindId::parse(FOLD).expect("a built-in kind id is valid")],
                        optional: false,
                    },
                    None,
                    "The fold.",
                ),
                def(
                    "open",
                    "Open",
                    ParamType::Bool,
                    None,
                    "Whether its steps are drawn.",
                ),
            ]))
            .internal(),
    ]
}

/// Draws a fold open or closed. It is not an edit.
fn open_fold(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let mut view = context.session().view_state().clone();
    if let Some(fold) = reference(params, "fold") {
        if params.get(&name("open")) == Some(&Value::Bool(true)) {
            view.open_folds.insert(fold);
        } else {
            view.open_folds.remove(&fold);
        }
    }
    context.set_view_state(view);
    Ok(())
}

/// The numbers of the list setting `id`.
fn numbers_of(params: &ParamValues, id: &str) -> Vec<f64> {
    match params.get(&name(id)) {
        Some(Value::List(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::Number { value, .. } => Some(*value),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn connect(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let step = |id: &str| {
        reference(params, id)
            .filter(|&step| kind_of(context, step).is_some_and(is_step_kind))
            .ok_or_else(|| refused("graph.steps_only"))
    };
    let (from, to) = (step("from")?, step("to")?);
    let input = vulcan_graph::ParamName::new(text_of(params, "input"))
        .map_err(|_| refused("graph.steps_only"))?;
    let editor = context.session().editor();
    GraphMod::check_connect(editor.document(), from, to, &input).map_err(CommandError::Failed)?;
    let document = editor.document();
    let model_kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
    let chains: Vec<(ObjectId, Vec<ObjectId>)> = document
        .objects_of_kind(&model_kind)
        .map(|model| (model.id(), scene::steps_of(document, model.id())))
        .collect();
    if input.as_str() == "input" {
        // The wired step and those that follow it all come to stand behind `from`. Support steps
        // may stand behind one another.
        let following = chains
            .iter()
            .filter_map(|(_, steps)| {
                let at = steps.iter().position(|&id| id == to)?;
                Some(&steps[at + 1..])
            })
            .flatten();
        for &step in std::iter::once(&to).chain(following) {
            let Some(object) = document.object(step) else {
                continue;
            };
            let kind = object.kind();
            if [SUPPORTS, EDIT_SUPPORTS].contains(&kind.to_string().as_str()) {
                continue;
            }
            scene::check_add_step(document, kind, Some(from)).map_err(CommandError::Failed)?;
        }
    }
    // A wire from the end of a model to a step no model uses carries the model on to that step.
    let used = chains.iter().any(|(_, steps)| steps.contains(&to));
    let extended: Vec<ObjectId> = chains
        .iter()
        .filter(|(_, steps)| !used && input.as_str() == "input" && steps.last() == Some(&from))
        .map(|&(model, _)| model)
        .collect();
    context.edit(|tx| {
        tx.set(to, &input, Value::Ref(Some(from)))?;
        for &model in &extended {
            tx.set(model, &name("last"), Value::Ref(Some(to)))?;
        }
        for (model, before) in &chains {
            let model = *model;
            if scene::steps_of(tx.document(), model).contains(&to) {
                // A step the wire brings in between two steps of one fold joins that fold.
                if !before.contains(&from) {
                    scene::fit_fold(tx, model, from)?;
                }
                scene::fit_fold(tx, model, to)?;
                scene::part_folds(tx, model)?;
            }
        }
        Ok(())
    })?;
    say_cut_off(context, &chains);
    Ok(())
}

/// Says how many of the steps in `before`, the chain of each model, its model no longer holds.
fn say_cut_off(context: &mut CommandContext<'_>, before: &[(ObjectId, Vec<ObjectId>)]) {
    for (model, steps) in before {
        let document = context.session().editor().document();
        let now = scene::steps_of(document, *model);
        let count = steps.iter().filter(|step| !now.contains(step)).count();
        if count == 0 {
            continue;
        }
        let title = match document
            .object(*model)
            .and_then(|model| model.value(&name("name")))
        {
            Some(Value::Text(title)) => title.clone(),
            _ => String::new(),
        };
        let message = Message::parse("graph.cut_off")
            .expect("a built-in message key is valid")
            .with_arg(name("model"), Value::Text(title))
            .with_arg(name("count"), Value::Int(count as i64));
        context.say(message);
    }
}

fn move_nodes(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let nodes = references(params, "nodes");
    let by = numbers_of(params, "by");
    let from = numbers_of(params, "from");
    if from.len() != 2 * nodes.len() {
        return Err(refused("graph.positions"));
    }
    context.edit(|tx| {
        for (&node, start) in nodes.iter().zip(from.as_chunks::<2>().0) {
            let place = start.iter().zip(&by).map(|(a, b)| Value::number(a + b));
            tx.set(node, &name("node"), Value::List(place.collect()))?;
        }
        Ok(())
    })
}

fn tidy(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let document = context.session().editor().document();
    let level: Vec<ObjectId> = match reference(params, "model") {
        Some(model) => scene::steps_of(document, model),
        None => document
            .objects()
            .filter(|object| [MODEL, GROUP].contains(&object.kind().to_string().as_str()))
            .map(|object| object.id())
            .collect(),
    };
    context.edit(|tx| {
        for node in level {
            tx.set(node, &name("node"), Value::List(Vec::new()))?;
        }
        Ok(())
    })
}

/// Whether a step an unfold with the settings `given` acts on is in a fold: one of those they
/// name, else the selected one.
fn has_folded(session: &Session, given: &ParamValues) -> bool {
    let folded = |&step: &ObjectId| fold_of(session, step).is_some();
    if given.contains_key(&name("steps")) {
        references(given, "steps").iter().any(folded)
    } else {
        session.selected_step().as_ref().is_some_and(folded)
    }
}

/// Whether two of the steps a fold with the settings `given` names follow one another in a chain.
fn has_neighbours(session: &Session, given: &ParamValues) -> bool {
    let steps = references(given, "steps");
    let document = session.editor().document();
    document.objects().any(|model| {
        scene::steps_of(document, model.id())
            .windows(2)
            .any(|pair| pair.iter().all(|step| steps.contains(step)))
    })
}

/// The fold `step` belongs to.
fn fold_of(session: &Session, step: ObjectId) -> Option<ObjectId> {
    let object = session.editor().document().object(step)?;
    match object.value(&name("fold"))? {
        Value::Ref(fold) => *fold,
        _ => None,
    }
}

fn fold(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let steps = references(params, "steps");
    let apart = || refused("graph.neighbours");
    let first = *steps.first().ok_or_else(apart)?;
    let model = model_of_step(context.session(), first)?;
    let chain = scene::steps_of(context.session().editor().document(), model);
    let mut places = steps
        .iter()
        .map(|&step| chain.iter().position(|&id| id == step).ok_or_else(apart))
        .collect::<Result<Vec<_>, _>>()?;
    places.sort_unstable();
    places.dedup();
    if places.windows(2).any(|pair| pair[1] != pair[0] + 1) {
        return Err(apart());
    }
    if steps
        .iter()
        .any(|&step| fold_of(context.session(), step).is_some())
    {
        return Err(refused("graph.folded"));
    }
    let kind = KindId::parse(FOLD).expect("a built-in kind id is valid");
    let title = Value::Text(text_of(params, "name").to_owned());
    context.edit(|tx| {
        let fold = tx.insert(&kind, ParamValues::from([(name("name"), title)]))?;
        for &step in steps {
            tx.set(step, &name("fold"), Value::Ref(Some(fold)))?;
        }
        Ok(())
    })
}

fn unfold(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let mut folds: Vec<ObjectId> = references(params, "steps")
        .iter()
        .filter_map(|&step| fold_of(context.session(), step))
        .collect();
    folds.sort_unstable();
    folds.dedup();
    context.edit(|tx| {
        for fold in folds {
            let members: Vec<ObjectId> = tx
                .document()
                .objects()
                .filter(|object| object.value(&name("fold")) == Some(&Value::Ref(Some(fold))))
                .map(|object| object.id())
                .collect();
            for step in members {
                tx.set(step, &name("fold"), Value::Ref(None))?;
            }
            tx.remove(fold)?;
        }
        Ok(())
    })
}
