// SPDX-License-Identifier: AGPL-3.0-only
//! What one level of the graph holds: its nodes, its wires and its open folds.

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec2;
use vulcan_cmd::Session;
use vulcan_graph::eval::StepState;
use vulcan_graph::scene::{self, GROUP, MODEL, PLACE, PLATE, SUPPORTS};
use vulcan_graph::{Document, Object, ObjectId, ParamName, ParamType, Value};

use super::{GraphText, param};
use crate::lists::{is_kind, kind_is, shared_hint};
use crate::{Icon, PanelContext, Text, labels};

/// The kind of the step that reads a file.
const IMPORT: &str = "step.import";

mod glyph {
    //! The icons of the nodes, from the bundled icon font.

    use crate::Icon;

    pub(super) const FILE: Icon = Icon('\u{f15b}');
    pub(super) const LAYERS: Icon = Icon('\u{f5fd}');
    pub(super) const GROUP: Icon = Icon('\u{f247}');
    pub(super) const PLATE: Icon = Icon('\u{f0c8}');
    pub(super) const TILT_AND_SIZE: Icon = Icon('\u{f424}');
    pub(super) const SUPPORTS: Icon = Icon('\u{f1bb}');
    pub(super) const EDIT_SUPPORTS: Icon = Icon('\u{f304}');
    pub(super) const HOLLOW: Icon = Icon('\u{f70b}');
    pub(super) const HOLES: Icon = Icon('\u{f192}');
    pub(super) const FILL: Icon = Icon('\u{f576}');
    pub(super) const BOOLEAN: Icon = Icon('\u{f61f}');
    pub(super) const CUT: Icon = Icon('\u{f0c4}');
    pub(super) const OTHER_PIECE: Icon = Icon('\u{f12e}');
    pub(super) const REPAIR: Icon = Icon('\u{f0ad}');
    pub(super) const SKIN: Icon = Icon('\u{f1fc}');
    pub(super) const UNKNOWN: Icon = Icon('\u{f059}');
}

/// The icon of the step `id` in the chain `chain` of its model. A Place step that supports follow
/// sets how the model leans and how large it is, so it differs from the one that only places it.
pub(super) fn step_icon(document: &Document, chain: &[ObjectId], id: ObjectId) -> Icon {
    let kind_of = |id: ObjectId| document.object(id).map(|step| step.kind().to_string());
    let supports_follow = || {
        chain
            .iter()
            .skip_while(|&&step| step != id)
            .any(|&step| kind_of(step).as_deref() == Some(SUPPORTS))
    };
    match kind_of(id).as_deref() {
        Some(IMPORT) => glyph::FILE,
        Some(PLACE) if supports_follow() => glyph::TILT_AND_SIZE,
        Some(PLACE) => Icon::UP_DOWN_LEFT_RIGHT,
        Some(SUPPORTS) => glyph::SUPPORTS,
        Some(scene::EDIT_SUPPORTS) => glyph::EDIT_SUPPORTS,
        Some(scene::HOLLOW) => glyph::HOLLOW,
        Some(scene::HOLES) => glyph::HOLES,
        Some(scene::FILL) => glyph::FILL,
        Some(scene::BOOLEAN) => glyph::BOOLEAN,
        Some(scene::CUT) => glyph::CUT,
        Some(scene::OTHER_PIECE) => glyph::OTHER_PIECE,
        Some(scene::REPAIR) => glyph::REPAIR,
        Some(scene::SKIN) => glyph::SKIN,
        Some(scene::SLICE) => glyph::LAYERS,
        _ => glyph::UNKNOWN,
    }
}

/// What a node stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    Model,
    Group,
    Step,
    /// A run of folded steps.
    Fold,
    /// The build plate in the scene.
    Plate,
    /// The Slice step of a plate.
    Slice,
    /// A model on the plate whose level is shown.
    OnPlate,
}

/// How a node stands, besides ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Status {
    Ready,
    Running,
    Failed,
    Waiting,
    Off,
}

