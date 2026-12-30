// SPDX-License-Identifier: AGPL-3.0-only
//! The problems found in the models and the saved profiles, each with what helps.

use std::ops::Range;

use glam::DVec3;
use vulcan_graph::{
    Message, Object, ObjectId, ParamName, ParamValues, QualifiedName, Value, built_in_name as name,
};
use vulcan_profile::Library;

use crate::command::plain;
use crate::profiles::command_id;
use crate::steps::register_messages;
use crate::{Fix, FixAct, Mod, Problem, Registrar, RegistryError};

#[cfg(test)]
mod tests;

const OPEN_EDGE: &str = "problem.open_edge";
const OPEN_EDGES: &str = "problem.open_edges";
const LEFT: &str = "problem.left";
const RIGHT: &str = "problem.right";
const FRONT: &str = "problem.front";
const BACK: &str = "problem.back";
const TOP: &str = "problem.top";
const BELOW: &str = "problem.below";
const BESIDE: &str = "problem.beside";
const WRONG_WAY: &str = "problem.wrong_way";
const OTHER_MACHINE: &str = "problem.other_machine";
const COPY_HERE: &str = "problem.copy_here";
const GAP: &str = "problem.gap";
const GAPS: &str = "problem.gaps";
const PEEL: &str = "problem.peel";
const GO_TO: &str = "problem.go_to";
const LOST_SUPPORT: &str = "problem.lost_support";
const LOST_SUPPORTS: &str = "problem.lost_supports";
const REMOVE: &str = "problem.remove";
const LOOSE_SPOT: &str = "problem.loose_spot";
const LOOSE_SPOTS: &str = "problem.loose_spots";
const CUP: &str = "problem.cup";
const UNCHECKED: &str = "problem.unchecked";
const REPAIR: &str = "problem.repair";
const REBUILD: &str = "problem.rebuild";
const TRAPPED: &str = "problem.trapped";
const THIN_TIP: &str = "problem.thin_tip";
const ADD_HOLE: &str = "problem.add_hole";
const HOLE_MOVED: &str = "problem.hole_moved";
const STROKE_MOVED: &str = "problem.stroke_moved";
const FILL_MOVED: &str = "problem.fill_moved";
const HOLE_LOST: &str = "problem.hole_lost";
const STROKE_LOST: &str = "problem.stroke_lost";
const STROKE_PARTLY: &str = "problem.stroke_partly";
const FILL_LOST: &str = "problem.fill_lost";
const ATTACHMENT_MOVED: &str = "problem.attachment_moved";
const ATTACHMENT_LOST: &str = "problem.attachment_lost";
const CONFIRM: &str = "problem.confirm";
const REPLACE: &str = "problem.replace";
pub(crate) const ARRANGE: &str = "problem.arrange";
const DROP: &str = "problem.drop";
const SHOW: &str = "problem.show";

