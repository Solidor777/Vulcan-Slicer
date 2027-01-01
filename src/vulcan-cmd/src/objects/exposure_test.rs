// SPDX-License-Identifier: AGPL-3.0-only
//! The Exposure test: linked copies of a model with rising times, each with a tag of its time, as
//! a job.

mod tag;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use glam::{DAffine3, DVec2, DVec3};
use vulcan_geom::arrange::{ArrangeSettings, Footprint, fill};
use vulcan_geom::{Box3, Mesh, MeshHash};
use vulcan_graph::eval::visible;
use vulcan_graph::scene::{self, IMPORT, MODEL, PLACE};
use vulcan_graph::{
    BodyRole, KindId, Message, ObjectId, ParamType, ParamValues, Transaction, Unit, Value,
};
use vulcan_resin::estimate::{print_time_s, rows_for};
use vulcan_resin::print::{PrintSettings, plan_times};
use vulcan_task::Queue;

use self::tag::{seconds_text, tag_mesh};
use super::arrange::{Parts, bed, piece, standing};
use super::copy::{duplicate, plan_at};
use super::fill::CHANGED;
use super::object::{NOTHING, kept_offset, reference, refusal};
use super::place::{Motion, Transform, models_under, transform};
use super::{command_id, given_ref, is_kind, link, name, parts_of, schema, setting};
use crate::slice::{beside_plate, part_times};
use crate::{
    CommandContext, CommandDef, CommandError, JobFinish, JobKind, JobStart, JobWork, plate,
};

pub(super) const FULL: &str = "object.exposure_full";
pub(super) const TIMES: &str = "object.exposure_times";
pub(super) const ONE_TIME: &str = "object.exposure_one_time";
pub(super) const DONE: &str = "object.exposure_done";

/// How far in front of its copy a tag lies, millimetres.
const TAG_GAP_MM: f64 = 2.0;

/// The most copies of one test, and the fewest.
const MOST: i64 = 20;
const FEWEST: i64 = 2;

/// The longest first time and step, seconds. Together they keep the last of [`MOST`] times within
/// what the exposure of a model can be.
const LONGEST_FIRST_S: f64 = 300.0;
const LONGEST_STEP_S: f64 = 15.0;

/// What the times of a run are.
#[derive(Clone, Copy)]
struct Steps {
    first_s: f64,
    step_s: f64,
    count: usize,
}

impl Steps {
    fn of(params: &ParamValues) -> Result<Steps, CommandError> {
        let seconds = |setting: &str| match params.get(&name(setting)) {
            Some(&Value::Number { value, .. }) => Ok(value),
            _ => Err(refusal(NOTHING)),
        };
        let Some(&Value::Int(count)) = params.get(&name("count")) else {
            return Err(refusal(NOTHING));
        };
        Ok(Steps {
            first_s: seconds("first")?,
            step_s: seconds("step")?,
            count: usize::try_from(count).unwrap_or_default(),
        })
    }

    /// The time of copy `index`, seconds.
    fn of_copy(self, index: usize) -> f64 {
        self.first_s + index as f64 * self.step_s
    }
}

/// The tag of one copy.
struct Tag {
    title: String,
    mesh: Arc<Mesh>,
    hash: MeshHash,
    bounds: Box3,
}

impl Tag {
    fn new(seconds: f64, height_mm: f64) -> Tag {
        let text = seconds_text(seconds);
        let mesh = tag_mesh(&text, height_mm);
        Tag {
            title: format!("Tag {text} s"),
            hash: mesh.hash(),
            bounds: mesh.bounds().unwrap_or(Box3 {
                min: DVec3::ZERO,
                max: DVec3::ZERO,
            }),
            mesh: Arc::new(mesh),
        }
    }

    /// How far the tag moves to lie in front of a copy that fills `copy`, middle to middle.
    fn in_front_of(&self, copy: Box3) -> DVec3 {
        let size = self.bounds.size();
        DVec3::new(
            (copy.min.x + copy.max.x - size.x) / 2.0,
            copy.min.y - TAG_GAP_MM - size.y,
            0.0,
        )
    }
}

