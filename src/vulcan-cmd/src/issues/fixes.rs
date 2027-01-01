// SPDX-License-Identifier: AGPL-3.0-only
//! The buttons that mend each kind of issue.

use glam::{DAffine3, DVec3};
use vulcan_geom::Box3;
use vulcan_graph::{Document, ObjectId, ParamValues, Unit, Value, built_in_name as name};

use super::{IssueKind, SAME_MM};
use crate::checks::Find;
use crate::command::command_id;
use crate::problems::{self, button};
use crate::{Fix, FixAct, plate};

/// The largest island that is offered to be removed, mm^2.
const SPECK_MM2: f64 = 0.25;

const SUPPORT: &str = "issue.support";
const REMOVE_SPECK: &str = "issue.remove_speck";
const CLOSE_GAP: &str = "issue.close_gap";
const VENT: &str = "issue.vent";
const FILL: &str = "issue.fill";
const DRAIN: &str = "issue.drain";
const MOVE_IN: &str = "issue.move_in";
const SCALE: &str = "issue.scale";
const SKIP_EMPTY: &str = "issue.skip_empty";
const DROP: &str = "issue.drop";

/// The words of the buttons.
pub(super) const TEXTS: [(&str, &str); 10] = [
    (SUPPORT, "Support"),
    (REMOVE_SPECK, "Don't print"),
    (CLOSE_GAP, "Close gap"),
    (VENT, "Vent"),
    (FILL, "Fill"),
    (DRAIN, "Drain"),
    (MOVE_IN, "Move inside"),
    (SCALE, "Scale to fit"),
    (SKIP_EMPTY, "Skip empty"),
    (DROP, "Drop to plate"),
];

/// The buttons of the models of `objects` that reach past the edge of the screen of `plate`:
/// `level_fits` where their box can stand inside it as it is, `low_enough` where it is not too
/// high.
pub(super) fn bounds_fixes(
    plate: ObjectId,
    model: ObjectId,
    level_fits: bool,
    low_enough: bool,
) -> Vec<Fix> {
    let mut fixes = Vec::new();
    if level_fits {
        fixes.push(move_in(model));
        fixes.push(problems::run_on(problems::ARRANGE, "plate.arrange", plate));
    }
    if !(level_fits && low_enough) {
        fixes.push(scale_to_fit(model));
    }
    fixes
}

/// How far past the middle of the last layer of a cup its fill reaches, as a share of a layer.
const PAST_MIDDLE: f64 = 0.01;

/// The button that moves `model` inside the screen.
pub(super) fn move_in(model: ObjectId) -> Fix {
    run(MOVE_IN, "object.move_in", on_model(model))
}

/// The button that shrinks `model` until it fits.
pub(super) fn scale_to_fit(model: ObjectId) -> Fix {
    run(SCALE, "object.scale_to_fit", on_model(model))
}

/// The settings of a command on the model `model`.
fn on_model(model: ObjectId) -> ParamValues {
    ParamValues::from([(name("objects"), Value::RefList(vec![model]))])
}

/// The buttons of the empty layers of `plate`, which does not leave them out. `boxes` are those of
/// its models.
pub(super) fn empty_fixes(
    document: &Document,
    plate: ObjectId,
    boxes: &[(ObjectId, Box3)],
) -> Vec<Fix> {
    let mut fixes = Vec::new();
    if let Some(step) = plate::slice_step(document, plate) {
        let step = step.id();
        fixes.push(set_step(SKIP_EMPTY, step, "skip_empty", Value::Bool(true)));
    }
    let floating: Vec<ObjectId> = boxes
        .iter()
        .filter(|(_, bounds)| bounds.min.z > SAME_MM)
        .map(|&(model, _)| model)
        .collect();
    if !floating.is_empty() {
        let params = ParamValues::from([(name("objects"), Value::RefList(floating))]);
        fixes.push(run(DROP, "object.drop", params));
    }
    fixes
}

/// The buttons of a finding in the layers of `model`, which stands as `to_world` says and whose
/// layers are `layer_mm` millimetres thick.
pub(super) fn layer_fixes(
    document: &Document,
    plate: ObjectId,
    model: ObjectId,
    to_world: DAffine3,
    layer_mm: f64,
    find: &Find,
) -> Vec<Fix> {
    let point = |at: DVec3| Value::Point3(to_world.transform_point3(at));
    let of_model = |at: DVec3| {
        ParamValues::from([
            (name("model"), Value::Ref(Some(model))),
            (name("at"), point(at)),
        ])
    };
    let support = || {
        let places = Value::List(find.holds.iter().map(|&at| point(at)).collect());
        let params = ParamValues::from([
            (name("model"), Value::Ref(Some(model))),
            (name("at"), places),
        ]);
        run(SUPPORT, "support.place_under", params)
    };
    let fill = |height_mm: f64| {
        let mut params = of_model(find.low);
        params.insert(name("height"), Value::mm(height_mm));
        run(FILL, "shape.fill_hollow", params)
    };
    match find.kind {
        IssueKind::Island => {
            let mut fixes = vec![support()];
            let Some(step) = plate::slice_step(document, plate) else {
                return fixes;
            };
            // A setting that already reaches far enough is left as it is.
            if find.amount <= SPECK_MM2 {
                // Up to the next hundredth, past what the arithmetic leaves over, and one more:
                // the repair measures the speck on the pixels of the plate, not on those of
                // the check.
                let speck_mm2 = ((find.amount * 100.0 - 1e-6).ceil() + 1.0) / 100.0;
                let set = match step.value(&name("remove_specks")) {
                    Some(&Value::Number { value, .. }) => value,
                    _ => 0.0,
                };
                if speck_mm2 > set {
                    let value = Value::Number {
                        value: speck_mm2,
                        unit: Unit::SquareMillimetre,
                    };
                    fixes.push(set_step(REMOVE_SPECK, step.id(), "remove_specks", value));
                }
            }
            if let Some(gap) = find.gap_layers {
                let set = match step.value(&name("join_gaps")) {
                    Some(&Value::Int(layers)) => layers,
                    _ => 0,
                };
                if i64::from(gap) > set {
                    let value = Value::Int(gap.into());
                    fixes.push(set_step(CLOSE_GAP, step.id(), "join_gaps", value));
                }
            }
            fixes
        }
        IssueKind::Overhang => vec![support()],
        IssueKind::Cup => {
            // Just past the middle of the last layer, where that layer is read: lower, and it
            // stays a closed ring; higher, and the fill can stand over the rim.
            let last = to_world.transform_vector3(find.high - find.low).z;
            vec![
                run(VENT, "shape.vent", of_model(find.low)),
                fill(last + PAST_MIDDLE * layer_mm),
            ]
        }
        IssueKind::Trap => {
            let mut drain = of_model(find.high);
            drain.insert(name("up"), Value::Bool(true));
            vec![run(DRAIN, "shape.vent", drain), fill(0.0)]
        }
        IssueKind::Bounds | IssueKind::Height | IssueKind::Empty => {
            unreachable!("the layers of a model hold no such finding")
        }
    }
}

/// The button `label` that runs `command` with `params`.
fn run(label: &str, command: &str, params: ParamValues) -> Fix {
    let command = command_id(command);
    button(label, FixAct::Run { command, params })
}

/// The button `label` that sets `setting` of the step `step` to `value`.
fn set_step(label: &str, step: ObjectId, setting: &str, value: Value) -> Fix {
    let params = ParamValues::from([
        (name("step"), Value::Ref(Some(step))),
        (name("name"), Value::Text(setting.to_owned())),
        (name("value"), value),
    ]);
    run(label, "step.set", params)
}