const TEXTS: [(&str, &str); 42] = [
    (HOLE_MOVED, "Hole {number} moved by {distance} mm."),
    (STROKE_MOVED, "Stroke {number} moved by {distance} mm."),
    (FILL_MOVED, "Fill {number} moved by {distance} mm."),
    (HOLE_LOST, "Hole {number} has lost its place."),
    (STROKE_LOST, "Stroke {number} has lost its place."),
    (STROKE_PARTLY, "Part of stroke {number} is gone."),
    (FILL_LOST, "Fill {number} has lost its place."),
    (
        ATTACHMENT_MOVED,
        "The attachment of {name} moved by {distance} mm.",
    ),
    (
        ATTACHMENT_LOST,
        "The attachment of {name} has lost its place.",
    ),
    (CONFIRM, "Confirm"),
    (REPLACE, "Re-place"),
    (TRAPPED, "Resin stays inside: {amount} has no way out."),
    (ADD_HOLE, "Add a hole"),
    (
        THIN_TIP,
        "Support type {name}: the smallest tip that prints here is {tip} mm.",
    ),
    (REBUILD, "Rebuild"),
    (OPEN_EDGE, "{name} is not closed: 1 open edge."),
    (OPEN_EDGES, "{name} is not closed: {count} open edges."),
    (LEFT, "{name} sticks out {distance} mm on the left."),
    (RIGHT, "{name} sticks out {distance} mm on the right."),
    (FRONT, "{name} sticks out {distance} mm at the front."),
    (BACK, "{name} sticks out {distance} mm at the back."),
    (TOP, "{name} sticks out {distance} mm at the top."),
    (BELOW, "{name} sticks out {distance} mm below the plate."),
    (BESIDE, "{name} is beside the plate."),
    (WRONG_WAY, "{name} has a surface that faces the wrong way."),
    (OTHER_MACHINE, "{resin} is made for {machine}."),
    (COPY_HERE, "Copy to this machine"),
    (GAP, "{name}: 1 gap closed, layers {first}-{last}."),
    (GAPS, "{name}: {count} gaps closed, layers {first}-{last}."),
    (
        PEEL,
        "Layer {layer} pulls with about {force} N, over the limit of {limit} N. Not calibrated for your printer.",
    ),
    (LOOSE_SPOT, "{name}: 1 spot has nothing under it."),
    (
        UNCHECKED,
        "{name}: its layers could not be checked for islands and cups.",
    ),
    (
        LOOSE_SPOTS,
        "{name}: {count} spots have nothing under them.",
    ),
    (
        CUP,
        "{name}: a hollow closed at layer {layer} pulls with about {force} N. Not calibrated for your printer.",
    ),
    (GO_TO, "Go to"),
    (LOST_SUPPORT, "{name}: 1 support lost its place."),
    (LOST_SUPPORTS, "{name}: {count} supports lost their place."),
    (REMOVE, "Remove"),
    (REPAIR, "Repair"),
    (ARRANGE, "Arrange"),
    (DROP, "Drop to plate"),
    (SHOW, "Show them"),
];

/// A side of the build volume, seen from the front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Front,
    Back,
    Top,
}

/// How a model stands where it cannot be printed, with distances in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Stray {
    /// Wholly beside the plate.
    Beside,
    /// Reaching below the plate.
    Below(f64),
    /// Reaching over a side of the build volume.
    Past(Side, f64),
}

/// The name of `model` as a person is told it.
pub(crate) fn title(model: &Object) -> String {
    match model.value(&name("name")) {
        Some(Value::Text(text)) if !text.is_empty() => text.clone(),
        _ => "A model".to_owned(),
    }
}

/// The message with the key `key`.
pub(crate) fn message(key: &str) -> Message {
    Message::new(QualifiedName::parse(key).expect("a built-in message key is valid"))
}

/// The message `key` that names `name_of`.
pub(crate) fn named(key: &str, name_of: &str) -> Message {
    message(key).with_arg(name("name"), Value::Text(name_of.to_owned()))
}

/// The button `label` that does `act`.
pub(crate) fn button(label: &str, act: FixAct) -> Fix {
    Fix {
        label: message(label),
        act,
    }
}

/// The button `label` that runs `command` with `params`.
fn run(label: &str, command: &str, params: ParamValues) -> Fix {
    let command = command_id(command);
    button(label, FixAct::Run { command, params })
}

/// The button `label` that runs `command` on the plate.
pub(crate) fn run_on(label: &str, command: &str, plate: ObjectId) -> Fix {
    let params = ParamValues::from([(name("plate"), Value::Ref(Some(plate)))]);
    run(label, command, params)
}