/// The times the parts on `plate_id` get once the chosen `object` has its copies, as a print file
/// states them. Refuses where the printer cannot keep them all.
fn planned(
    start: &JobStart<'_>,
    plate_id: ObjectId,
    object: ObjectId,
    steps: Steps,
    mut print: PrintSettings,
) -> Result<PrintSettings, CommandError> {
    let document = start.session.editor().document();
    let volume = plate::machine(document, plate_id)
        .map(|machine| vulcan_profile::MachineValues::of(&machine).size_mm);
    let tools = start.shapes.tools();
    let mut parts: Vec<(BodyRole, Option<f64>)> = Vec::new();
    for id in printing(start, plate_id) {
        let beside = id != object
            && start
                .shapes
                .world_box(id)
                .zip(volume)
                .is_some_and(|(bounds, volume)| beside_plate(bounds, volume));
        if beside || tools.contains(&id) {
            continue;
        }
        let bodies = start.shapes.parts(id, None).map_err(CommandError::Failed)?;
        let own_s = match document
            .object(id)
            .and_then(|model| model.value(&name("exposure")))
        {
            Some(&Value::Number { value, .. }) if value > 0.0 => Some(value),
            _ => None,
        };
        for body in bodies {
            if id == object {
                parts.extend((0..steps.count).map(|at| (body.role, Some(steps.of_copy(at)))));
            } else {
                parts.push((body.role, own_s));
            }
        }
    }
    let parts_s: Vec<f64> = part_times(&parts, print.exposure_s, print.support_exposure_s)
        .into_iter()
        .map(|(_, part_s)| part_s)
        .collect();
    let plan = plan_times(print.exposures.way, print.exposure_s, &parts_s);
    if !plan.lost.is_empty() {
        return Err(match print.exposures.way.most_times() {
            Some(most) if most > 1 => {
                let key = Message::parse(TIMES).expect("a built-in message key is valid");
                let most = Value::Int(most as i64);
                CommandError::Failed(key.with_arg(name("count"), most))
            }
            _ => refusal(ONE_TIME),
        });
    }
    print.exposure_s = plan.base_s();
    print.exposures.added_s = plan.added_s();
    Ok(print)
}

/// The visible models of `plate_id`.
fn printing(start: &JobStart<'_>, plate_id: ObjectId) -> Vec<ObjectId> {
    let document = start.session.editor().document();
    let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
    document
        .objects_of_kind(&kind)
        .map(|model| model.id())
        .filter(|&id| link(document, id, "plate") == Some(plate_id) && visible(document, id))
        .collect()
}

/// The bodies that stand on `plate_id` and do not move with `object`, one entry per piece.
fn others(
    start: &JobStart<'_>,
    plate_id: ObjectId,
    object: ObjectId,
) -> Result<Vec<Parts>, CommandError> {
    let document = start.session.editor().document();
    let tools = start.shapes.tools();
    let own = models_under(document, &[object]);
    let mut pieces = Vec::new();
    for node in scene::members(document, None) {
        if link(document, node, "plate") != Some(plate_id) {
            continue;
        }
        let mut models = models_under(document, &[node]);
        models.retain(|&model| {
            !own.contains(&model) && visible(document, model) && !tools.contains(&model)
        });
        let parts = parts_of(start.shapes, &models, |_| None)?;
        if !parts.is_empty() {
            pieces.push(parts);
        }
    }
    Ok(pieces)
}

/// The time of a print in words, to the minute.
fn duration_text(seconds: f64) -> String {
    let total = (seconds / 60.0).round().max(1.0) as u64;
    match total / 60 {
        0 => format!("{total} min"),
        hours => format!("{hours} h {} min", total % 60),
    }
}

