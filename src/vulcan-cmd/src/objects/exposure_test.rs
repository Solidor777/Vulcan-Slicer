// SPDX-License-Identifier: AGPL-3.0-only
//! The Exposure test: linked copies of a model with rising times, each in a group with a tag of its
//! time, as a job.

mod tag;
#[cfg(test)]
mod tests;

use std::ops::Range;
use std::sync::Arc;

use glam::{DAffine3, DVec2, DVec3};
use vulcan_geom::arrange::{ArrangeSettings, Footprint, fill};
use vulcan_geom::{Box3, Mesh, MeshHash};
use vulcan_graph::eval::visible;
use vulcan_graph::scene::{GROUP, IMPORT, MODEL, PLACE};
use vulcan_graph::{
    BodyRole, Document, KindId, Message, ObjectId, ParamType, ParamValues, Transaction, Unit, Value,
};
use vulcan_resin::estimate::{print_time_s, rows_for};
use vulcan_resin::print::{PrintSettings, narrowed, plan_times};
use vulcan_task::Queue;

use self::tag::{seconds_text, tag_mesh};
use super::arrange::{Parts, bed, piece, pieces, standing};
use super::copy::{duplicate, plan_at};
use super::fill::CHANGED;
use super::object::{NOTHING, apply_links, kept_offset, reference, refusal, relink};
use super::place::{Motion, Transform, models_under, transform};
use super::{command_id, given_ref, is_kind, link, name, schema, setting};
use crate::slice::{
    beside_plate, cuts_of, hours_and_minutes, layers_of, own_time_s, part_times, plate_models,
};
use crate::{
    CommandContext, CommandDef, CommandError, JobFinish, JobKind, JobStart, JobWork, plate,
};

pub(super) const FULL: &str = "object.exposure_full";
pub(super) const TIMES: &str = "object.exposure_times";
pub(super) const ONE_TIME: &str = "object.exposure_one_time";
pub(super) const ONLY_ONE_TIME: &str = "object.exposure_only_one_time";
pub(super) const DONE: &str = "object.exposure_done";
pub(super) const SAME: &str = "object.exposure_same";
pub(super) const DONE_MINUTES: &str = "object.exposure_done_minutes";
pub(super) const FULL_ONE: &str = "object.exposure_full_one";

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
    /// The name of the group of the copy and the tag.
    group: String,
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
            group: format!("Test {text} s"),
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

