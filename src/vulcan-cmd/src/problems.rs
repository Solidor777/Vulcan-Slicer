// SPDX-License-Identifier: AGPL-3.0-only
//! The problems found in the models and the saved profiles, each with what helps.

use vulcan_graph::{
    Message, Object, ObjectId, ParamValues, QualifiedName, Value, built_in_name as name,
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
const REPAIR: &str = "problem.repair";
const ARRANGE: &str = "problem.arrange";
const DROP: &str = "problem.drop";
const SHOW: &str = "problem.show";

const TEXTS: [(&str, &str); 13] = [
    (OPEN_EDGE, "{name} is not closed: 1 open edge."),
    (OPEN_EDGES, "{name} is not closed: {count} open edges."),
    (LEFT, "{name} sticks out {distance} mm on the left."),
    (RIGHT, "{name} sticks out {distance} mm on the right."),
    (FRONT, "{name} sticks out {distance} mm at the front."),
    (BACK, "{name} sticks out {distance} mm at the back."),
    (TOP, "{name} sticks out {distance} mm at the top."),
    (BELOW, "{name} sticks out {distance} mm below the plate."),
    (BESIDE, "{name} is beside the plate."),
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

fn message(key: &str) -> Message {
    Message::new(QualifiedName::parse(key).expect("a built-in message key is valid"))
}

fn named(key: &str, name_of: &str) -> Message {
    message(key).with_arg(name("name"), Value::Text(name_of.to_owned()))
}

/// The button `label` that runs `command` with `params`.
fn run(label: &str, command: &str, params: ParamValues) -> Fix {
    Fix {
        label: message(label),
        act: FixAct::Run {
            command: command_id(command),
            params,
        },
    }
}

/// The problem of the model `model` of `plate` that stands as `stray` says.
pub(crate) fn strayed(plate: ObjectId, model: ObjectId, name_of: &str, stray: Stray) -> Problem {
    let arrange = || {
        let params = ParamValues::from([(name("plate"), Value::Ref(Some(plate)))]);
        run(ARRANGE, "plate.arrange", params)
    };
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

/// The problem of a model whose mesh has `edges` open edges.
pub(crate) fn not_closed(model: ObjectId, name_of: &str, edges: usize) -> Problem {
    let key = if edges == 1 { OPEN_EDGE } else { OPEN_EDGES };
    let params = ParamValues::from([
        (name("model"), Value::Ref(Some(model))),
        (name("kind"), Value::Text("step.repair".to_owned())),
    ]);
    Problem {
        text: named(key, name_of).with_arg(name("count"), Value::Int(edges as i64)),
        model: Some(model),
        step: None,
        fixes: vec![run(REPAIR, "step.add", params)],
    }
}

/// The button that selects the failed repair `step`, which draws the edges it could not close.
pub(crate) fn show_open_edges(model: ObjectId, step: ObjectId) -> Fix {
    Fix {
        label: message(SHOW),
        act: FixAct::Select {
            model,
            step: Some(step),
        },
    }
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