fn start(start: &JobStart<'_>, params: &ParamValues) -> Result<JobWork, CommandError> {
    let steps = Steps::of(params)?;
    let document = start.session.editor().document();
    let object = given_ref(params, "object")
        .or_else(|| start.session.selection().primary())
        .ok_or_else(|| refusal(NOTHING))?;
    if !document
        .object(object)
        .is_some_and(|object| is_kind(object, MODEL))
    {
        return Err(refusal("step.no_model"));
    }
    let (plate_id, plate_mm) = bed(document, link(document, object, "plate"))?;
    let print =
        plate::print_settings(document, plate_id).ok_or_else(|| refusal(crate::slice::NO_RESIN))?;
    if print.layer_mm <= 0.0 {
        let key = Message::parse("slice.no_layer_height").expect("a built-in message key is valid");
        let resin = Value::Text(print.resin);
        return Err(CommandError::Failed(key.with_arg(name("resin"), resin)));
    }
    let tag_mm = f64::from(print.bottom_layers.max(1)) * print.layer_mm;
    let tags: Vec<Tag> = (0..steps.count)
        .map(|at| Tag::new(steps.of_copy(at), tag_mm))
        .collect();

    // The copy and its tag fill the plate as one piece, as wide as the widest tag.
    let mut item = piece(start, &start.shapes.tools(), object)?;
    let bounds = item
        .iter()
        .filter_map(|(mesh, placement)| start.shapes.bounds(mesh, placement))
        .reduce(Box3::union)
        .ok_or_else(|| refusal(NOTHING))?;
    let widest = tags
        .iter()
        .max_by(|a, b| a.bounds.size().x.total_cmp(&b.bounds.size().x))
        .ok_or_else(|| refusal(NOTHING))?;
    let front = DAffine3::from_translation(widest.in_front_of(bounds));
    item.push((Arc::clone(&widest.mesh), front));

    let print = planned(start, plate_id, object, steps, print)?;
    // Every copy is as high as the chosen model.
    let top_mm = printing(start, plate_id)
        .into_iter()
        .filter_map(|id| start.shapes.world_box(id))
        .map(|bounds| bounds.max.z)
        .fold(0.0, f64::max);
    let layers = (top_mm / print.layer_mm - 0.5).ceil().max(0.0) as u32;
    let seconds = print_time_s(&print, &rows_for(&print, layers));

    let outlines = others(start, plate_id, object)?;
    let started = standing(document, start.shapes);
    let meshes = Arc::clone(start.meshes);
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            // A cancelled job's error is dropped with it.
            let stopped = |_| refusal(NOTHING);
            let taken = outlines
                .iter()
                .map(|parts| Footprint::of(parts, task))
                .collect::<Result<Vec<_>, _>>()
                .map_err(stopped)?;
            let item = Footprint::of(&item, task).map_err(stopped)?;
            let settings = ArrangeSettings {
                turns: false,
                ..ArrangeSettings::default()
            };
            let places =
                fill(&taken, &item, plate_mm, &settings, steps.count, task).map_err(stopped)?;
            if places.len() < steps.count {
                let key = Message::parse(FULL).expect("a built-in message key is valid");
                let fit = Value::Int(places.len() as i64);
                return Err(CommandError::Failed(key.with_arg(name("count"), fit)));
            }
            let mut shifts: Vec<DVec2> = places.iter().map(|place| place.shift).collect();
            // Reading order: rows from the back, each from left to right.
            shifts.sort_by(|a, b| b.y.total_cmp(&a.y).then(a.x.total_cmp(&b.x)));
            let finish: JobFinish = Box::new(move |context| {
                let document = context.session().editor().document();
                if standing(document, context.shapes()) != started {
                    return Err(refusal(CHANGED));
                }
                for tag in &tags {
                    meshes.add(tag.hash, Arc::clone(&tag.mesh));
                }
                let shifts: Vec<DVec3> = shifts.iter().map(|shift| shift.extend(0.0)).collect();
                add(context, object, plate_id, steps, &tags, bounds, &shifts)?;
                let key = Message::parse(DONE).expect("a built-in message key is valid");
                let text = |text: String| Value::Text(text);
                context.say(
                    key.with_arg(name("count"), Value::Int(steps.count as i64))
                        .with_arg(name("first"), text(seconds_text(steps.first_s)))
                        .with_arg(
                            name("last"),
                            text(seconds_text(steps.of_copy(steps.count - 1))),
                        )
                        .with_arg(name("time"), text(duration_text(seconds))),
                );
                Ok(())
            });
            Ok(finish)
        }),
    })
}