/// One node.
pub(super) struct Node {
    /// The record the node is drawn for; for folded steps, the first of them.
    pub(super) id: ObjectId,
    pub(super) shape: Shape,
    /// The records the node stands for: one, or the folded steps in order.
    pub(super) members: Vec<ObjectId>,
    /// The fold of a folded node, or of a step in an open fold.
    pub(super) fold: Option<ObjectId>,
    pub(super) name: String,
    /// The line under the name.
    pub(super) facts: String,
    /// What the hover text adds.
    pub(super) notes: Vec<String>,
    /// Whether one of the notes asks for attention.
    pub(super) warned: bool,
    pub(super) status: Status,
    /// The left switch: on for a step, visible for a model or group.
    pub(super) on: Option<bool>,
    /// Whether the left switch is fixed.
    pub(super) import: bool,
    pub(super) shown: bool,
    /// Whether its result is drawn faintly beside the shown one.
    pub(super) template: bool,
    pub(super) icon: Icon,
    pub(super) frozen: bool,
    /// Whether the model shares its steps with copies.
    pub(super) shared: bool,
    /// The colour as `#rrggbb`, or empty.
    pub(super) colour: String,
    /// The settings that take another step's result.
    pub(super) inputs: Vec<ParamName>,
    /// Whether another node can take this one's result, or move with it.
    pub(super) output: bool,
    /// Where a person put the node, in graph units.
    pub(super) fixed: Option<DVec2>,
}

/// One wire, from the node above to the node below.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Wire {
    /// The nodes the wire is drawn between.
    pub(super) from_node: ObjectId,
    pub(super) to_node: ObjectId,
    /// The records it links.
    pub(super) from: ObjectId,
    pub(super) to: ObjectId,
    /// The input of a step it ends at; `None` between models and groups.
    pub(super) input: Option<ParamName>,
}

/// A fold drawn open around its steps.
pub(super) struct Frame {
    pub(super) fold: ObjectId,
    pub(super) name: String,
    pub(super) colour: String,
    pub(super) members: Vec<ObjectId>,
}

#[derive(Default)]
pub(super) struct Level {
    pub(super) nodes: Vec<Node>,
    pub(super) wires: Vec<Wire>,
    pub(super) frames: Vec<Frame>,
}

impl Level {
    pub(super) fn node(&self, id: ObjectId) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }
}

/// The level of the steps of `model`, which may be a plate, or of the scene.
pub(super) fn build(
    cx: &PanelContext<'_>,
    model: Option<ObjectId>,
    open_folds: &BTreeSet<ObjectId>,
    closed_groups: &BTreeSet<ObjectId>,
) -> Level {
    match model {
        Some(plate) if is_kind(document(cx), plate, PLATE) => plate_level(cx, plate),
        Some(model) => steps(cx, model, open_folds),
        None => scene_level(cx, closed_groups),
    }
}

fn document<'a>(cx: &PanelContext<'a>) -> &'a Document {
    cx.session().editor().document()
}

fn text(object: &Object, name: &str) -> String {
    match object.value(&param(name)) {
        Some(Value::Text(text)) => text.clone(),
        _ => String::new(),
    }
}

fn reference(object: &Object, name: &str) -> Option<ObjectId> {
    match object.value(&param(name)) {
        Some(Value::Ref(target)) => *target,
        _ => None,
    }
}

/// Where a person put the node of `object`.
pub(super) fn stored_position(object: &Object) -> Option<DVec2> {
    match object.value(&param("node")) {
        Some(Value::List(items)) => match items.as_slice() {
            [
                Value::Number { value: x, .. },
                Value::Number { value: y, .. },
            ] => Some(DVec2::new(*x, *y)),
            _ => None,
        },
        _ => None,
    }
}

/// What the person calls the record: its name or label, else the name of its kind.
pub(crate) fn name_of(session: &Session, id: ObjectId) -> String {
    let Some(object) = session.editor().document().object(id) else {
        return String::new();
    };
    let own = ["name", "label"]
        .into_iter()
        .map(|setting| text(object, setting))
        .find(|name| !name.is_empty());
    own.unwrap_or_else(|| {
        let kind = session.editor().catalog().kind(object.kind());
        kind.map_or_else(|| object.kind().to_string(), |kind| kind.label.clone())
    })
}

fn is_step(object: &Object) -> bool {
    object.kind().to_string().starts_with("step.")
}

/// The inputs of a step with the step each takes from.
fn inputs(cx: &PanelContext<'_>, object: &Object) -> Vec<(ParamName, Option<ObjectId>)> {
    let Some(kind) = cx.session().editor().catalog().kind(object.kind()) else {
        return Vec::new();
    };
    kind.params
        .defs()
        .iter()
        .filter(|def| matches!(def.ty, ParamType::Ref { .. }) && def.name.as_str() != "fold")
        .map(|def| {
            let from = reference(object, def.name.as_str());
            (def.name.clone(), from)
        })
        .collect()
}