/// The problem of the model `model` of `plate` that stands as `stray` says.
pub(crate) fn strayed(plate: ObjectId, model: ObjectId, name_of: &str, stray: Stray) -> Problem {
    let arrange = || run_on(ARRANGE, "plate.arrange", plate);
    let (key, distance, fix) = match stray {
        Stray::Beside => (BESIDE, None, arrange()),
        Stray::Below(distance) => {
            let params = ParamValues::from([(name("objects"), Value::RefList(vec![model]))]);
            (BELOW, Some(distance), run(DROP, "object.drop", params))
        }
        Stray::Past(side, distance) => {
            let key = match side {
                Side::Left => LEFT,
                Side::Right => RIGHT,
                Side::Front => FRONT,
                Side::Back => BACK,
                Side::Top => TOP,
            };
            (key, Some(distance), arrange())
        }
    };
    let mut text = named(key, name_of);
    if let Some(distance) = distance {
        // Three places keep a very small distance from reading as none.
        let places = if distance < 0.05 { 3 } else { 1 };
        let distance = Value::Text(format!("{distance:.places$}"));
        text = text.with_arg(name("distance"), distance);
    }
    Problem {
        text,
        model: Some(model),
        step: None,
        fixes: vec![fix],
    }
}

/// The settings of a `step.add` that adds a repair step to `model`.
fn a_repair(model: ObjectId) -> ParamValues {
    ParamValues::from([
        (name("model"), Value::Ref(Some(model))),
        (name("kind"), Value::Text("step.repair".to_owned())),
    ])
}

/// The button that adds a repair step to `model`.
fn repair(model: ObjectId) -> Fix {
    run(REPAIR, "step.add", a_repair(model))
}

/// The button that adds a repair step to `model` after its step `after`.
pub(crate) fn repair_before(model: ObjectId, after: ObjectId) -> Fix {
    let mut params = a_repair(model);
    params.insert(name("after"), Value::Ref(Some(after)));
    run(REPAIR, "step.add", params)
}

/// The button that has the Repair step `step` draw the surface anew.
pub(crate) fn rebuild(step: ObjectId) -> Fix {
    let params = ParamValues::from([
        (name("step"), Value::Ref(Some(step))),
        (name("name"), Value::Text("rebuild".to_owned())),
        (name("value"), Value::Bool(true)),
    ]);
    run(REBUILD, "step.set", params)
}

/// Whether `why`, the reason of a failed step, is that the mesh of its own model is not closed.
pub(crate) fn is_not_closed(why: &Message) -> bool {
    let key = why.key().to_string();
    // The message about the model that a step cuts with says nothing about this mesh.
    key.starts_with("ops.still_open")
        || (key.ends_with("_not_closed") && key != "ops.cutter_not_closed")
}

/// The problem of a model with resin shut in at `at`, in world millimetres, which holds
/// `volume_mm3` cubic millimetres; `drill` offers to add a drain hole.
pub(crate) fn trapped(model: ObjectId, volume_mm3: f64, at: DVec3, drill: bool) -> Problem {
    let amount = if volume_mm3 < 100.0 {
        format!("{volume_mm3:.0} mm3")
    } else {
        format!("{:.1} ml", volume_mm3 / 1000.0)
    };
    let add_hole = || {
        let tool = Value::Choice("drain_hole".to_owned());
        let params = ParamValues::from([(name("tool"), tool)]);
        run(ADD_HOLE, "view.tool", params)
    };
    Problem {
        text: message(TRAPPED).with_arg(name("amount"), Value::Text(amount)),
        model: Some(model),
        step: None,
        fixes: [go_to(at)]
            .into_iter()
            .chain(drill.then(add_hole))
            .collect(),
    }
}

/// The problem of the support type `type_name`, used on `model`, whose tip is thinner than the
/// smallest that the printer makes, `smallest_mm` millimetres.
pub(crate) fn thin_tip(model: ObjectId, type_name: &str, smallest_mm: f64) -> Problem {
    let smallest = Value::Text(format!("{smallest_mm:.2}"));
    Problem {
        text: named(THIN_TIP, type_name).with_arg(name("tip"), smallest),
        model: Some(model),
        step: None,
        fixes: Vec::new(),
    }
}