/// Moves `object`, which fills `bounds`, by the first of `shifts`, puts a linked copy at each of
/// the others, and gives each its time and tag.
fn add(
    context: &mut CommandContext<'_>,
    object: ObjectId,
    plate_id: ObjectId,
    steps: Steps,
    tags: &[Tag],
    bounds: Box3,
    shifts: &[DVec3],
) -> Result<(), CommandError> {
    // Read before the model moves.
    let passed = context.shapes().passed_frame(object);
    let first = shifts[0];
    let motion = Motion {
        turn: glam::DMat3::IDENTITY,
        centre: None,
        shift: first,
    };
    let motions = [(object, motion)].into_iter().collect();
    transform(context, &[object], &[object], &Transform::Each(motions))?;
    // The copies are made from where the model now stands.
    let from_first = shifts[1..].iter().map(|&shift| shift - first).collect();
    let plan = plan_at(context, object, from_first);
    context.edit(|edit| {
        let mut copies = vec![object];
        copies.extend(duplicate(edit, &plan)?);
        for (at, ((copy, tag), &shift)) in copies.into_iter().zip(tags).zip(shifts).enumerate() {
            let exposure = Value::Number {
                value: steps.of_copy(at),
                unit: Unit::Second,
            };
            edit.set(copy, &name("exposure"), exposure.clone())?;
            // The first tag moves with the model, which is already at its place; the others are
            // put where their copies are.
            let (parent, moved) = if at == 0 {
                (passed, DVec3::ZERO)
            } else {
                (DAffine3::from_translation(shift) * passed, shift)
            };
            let by = tag.in_front_of(bounds) + moved;
            let made = add_tag(edit, tag, plate_id, by)?;
            edit.set(made, &name("parent"), Value::Ref(Some(copy)))?;
            let offset = kept_offset(Some(parent), DAffine3::IDENTITY);
            edit.set(made, &name("offset"), offset)?;
            edit.set(made, &name("exposure"), exposure)?;
        }
        Ok(())
    })
}

/// Adds the model of `tag`, moved by `by` from where its mesh is.
fn add_tag(
    edit: &mut Transaction<'_>,
    tag: &Tag,
    plate_id: ObjectId,
    by: DVec3,
) -> Result<ObjectId, CommandError> {
    let kind = |kind: &str| KindId::parse(kind).expect("a built-in kind id is valid");
    let pivot = tag.bounds.centre();
    let import = ParamValues::from([
        (name("file_name"), Value::Text(tag.title.clone())),
        (name("mesh"), Value::Mesh(tag.hash)),
        (name("reference_point"), Value::Point3(pivot)),
    ]);
    let import = edit.insert(&kind(IMPORT), import)?;
    let place = ParamValues::from([
        (name("input"), Value::Ref(Some(import))),
        (name("move"), Value::Point3(by)),
        (name("pivot"), Value::Point3(pivot)),
    ]);
    let place = edit.insert(&kind(PLACE), place)?;
    let model = ParamValues::from([
        (name("name"), Value::Text(tag.title.clone())),
        (name("plate"), Value::Ref(Some(plate_id))),
        (name("last"), Value::Ref(Some(place))),
    ]);
    Ok(edit.insert(&kind(MODEL), model)?)
}

/// The command `plate.exposure_test`.
pub(crate) fn exposure_test_command() -> CommandDef {
    let seconds = |min, max| ParamType::Number {
        unit: Unit::Second,
        min,
        max,
    };
    let value = |value| Value::Number {
        value,
        unit: Unit::Second,
    };
    let settings = vec![
        reference("object", "Object", "Empty for what was selected last."),
        setting(
            "first",
            "First time",
            seconds(0.1, LONGEST_FIRST_S),
            None,
            "How long each normal layer of the first copy is lit.",
        ),
        setting(
            "step",
            "Step",
            seconds(0.01, LONGEST_STEP_S),
            Some(value(0.5)),
            "How much longer each further copy is lit.",
        ),
        setting(
            "count",
            "Copies",
            ParamType::Int {
                min: FEWEST,
                max: MOST,
            },
            Some(Value::Int(5)),
            "How many copies the test has, the chosen model being one.",
        ),
    ];
    CommandDef::job(command_id("plate.exposure_test"), "Exposure test", start)
        .with_params(schema(settings))
}