/// The steps drawn for `model`: its own, those that feed them, and those no model uses, so that
/// no step is out of reach.
fn steps_drawn(cx: &PanelContext<'_>, model: ObjectId) -> Vec<ObjectId> {
    let document = document(cx);
    let feeding = |roots: Vec<ObjectId>| {
        let mut waiting = roots;
        let mut seen = BTreeSet::new();
        while let Some(id) = waiting.pop() {
            if seen.insert(id)
                && let Some(object) = document.object(id)
            {
                waiting.extend(inputs(cx, object).into_iter().filter_map(|(_, from)| from));
            }
        }
        seen
    };
    let used = feeding(
        document
            .objects()
            .filter_map(|object| reference(object, "last"))
            .collect(),
    );
    let chain = scene::steps_of(document, model);
    let mut drawn = chain.clone();
    let mut others = feeding(chain);
    others.extend(
        document
            .objects()
            .filter(|object| is_step(object) && !used.contains(&object.id()))
            .map(Object::id),
    );
    others.retain(|id| !drawn.contains(id));
    drawn.extend(others);
    drawn
}

fn steps(cx: &PanelContext<'_>, model: ObjectId, open_folds: &BTreeSet<ObjectId>) -> Level {
    let document = document(cx);
    let chain = scene::steps_of(document, model);
    let drawn = steps_drawn(cx, model);
    let shown = cx.session().shown().get(&model).copied();
    let fold_of = |id: ObjectId| document.object(id).and_then(|o| reference(o, "fold"));

    // Neighbouring steps of one fold form a run. A step that also takes from outside the run
    // starts a new one, so that folding a run can never close a loop of wires.
    let mut runs: Vec<(Option<ObjectId>, Vec<ObjectId>)> = Vec::new();
    for &id in &drawn {
        let Some(object) = document.object(id) else {
            continue;
        };
        let fold = fold_of(id);
        let joins = runs.last().is_some_and(|(last, members)| {
            fold.is_some()
                && *last == fold
                && inputs(cx, object)
                    .iter()
                    .all(|(_, from)| from.is_none_or(|from| members.contains(&from)))
        });
        match runs.last_mut() {
            Some((_, members)) if joins => members.push(id),
            _ => runs.push((fold, vec![id])),
        }
    }

    let mut level = Level::default();
    let mut node_of: BTreeMap<ObjectId, ObjectId> = BTreeMap::new();
    for (fold, members) in runs {
        let closed = fold.filter(|fold| !open_folds.contains(fold));
        if let Some(fold) = fold.filter(|fold| open_folds.contains(fold))
            && let Some(object) = document.object(fold)
        {
            level.frames.push(Frame {
                fold,
                name: text(object, "name"),
                colour: text(object, "colour"),
                members: members.clone(),
            });
        }
        let parts: Vec<Node> = members
            .iter()
            .filter_map(|&id| step_node(cx, model, id, &chain, shown))
            .collect();
        if let Some(fold) = closed {
            for &id in &members {
                node_of.insert(id, members[0]);
            }
            level.nodes.extend(folded(cx, fold, members, parts));
        } else {
            for &id in &members {
                node_of.insert(id, id);
            }
            level.nodes.extend(parts);
        }
    }
    for &to in &drawn {
        let Some(object) = document.object(to) else {
            continue;
        };
        for (input, from) in inputs(cx, object) {
            let Some(from) = from else {
                continue;
            };
            if let (Some(&from_node), Some(&to_node)) = (node_of.get(&from), node_of.get(&to))
                && from_node != to_node
            {
                level.wires.push(Wire {
                    from_node,
                    to_node,
                    from,
                    to,
                    input: Some(input),
                });
            }
        }
    }
    level
}