/// The problem of a model whose mesh has `edges` open edges.
pub(crate) fn not_closed(model: ObjectId, name_of: &str, edges: usize) -> Problem {
    let key = if edges == 1 { OPEN_EDGE } else { OPEN_EDGES };
    Problem {
        text: named(key, name_of).with_arg(name("count"), Value::Int(edges as i64)),
        model: Some(model),
        step: None,
        fixes: vec![repair(model)],
    }
}

/// The problem of a model whose mesh has a surface that faces the wrong way.
pub(crate) fn wrong_way(model: ObjectId, name_of: &str) -> Problem {
    Problem {
        text: named(WRONG_WAY, name_of),
        model: Some(model),
        step: None,
        fixes: vec![repair(model)],
    }
}

/// The problem of `plate`, whose resin `resin` is made for the machine `own` and not for its
/// machine `used`. The fix saves the copy `copy` for that machine and picks it.
pub(crate) fn other_machine(
    plate: ObjectId,
    resin: &str,
    own: &str,
    used: &str,
    copy: String,
) -> Problem {
    let text = |value: &str| Value::Text(value.to_owned());
    let params = ParamValues::from([
        (name("kind"), Value::Choice("resin".to_owned())),
        (name("name"), text(resin)),
        (name("to"), Value::Text(copy)),
        (name("machine"), text(used)),
        (name("plate"), Value::Ref(Some(plate))),
    ]);
    Problem {
        text: message(OTHER_MACHINE)
            .with_arg(name("resin"), text(resin))
            .with_arg(name("machine"), text(own)),
        model: None,
        step: None,
        fixes: vec![run(COPY_HERE, "profile.copy_to", params)],
    }
}

/// The problem of the gaps that slicing closed in a model: at most `count` in one layer, in the
/// layers `layers`, counted from 0.
pub(crate) fn gaps_closed(
    model: ObjectId,
    name_of: &str,
    count: usize,
    layers: Range<u32>,
) -> Problem {
    let key = if count == 1 { GAP } else { GAPS };
    // Layers are counted from 1 for a person.
    let text = named(key, name_of)
        .with_arg(name("count"), Value::Int(count as i64))
        .with_arg(name("first"), Value::Int(i64::from(layers.start) + 1))
        .with_arg(name("last"), Value::Int(i64::from(layers.end)));
    Problem {
        text,
        model: Some(model),
        step: None,
        fixes: vec![
            button(GO_TO, FixAct::ShowLayer(layers.start)),
            repair(model),
        ],
    }
}

/// The problem of the layers of a slice that pull harder than the limit of `limit_n` newtons, of
/// which layer `layer`, counted from 0, pulls hardest, with `force_n` newtons.
pub(crate) fn peels_hard(layer: u32, force_n: f64, limit_n: f64) -> Problem {
    // Layers are counted from 1 for a person.
    let text = message(PEEL)
        .with_arg(name("layer"), Value::Int(i64::from(layer) + 1))
        .with_arg(name("force"), Value::Text(format!("{force_n:.0}")))
        .with_arg(name("limit"), Value::Text(limit_n.to_string()));
    Problem {
        text,
        model: None,
        step: None,
        fixes: vec![button(GO_TO, FixAct::ShowLayer(layer))],
    }
}

/// An item of a step that names places on the surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Placed {
    Hole,
    Stroke,
    Fill,
}

impl Placed {
    /// The item of the kind `kind`, if its places are reported by it.
    pub(crate) fn of(kind: &str) -> Option<Placed> {
        match kind {
            "hole" => Some(Placed::Hole),
            "stroke" => Some(Placed::Stroke),
            "fill" => Some(Placed::Fill),
            _ => None,
        }
    }

    /// The tool that places it anew.
    fn tool(self) -> &'static str {
        match self {
            Placed::Hole => "drain_hole",
            Placed::Stroke | Placed::Fill => "paint",
        }
    }
}

/// One item of a list of a step, by its number.
#[derive(Debug, Clone)]
pub(crate) struct ItemOf {
    pub(crate) model: ObjectId,
    pub(crate) step: ObjectId,
    pub(crate) setting: ParamName,
    pub(crate) number: u32,
}

