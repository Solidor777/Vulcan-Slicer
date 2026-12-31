// SPDX-License-Identifier: AGPL-3.0-only
//! Cutting a model with a plane, changing the cut and laying a half on its cut face.

use glam::DVec3;
use vulcan_geom::Box3;
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{self, CUT, HOLES};
use vulcan_graph::{
    ChoiceOption, Document, Object, ObjectId, ParamType, ParamValues, Transaction, Value,
};

use super::holes::{PLUGS, has_plugs};
use super::{
    NO_CUT, NO_DIRECTION, NO_SHAPE, command, kind_id, model_of, model_setting, refusal, required,
    step_of,
};
use crate::command::setting;
use crate::objects::{Removal, free_offset, lay_down, model_boxes, optional, places, plate_size};
use crate::steps::add_step;
use crate::{CommandContext, CommandError, Registrar, RegistryError};

/// The room between a model that takes spare pieces and the models round it, millimetres.
const APART_MM: f64 = 5.0;

/// What the name of the second model of a cut ends with.
const OTHER_HALF: &str = "other half";

/// What a model that takes the spare pieces of a step is made of.
pub(crate) struct SpareModel {
    model: ObjectId,
    name: String,
    shift: DVec3,
    /// The offset to the parent that keeps the half free where `model` starts, when that one is
    /// attached.
    offset: Option<Value>,
}

impl SpareModel {
    /// The second model of `model`, called after it and `what`, which goes to a free place beside
    /// it.
    pub(super) fn of(
        context: &CommandContext<'_>,
        model: ObjectId,
        what: &str,
    ) -> Result<SpareModel, CommandError> {
        let document = context.session().editor().document();
        let mut taken = model_boxes(context, document);
        SpareModel::among(context, model, what, &mut taken)
    }

    /// [`SpareModel::of`] with the free place found among the boxes `taken`, to which the box of
    /// this model is added.
    fn among(
        context: &CommandContext<'_>,
        model: ObjectId,
        what: &str,
        taken: &mut Vec<Box3>,
    ) -> Result<SpareModel, CommandError> {
        let shapes = context.shapes();
        let document = context.session().editor().document();
        let bounds = shapes.world_box(model).zip(plate_size(document, model));
        let (bounds, plate) = bounds.ok_or_else(|| refusal(NO_SHAPE))?;
        // The spare pieces lie within the box of `model`, so that box finds them a free place.
        let shift = places(bounds, 1, plate, taken, APART_MM)[0];
        let called = match document
            .object(model)
            .and_then(|object| object.value(&name("name")))
        {
            Some(Value::Text(text)) => text.as_str(),
            _ => "",
        };
        Ok(SpareModel {
            model,
            name: format!("{called}, {what}"),
            shift,
            offset: free_offset(shapes, document, model),
        })
    }

    /// Makes the model that takes the spare pieces of `step`.
    pub(crate) fn make(
        self,
        edit: &mut Transaction<'_>,
        step: ObjectId,
    ) -> Result<(), CommandError> {
        let made = scene::split_off(edit, self.model, step, &self.name, self.shift)?;
        if let Some(offset) = self.offset {
            edit.set(made, &name("offset"), offset)?;
        }
        Ok(())
    }
}

/// The model that takes the spare pieces of a new step of `model` with the settings of
/// `record`: the other half of a cut that keeps both sides, or the plugs of drain holes. Its free
/// place is found among the boxes `taken`.
pub(crate) fn spare_of(
    context: &CommandContext<'_>,
    model: ObjectId,
    record: &Object,
    taken: &mut Vec<Box3>,
) -> Result<Option<SpareModel>, CommandError> {
    let what = match record.kind().to_string().as_str() {
        CUT if keeps_both(record.value(&name("keep"))) => OTHER_HALF,
        HOLES if has_plugs(record) => PLUGS,
        _ => return Ok(None),
    };
    SpareModel::among(context, model, what, taken).map(Some)
}

/// The direction given as `value`, brought to length 1.
fn direction(value: &Value) -> Result<Value, CommandError> {
    match value {
        Value::Point3(given) => given
            .try_normalize()
            .map(Value::Point3)
            .ok_or_else(|| refusal(NO_DIRECTION)),
        _ => Err(refusal(NO_DIRECTION)),
    }
}

fn keeps_both(keep: Option<&Value>) -> bool {
    matches!(keep, Some(Value::Choice(keep)) if keep == "both")
}