fn step_node(
    cx: &PanelContext<'_>,
    model: ObjectId,
    id: ObjectId,
    chain: &[ObjectId],
    shown: Option<ObjectId>,
) -> Option<Node> {
    let object = document(cx).object(id)?;
    let strings = cx.strings();
    let import = object.kind().to_string() == IMPORT;
    let on = object.value(&param("on")) != Some(&Value::Bool(false));
    let frozen = object.value(&param("frozen")) == Some(&Value::Bool(true));
    let mut facts = String::new();
    let mut notes = Vec::new();
    let mut warned = false;
    let mut status = if on { Status::Ready } else { Status::Off };
    if chain.contains(&id) {
        let info = cx.evaluator().state(model, id);
        facts = info.facts;
        if object.kind().to_string() == PLACE {
            facts = labels::placement_text(strings, object);
        }
        notes.extend(info.warnings.iter().map(|warning| strings.message(warning)));
        warned = !info.warnings.is_empty() || info.kept_is_old;
        if info.kept_is_old {
            notes.push(strings.text(GraphText::KeptOld).to_owned());
        }
        match info.state {
            StepState::Ready => {}
            StepState::Running { .. } => status = Status::Running,
            StepState::WaitingFor(earlier) => {
                status = Status::Waiting;
                facts = match chain.iter().position(|&step| step == earlier) {
                    Some(index) => {
                        let number = (index + 1).to_string();
                        strings.format(Text::WaitingForStep, &[("step", &number)])
                    }
                    None => strings.text(GraphText::WaitingUnnumbered).to_owned(),
                };
            }
            StepState::Failed(why) => {
                status = Status::Failed;
                facts = strings.message(&why);
            }
            StepState::Off => status = Status::Off,
            StepState::Unknown => {
                status = Status::Failed;
                facts = strings.text(GraphText::Unknown).to_owned();
            }
        }
    }
    if status == Status::Off {
        facts = strings.text(GraphText::Off).to_owned();
    }
    let file = text(object, "file_name");
    if status == Status::Ready && !file.is_empty() {
        facts = match facts.is_empty() {
            true => file,
            false => format!("{file}, {facts}"),
        };
    }
    if frozen {
        notes.push(strings.text(GraphText::Frozen).to_owned());
    }
    notes.extend(labels::step_hint(document(cx), strings, id).map(str::to_owned));
    let inputs: Vec<ParamName> = inputs(cx, object)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    Some(Node {
        id,
        shape: Shape::Step,
        members: vec![id],
        fold: reference(object, "fold"),
        name: labels::step_name(document(cx), cx.session().editor().catalog(), strings, id),
        facts,
        notes,
        warned,
        status,
        on: Some(on),
        import,
        shown: shown == Some(id),
        template: cx.session().view_state().templates.contains(&id),
        icon: step_icon(document(cx), chain, id),
        frozen,
        shared: false,
        colour: text(object, "colour"),
        inputs,
        output: true,
        fixed: stored_position(object),
    })
}

/// The one node of the folded steps `parts`.
fn folded(
    cx: &PanelContext<'_>,
    fold: ObjectId,
    members: Vec<ObjectId>,
    parts: Vec<Node>,
) -> Option<Node> {
    let object = document(cx).object(fold)?;
    let first = parts.first()?;
    let count = members.len().to_string();
    let worst = [Status::Failed, Status::Running, Status::Waiting]
        .into_iter()
        .find_map(|status| parts.iter().find(|part| part.status == status));
    Some(Node {
        id: first.id,
        shape: Shape::Fold,
        fold: Some(fold),
        name: name_of(cx.session(), fold),
        facts: match worst {
            Some(part) => part.facts.clone(),
            None if members.len() == 1 => cx.strings().text(GraphText::OneFolded).to_owned(),
            None => cx
                .strings()
                .format(GraphText::FoldedSteps, &[("count", &count)]),
        },
        notes: parts.iter().map(|part| part.name.clone()).collect(),
        warned: parts.iter().any(|part| part.warned),
        status: worst.map_or(Status::Ready, |part| part.status.clone()),
        on: None,
        import: false,
        shown: parts.iter().any(|part| part.shown),
        template: parts.iter().any(|part| part.template),
        icon: glyph::LAYERS,
        frozen: parts.iter().any(|part| part.frozen),
        shared: false,
        colour: text(object, "colour"),
        inputs: first.inputs.clone(),
        output: true,
        fixed: first.fixed,
        members,
    })
}

fn scene_level(cx: &PanelContext<'_>, closed_groups: &BTreeSet<ObjectId>) -> Level {
    let document = document(cx);
    let parent = |id: ObjectId| document.object(id).and_then(|o| reference(o, "parent"));
    let hidden = |id: ObjectId| {
        std::iter::successors(parent(id), |&above| parent(above))
            .any(|above| closed_groups.contains(&above))
    };
    let mut level = Level::default();
    for object in document.objects() {
        let kind = object.kind().to_string();
        let shape = match kind.as_str() {
            MODEL => Shape::Model,
            GROUP => Shape::Group,
            _ => continue,
        };
        let id = object.id();
        if hidden(id) {
            continue;
        }
        level.nodes.push(scene_node(cx, object, shape));
        if let Some(from) = parent(id) {
            level.wires.push(Wire {
                from_node: from,
                to_node: id,
                from,
                to: id,
                input: None,
            });
        }
    }
    // An empty scene says how to start instead of showing its plate alone.
    if !level.nodes.is_empty() {
        let plates = document
            .objects()
            .filter(|object| kind_is(object, PLATE))
            .map(|plate| plate_node(cx, plate));
        level.nodes.extend(plates);
    }
    level
}