/// About how long the plate `plate_id` takes to print once the chosen `object` has its copies,
/// seconds, as Preview works it out from the slice, and the time the file lights each copy for.
/// Refuses where the printer cannot keep all the times.
fn planned(
    start: &JobStart<'_>,
    plate_id: ObjectId,
    object: ObjectId,
    steps: Steps,
    mut print: PrintSettings,
) -> Result<(f64, Vec<f64>), CommandError> {
    let document = start.session.editor().document();
    let volume = plate::machine(document, plate_id)
        .map(|machine| vulcan_profile::MachineValues::of(&machine).size_mm);
    let tools = start.shapes.tools();
    let cuts = cuts_of(&print);
    // The chosen model and those attached to it, which every copy takes along.
    let copied = models_under(document, &[object]);
    // For each printed body, its role with its model's own time, and the layers it is in.
    let mut parts: Vec<(BodyRole, Option<f64>)> = Vec::new();
    let mut layers: Vec<Range<u32>> = Vec::new();
    for model in plate_models(document, plate_id) {
        let id = model.id();
        // The copies are placed on the plate.
        let beside = !copied.contains(&id)
            && start
                .shapes
                .world_box(id)
                .zip(volume)
                .is_some_and(|(bounds, volume)| beside_plate(bounds, volume));
        if beside || !visible(document, id) || tools.contains(&id) {
            continue;
        }
        let bodies = start
            .shapes
            .bodies(id, None)
            .map_err(CommandError::Failed)?;
        for body in &bodies.bodies {
            let within = start
                .shapes
                .bounds(&body.mesh, &body.placement)
                .map_or(0..0, |bounds| {
                    layers_of(bounds.min.z, bounds.max.z, print.layer_mm, cuts)
                });
            let mut add = |own_s| {
                parts.push((body.role, own_s));
                layers.push(within.clone());
            };
            if copied.contains(&id) {
                (0..steps.count).for_each(|at| add(Some(steps.of_copy(at))));
            } else {
                add(own_time_s(model));
            }
        }
    }
    let times = part_times(&parts, print.exposure_s, print.support_exposure_s);
    let parts_s: Vec<f64> = times.iter().map(|&(_, part_s)| part_s).collect();
    let mut plan = plan_times(print.exposures.way, print.exposure_s, &parts_s);
    let half_grey = plate::slice_step(document, plate_id)
        .and_then(plate::half_grey)
        .ok_or_else(|| refusal(crate::slice::NO_RESIN))?;
    plan.hold_greys(half_grey, &print.file);
    if !plan.lost.is_empty() {
        return Err(match print.exposures.way.most_times() {
            Some(most) if most > 1 => {
                let key = Message::parse(TIMES).expect("a built-in message key is valid");
                let most = Value::Int(most as i64);
                CommandError::Failed(key.with_arg(name("count"), most))
            }
            _ => refusal(
                if plate::machine(document, plate_id)
                    .is_some_and(|machine| plate::knows_other_way(&machine))
                {
                    ONE_TIME
                } else {
                    ONLY_ONE_TIME
                },
            ),
        });
    }
    // Copies whose times the file draws in one grey share a rank.
    let rank = |at: usize| {
        let part = parts_s
            .iter()
            .position(|&part_s| part_s == steps.of_copy(at))?;
        Some(plan.ranks[part])
    };
    if let Some(at) = (1..steps.count).find(|&at| rank(at - 1) == rank(at)) {
        let key = Message::parse(SAME).expect("a built-in message key is valid");
        let text = |at: usize| Value::Text(seconds_text(steps.of_copy(at)));
        let key = key.with_arg(name("first"), text(at - 1));
        return Err(CommandError::Failed(key.with_arg(name("second"), text(at))));
    }
    let lit_s = (0..steps.count)
        .map(|at| rank(at).map_or(steps.of_copy(at), |rank| plan.times_s[usize::from(rank)]))
        .collect();
    print.exposure_s = plan.base_s();
    print.exposures.added_s = plan.added_s();
    let print = narrowed(&print).settings;
    let top = layers.iter().map(|within| within.end).max().unwrap_or(0);
    let mut rows = rows_for(&print, top);
    // A later picture has a row only in the layers of the parts it lights.
    rows.retain(|row| {
        row.time == 0
            || times
                .iter()
                .zip(&plan.ranks)
                .any(|(&(at, _), &rank)| rank >= row.time && layers[at].contains(&row.layer))
    });
    Ok((print_time_s(&print, &rows), lit_s))
}

/// The bodies that stand on `plate_id` and do not move with `object`, one entry per piece.
fn others(
    start: &JobStart<'_>,
    plate_id: ObjectId,
    object: ObjectId,
) -> Result<Vec<Parts>, CommandError> {
    let own = models_under(start.session.editor().document(), &[object]);
    let pieces = pieces(start, plate_id, &own)?;
    Ok(pieces.into_iter().map(|(_, parts)| parts).collect())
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
    let (seconds, lit_s) = planned(start, plate_id, object, steps, print)?;
    let tags: Vec<Tag> = lit_s.iter().map(|&lit_s| Tag::new(lit_s, tag_mm)).collect();

    // The copy and its tag fill the plate as one piece, as wide as the widest tag.
    let mut item = piece(start, &start.shapes.tools(), object, &[])?;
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
                let key = if places.len() == 1 { FULL_ONE } else { FULL };
                let key = Message::parse(key).expect("a built-in message key is valid");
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
                let (hours, minutes) = hours_and_minutes(seconds);
                let key = if hours == 0 { DONE_MINUTES } else { DONE };
                let key = Message::parse(key).expect("a built-in message key is valid");
                let number = |number: u64| Value::Int(number as i64);
                let text = |text: String| Value::Text(text);
                context.say(
                    key.with_arg(name("count"), Value::Int(steps.count as i64))
                        .with_arg(name("first"), text(seconds_text(lit_s[0])))
                        .with_arg(name("last"), text(seconds_text(lit_s[steps.count - 1])))
                        .with_arg(name("hours"), number(hours))
                        .with_arg(name("minutes"), number(minutes)),
                );
                Ok(())
            });
            Ok(finish)
        }),
    })
}