impl ItemOf {
    /// The button that writes the item's places where they are found.
    fn confirm(&self) -> Fix {
        let number = Value::Int(self.number.into());
        let params = ParamValues::from([
            (name("step"), Value::Ref(Some(self.step))),
            (name("item"), Value::List(vec![number])),
        ]);
        confirm(params, self.model)
    }

    /// The button that takes the item out of its list.
    fn remove(&self) -> Fix {
        let params = ParamValues::from([
            (name("step"), Value::Ref(Some(self.step))),
            (name("setting"), Value::Text(self.setting.to_string())),
            (name("item"), Value::Int(self.number.into())),
        ]);
        run(REMOVE, "step.remove_item", params)
    }

    fn problem(&self, text: Message, fixes: Vec<Fix>) -> Problem {
        Problem {
            text: text.with_arg(name("number"), Value::Int(self.number.into())),
            model: Some(self.model),
            step: Some(self.step),
            fixes,
        }
    }
}

/// The button that writes a place where it was found.
fn confirm(mut params: ParamValues, model: ObjectId) -> Fix {
    params.insert(name("model"), Value::Ref(Some(model)));
    run(CONFIRM, "shape.confirm_place", params)
}

/// The button that selects the model or its step and turns on the tool that places anew.
fn place_again(model: ObjectId, step: Option<ObjectId>, tool: &str) -> Fix {
    let tool = tool.to_owned();
    button(REPLACE, FixAct::Replace { model, step, tool })
}

/// `text` with the distance `by_mm` that a place moved.
fn moved_by(text: Message, by_mm: f32) -> Message {
    text.with_arg(name("distance"), Value::Text(format!("{by_mm:.1}")))
}

/// The problem of the item `item` whose place moved by `by_mm` to `at`, in world millimetres.
pub(crate) fn place_moved(item: &ItemOf, what: Placed, by_mm: f32, at: DVec3) -> Problem {
    let key = match what {
        Placed::Hole => HOLE_MOVED,
        Placed::Stroke => STROKE_MOVED,
        Placed::Fill => FILL_MOVED,
    };
    let fixes = vec![go_to(at), item.confirm()];
    item.problem(moved_by(message(key), by_mm), fixes)
}

/// The problem of the item `item` whose place is gone.
pub(crate) fn place_lost(item: &ItemOf, what: Placed) -> Problem {
    let key = match what {
        Placed::Hole => HOLE_LOST,
        Placed::Stroke => STROKE_LOST,
        Placed::Fill => FILL_LOST,
    };
    let again = place_again(item.model, Some(item.step), what.tool());
    item.problem(message(key), vec![again, item.remove()])
}

/// The problem of the stroke `item` of which some places are gone.
pub(crate) fn place_partly(item: &ItemOf) -> Problem {
    let fixes = vec![item.confirm(), item.remove()];
    item.problem(message(STROKE_PARTLY), fixes)
}

/// The problem of the hole `item` that meets no cavity, as `warning` says it, at `at`.
pub(crate) fn meets_no_cavity(item: &ItemOf, warning: Message, at: DVec3) -> Problem {
    Problem {
        text: warning,
        model: Some(item.model),
        step: Some(item.step),
        fixes: vec![go_to(at), item.remove()],
    }
}

/// The problem of the attachment of `model` that moved by `by_mm`, now at `at`.
pub(crate) fn attachment_moved(model: ObjectId, name_of: &str, by_mm: f32, at: DVec3) -> Problem {
    Problem {
        text: moved_by(named(ATTACHMENT_MOVED, name_of), by_mm),
        model: Some(model),
        step: None,
        fixes: vec![go_to(at), confirm(ParamValues::new(), model)],
    }
}

/// The problem of the attachment of `model` of which a place is gone.
pub(crate) fn attachment_lost(model: ObjectId, name_of: &str) -> Problem {
    let params = ParamValues::from([(name("objects"), Value::RefList(vec![model]))]);
    Problem {
        text: named(ATTACHMENT_LOST, name_of),
        model: Some(model),
        step: None,
        fixes: vec![
            place_again(model, None, "attach"),
            run(REMOVE, "object.detach", params),
        ],
    }
}