/// The node of a model or group.
fn scene_node(cx: &PanelContext<'_>, object: &Object, shape: Shape) -> Node {
    let id = object.id();
    let hint = match shape {
        Shape::Group => None,
        _ => shared_hint(cx.strings(), document(cx), id),
    };
    let mut node = Node {
        id,
        shape,
        members: vec![id],
        fold: None,
        name: name_of(cx.session(), id),
        facts: String::new(),
        shared: hint.is_some(),
        notes: hint.into_iter().collect(),
        warned: false,
        status: Status::Ready,
        on: Some(object.value(&param("visible")) != Some(&Value::Bool(false))),
        import: false,
        shown: cx.session().shown().contains_key(&id),
        template: false,
        icon: match shape {
            Shape::Group => glyph::GROUP,
            _ => Icon::CUBE,
        },
        frozen: false,
        colour: text(object, "colour"),
        inputs: vec![param("parent")],
        output: true,
        fixed: stored_position(object),
    };
    if shape == Shape::Group {
        group_facts(cx, &mut node);
    } else {
        model_facts(cx, &mut node);
    }
    node
}

/// The models that stand on `plate`.
fn models_on(document: &Document, plate: ObjectId) -> impl Iterator<Item = &Object> {
    document
        .objects()
        .filter(move |object| kind_is(object, MODEL) && reference(object, "plate") == Some(plate))
}

/// The node of a plate in the scene. Its member is its Slice step.
fn plate_node(cx: &PanelContext<'_>, plate: &Object) -> Node {
    let id = plate.id();
    let count = models_on(document(cx), id).count();
    Node {
        id,
        shape: Shape::Plate,
        members: scene::steps_of(document(cx), id),
        fold: None,
        name: name_of(cx.session(), id),
        facts: items_text(cx, count),
        notes: Vec::new(),
        warned: false,
        status: Status::Ready,
        on: None,
        import: false,
        shown: false,
        template: false,
        icon: glyph::PLATE,
        frozen: false,
        shared: false,
        colour: String::new(),
        inputs: Vec::new(),
        output: false,
        fixed: None,
    }
}

/// The level of a plate: its models leading into its Slice step.
fn plate_level(cx: &PanelContext<'_>, plate: ObjectId) -> Level {
    let document = document(cx);
    let mut level = Level::default();
    let input = param("input");
    for step in scene::steps_of(document, plate) {
        // The Slice step runs when a person asks, so it has no state of its own to show here.
        let Some(mut node) = step_node(cx, plate, step, &[], None) else {
            continue;
        };
        node.shape = Shape::Slice;
        node.on = None;
        node.inputs = vec![input.clone()];
        level.nodes.push(node);
    }
    let Some(slice) = level.nodes.first().map(|node| node.id) else {
        return level;
    };
    for object in models_on(document, plate) {
        let Some(last) = reference(object, "last") else {
            continue;
        };
        // A wire from or to this node is one from or to the model's result.
        let mut node = scene_node(cx, object, Shape::OnPlate);
        node.members = vec![last];
        node.shown = false;
        node.inputs = Vec::new();
        node.fixed = None;
        level.wires.push(Wire {
            from_node: node.id,
            to_node: slice,
            from: last,
            to: slice,
            input: Some(input.clone()),
        });
        level.nodes.push(node);
    }
    level
}

fn items_text(cx: &PanelContext<'_>, count: usize) -> String {
    let strings = cx.strings();
    match count {
        1 => strings.text(GraphText::OneInside).to_owned(),
        _ => strings.format(GraphText::Inside, &[("count", &count.to_string())]),
    }
}

fn group_facts(cx: &PanelContext<'_>, node: &mut Node) {
    let count = scene::members(document(cx), Some(node.id)).len();
    node.facts = match count {
        0 => cx.strings().text(Text::DragModels).to_owned(),
        _ => items_text(cx, count),
    };
}

/// The number of steps of a model, or what is wrong with the first of them that is not ready.
fn model_facts(cx: &PanelContext<'_>, node: &mut Node) {
    let strings = cx.strings();
    let chain = scene::steps_of(document(cx), node.id);
    node.facts = match chain.len() {
        1 => strings.text(GraphText::OneStep).to_owned(),
        count => strings.format(GraphText::Steps, &[("count", &count.to_string())]),
    };
    for (index, &step) in chain.iter().enumerate() {
        match cx.evaluator().state(node.id, step).state {
            StepState::Failed(why) => {
                let number = (index + 1).to_string();
                let reason = strings.message(&why);
                let args = [("number", number.as_str()), ("reason", reason.as_str())];
                node.facts = strings.format(GraphText::StepFailed, &args);
                node.status = Status::Failed;
                return;
            }
            StepState::Running { .. } => {
                node.status = Status::Running;
                return;
            }
            _ => {}
        }
    }
}