/// Whether `node` is a group that a test makes of a copy and its tag.
fn is_test_group(document: &Document, node: ObjectId) -> bool {
    document.object(node).is_some_and(|object| {
        is_kind(object, GROUP)
            && matches!(
                object.value(&name("name")),
                Some(Value::Text(title)) if title.starts_with("Test ") && title.ends_with(" s")
            )
    })
}

/// Takes `object` out of the group of an earlier test, without moving it.
fn set_free(context: &mut CommandContext<'_>, object: ObjectId) -> Result<(), CommandError> {
    let document = context.session().editor().document();
    let parent = link(document, object, "parent");
    let group = parent.filter(|&parent| is_test_group(document, parent));
    let Some(group) = group else {
        return Ok(());
    };
    let parent = link(document, group, "parent");
    let links = [relink(context, object, parent)];
    context.edit(|edit| apply_links(edit, &links))
}

/// Moves `object`, which fills `bounds`, by the first of `shifts`, puts a linked copy at each of
/// the others, gives each its time and tag, and groups each with its tag.
fn add(
    context: &mut CommandContext<'_>,
    object: ObjectId,
    plate_id: ObjectId,
    steps: Steps,
    tags: &[Tag],
    bounds: Box3,
    shifts: &[DVec3],
) -> Result<(), CommandError> {
    set_free(context, object)?;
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
    // The copies and groups go under the parent of the model.
    let parent = link(context.session().editor().document(), object, "parent");
    let passed = parent.map(|parent| context.shapes().passed_frame(parent));
    context.edit(|edit| {
        let mut copies = vec![object];
        copies.extend(duplicate(edit, &plan)?);
        for (at, ((copy, tag), &shift)) in copies.into_iter().zip(tags).zip(shifts).enumerate() {
            let exposure = Value::Number {
                value: steps.of_copy(at),
                unit: Unit::Second,
            };
            for model in models_under(edit.document(), &[copy]) {
                edit.set(model, &name("exposure"), exposure.clone())?;
            }
            // The tag mesh stands where the model stood, so the copy's shift moves it along.
            let by = tag.in_front_of(bounds) + shift;
            let made = add_tag(edit, tag, plate_id, by)?;
            edit.set(made, &name("exposure"), exposure)?;
            if parent.is_some() {
                let offset = kept_offset(passed, DAffine3::IDENTITY);
                edit.set(made, &name("offset"), offset)?;
            }
            let moved = Box3 {
                min: bounds.min + shift,
                max: bounds.max + shift,
            };
            let tag_box = Box3 {
                min: tag.bounds.min + by,
                max: tag.bounds.max + by,
            };
            let centre = moved.union(tag_box).centre();
            let pivot = passed.map_or(centre, |passed| passed.inverse().transform_point3(centre));
            add_group(edit, &tag.group, [copy, made], parent, plate_id, pivot)?;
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

/// Puts `members`, which are under `parent`, into a new group under it. The group has no offset and
/// no move of its own, so its members stay where they are.
fn add_group(
    edit: &mut Transaction<'_>,
    title: &str,
    members: [ObjectId; 2],
    parent: Option<ObjectId>,
    plate_id: ObjectId,
    pivot: DVec3,
) -> Result<(), CommandError> {
    let kind = KindId::parse(GROUP).expect("a built-in kind id is valid");
    let values = ParamValues::from([
        (name("name"), Value::Text(title.to_owned())),
        (name("parent"), Value::Ref(parent)),
        (name("plate"), Value::Ref(Some(plate_id))),
        (name("pivot"), Value::Point3(pivot)),
    ]);
    let group = edit.insert(&kind, values)?;
    for member in members {
        edit.set(member, &name("parent"), Value::Ref(Some(group)))?;
    }
    Ok(())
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
            "Shortest time",
            seconds(0.1, LONGEST_FIRST_S),
            None,
            "How long each normal layer of the first copy is lit.",
        ),
        setting(
            "step",
            "Time step",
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