/// The button that turns the camera to `at`, a point of the plate in world millimetres.
fn go_to(at: DVec3) -> Fix {
    let params = ParamValues::from([(name("at"), Value::Point3(at))]);
    run(GO_TO, "camera.go_to", params)
}

/// The problem of a model with `count` pieces of layers that nothing holds, the first at `at`.
pub(crate) fn loose_spots(model: ObjectId, name_of: &str, count: usize, at: DVec3) -> Problem {
    let key = if count == 1 { LOOSE_SPOT } else { LOOSE_SPOTS };
    Problem {
        text: named(key, name_of).with_arg(name("count"), Value::Int(count as i64)),
        model: Some(model),
        step: None,
        fixes: vec![go_to(at)],
    }
}

/// The problem of a model whose layers could not be checked.
pub(crate) fn unchecked(model: ObjectId, name_of: &str) -> Problem {
    Problem {
        text: named(UNCHECKED, name_of),
        model: Some(model),
        step: None,
        fixes: Vec::new(),
    }
}

/// The problem of a model with a suction cup that pulls with `force_n` newtons on layer `layer`,
/// counted from 0.
pub(crate) fn cup_pulls(model: ObjectId, name_of: &str, layer: u32, force_n: f64) -> Problem {
    // Layers are counted from 1 for a person.
    let text = named(CUP, name_of)
        .with_arg(name("layer"), Value::Int(i64::from(layer) + 1))
        .with_arg(name("force"), Value::Text(format!("{force_n:.0}")));
    Problem {
        text,
        model: Some(model),
        step: None,
        fixes: Vec::new(),
    }
}

/// The problem of the hand edit `item` of the Edit supports step `step`, which left `count`
/// supports of `model` undone, to be done at `at` in world millimetres.
pub(crate) fn lost_support(
    model: ObjectId,
    name_of: &str,
    step: ObjectId,
    item: u32,
    count: u32,
    at: Option<DVec3>,
) -> Problem {
    let key = if count == 1 {
        LOST_SUPPORT
    } else {
        LOST_SUPPORTS
    };
    let params = ParamValues::from([
        (name("step"), Value::Ref(Some(step))),
        (name("item"), Value::Int(i64::from(item))),
    ]);
    let remove = run(REMOVE, "support.remove_lost", params);
    Problem {
        text: named(key, name_of).with_arg(name("count"), Value::Int(i64::from(count))),
        model: Some(model),
        step: Some(step),
        fixes: at.map(go_to).into_iter().chain([remove]).collect(),
    }
}

/// The problem of the spots that the Supports step `step` could not support, as `warning` says
/// it, the first of them at `at`.
pub(crate) fn unreached_spots(
    model: ObjectId,
    step: ObjectId,
    warning: Message,
    at: DVec3,
) -> Problem {
    Problem {
        text: warning,
        model: Some(model),
        step: Some(step),
        fixes: vec![go_to(at)],
    }
}

/// The button that selects the failed repair `step`, which draws the edges it could not close.
pub(crate) fn show_open_edges(model: ObjectId, step: ObjectId) -> Fix {
    let act = FixAct::Select {
        model,
        step: Some(step),
    };
    button(SHOW, act)
}

/// The profile files that could not be read.
pub(crate) fn unread_profiles(library: &Library) -> impl Iterator<Item = Problem> {
    library.faults().iter().map(|(file, error)| Problem {
        text: plain(format!("The profile file {file} was not read: {error}")),
        model: None,
        step: None,
        fixes: Vec::new(),
    })
}

/// Registers the texts of the problems.
pub(crate) struct ProblemMod;

impl Mod for ProblemMod {
    fn namespace(&self) -> &str {
        "problem"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        register_messages(registrar, &TEXTS)
    }
}