/// Cuts the model with the plane through `at` square to `normal`.
fn cut(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let model = model_of(context, params)?;
    let keep = params.get(&name("keep"));
    let mut values = ParamValues::from([
        (name("at"), params[&name("at")].clone()),
        (name("normal"), direction(&params[&name("normal")])?),
    ]);
    if let Some(keep) = keep {
        values.insert(name("keep"), keep.clone());
    }
    let half = keeps_both(keep)
        .then(|| SpareModel::of(context, model, OTHER_HALF))
        .transpose()?;
    let kind = kind_id(CUT);
    add_step(context, model, &kind, values, None, |edit, step| {
        half.map_or(Ok(()), |half| half.make(edit, step))
    })
}

/// Whether the chain of `model` takes the spare pieces of the cut `step`.
fn holds_spare(document: &Document, model: ObjectId, step: ObjectId) -> bool {
    scene::other_models(document, step).contains(&model)
}

/// Changes the settings of a cut that the run gives, and keeps the second model in step with
/// `keep`.
fn set_cut(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let model = model_of(context, params)?;
    let step = step_of(context, params, model, CUT)?;
    let mut changes = Vec::new();
    for id in ["at", "normal", "keep"] {
        if let Some(Value::List(given)) = params.get(&name(id))
            && let Some(value) = given.first()
        {
            let value = if id == "normal" {
                direction(value)?
            } else {
                value.clone()
            };
            changes.push((id, value));
        }
    }
    let document = context.session().editor().document();
    let was = document
        .object(step)
        .and_then(|step| step.value(&name("keep")));
    let keep = changes
        .iter()
        .find(|(id, _)| *id == "keep")
        .map(|(_, value)| value)
        .or(was);
    let others = scene::other_models(document, step);
    // The model that keeps this side, from which the other half is split off.
    let first = document
        .objects_of_kind(&kind_id(scene::MODEL))
        .map(|object| object.id())
        .find(|&id| !others.contains(&id) && scene::steps_of(document, id).contains(&step));
    let (mut made, mut removed) = (None, None);
    if let Some(first) = first {
        if !keeps_both(keep) {
            removed = Some(Removal::of(context, others));
        } else if others.is_empty() && changes.iter().any(|(id, _)| *id == "keep") {
            // Both sides chosen makes the other half, also anew when it was deleted.
            made = Some(SpareModel::of(context, first, OTHER_HALF)?);
        }
    }
    context.edit(|edit| {
        for (id, value) in changes {
            edit.set(step, &name(id), value)?;
        }
        if let Some(removed) = removed {
            removed.apply(edit)?;
        }
        made.map_or(Ok(()), |half| half.make(edit, step))
    })
}

/// Turns the face of the last cut down and drops the model.
fn lay_on_cut(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let model = model_of(context, params)?;
    let document = context.session().editor().document();
    let chain = scene::steps_of(document, model);
    let cut = chain
        .iter()
        .rev()
        .filter_map(|&step| document.object(step))
        .find(|object| {
            object.kind().to_string() == CUT
                && object.value(&name("on")) != Some(&Value::Bool(false))
        })
        .ok_or_else(|| refusal(NO_CUT))?;
    let Some(&Value::Point3(normal)) = cut.value(&name("normal")) else {
        return Err(refusal(NO_CUT));
    };
    // The normal points out of the face of the side it points away from, and into that of the
    // other side.
    let other_side = holds_spare(document, model, cut.id())
        || matches!(cut.value(&name("keep")), Some(Value::Choice(keep)) if keep == "other");
    lay_down(context, model, if other_side { -normal } else { normal })
}

fn keep_type() -> ParamType {
    let option = |id: &str, label: &str| ChoiceOption {
        id: id.to_owned(),
        label: label.to_owned(),
    };
    ParamType::Choice {
        options: vec![
            option("this", "Keep A"),
            option("other", "Keep B"),
            option("both", "Keep both"),
        ],
    }
}

/// Registers the commands of the Cut step.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    let at = "A point of the plane, in the model's own coordinates.";
    let normal = "The direction square to the plane, in the model's own coordinates.";
    let keep = "This side is the one the normal points away from.";
    let cutting = vec![
        model_setting(),
        setting("at", "At", ParamType::Point3, None, at),
        setting("normal", "Normal", ParamType::Point3, None, normal),
        setting(
            "keep",
            "Keep",
            keep_type(),
            Some(Value::Choice("both".to_owned())),
            keep,
        ),
    ];
    let moving = vec![
        model_setting(),
        required("step", "Step", "The Cut step."),
        optional("at", "At", ParamType::Point3, at),
        optional("normal", "Normal", ParamType::Point3, normal),
        optional("keep", "Keep", keep_type(), keep),
    ];
    registrar.command(command("shape.cut", "Cut", cut, cutting).internal())?;
    registrar.command(command("shape.set_cut", "Move the cut", set_cut, moving).internal())?;
    registrar.command(command(
        "shape.lay_on_cut",
        "Lay on cut",
        lay_on_cut,
        vec![model_setting()],
    ))
}
