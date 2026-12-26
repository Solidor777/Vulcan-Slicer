// SPDX-License-Identifier: AGPL-3.0-only
//! The step that changes the supports under a model by a list of what a person did by hand.

use std::sync::{Arc, LazyLock};

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::anchor::{HELD_MM, REACH_MM};
use vulcan_geom::surface::SurfaceCache;
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::EDIT_SUPPORTS;
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlacementUse, ShapeStep, StepCall, StepError, StepOutput,
    StepType, Work,
};
use vulcan_graph::{
    Bodies, Body, Item, ItemKind, KindId, KindSchema, Message, ParamDef, ParamSchema, ParamType,
    ParamValues, Supports, Value,
};
use vulcan_profile::support::rule_items;
use vulcan_profile::{Kind, fields};
use vulcan_support::edit::{self, Refused};
use vulcan_support::mesher;
use vulcan_support::placed::{Clearances, ModelParts, Placed};
use vulcan_support::{
    EditResult, EditState, Group, LostWhy, Maker, NoStand, Raft, Shape, SupportSet, SupportType,
};
use vulcan_task::{Cancelled, TaskContext};

use crate::supports::{
    NO_SUPPORT_TYPE, add_types, choice, empty_set, finished, items, model_parts, number,
    starting_base, support_type, text,
};

#[cfg(test)]
mod tests;

/// The English text of each message of this module, by key.
pub(crate) const TEXTS: [(&str, &str); 8] = [
    (
        NO_SUPPORTS,
        "The model has no supports, so the hand edits are not done.",
    ),
    (POINT_AT_MODEL, "Point at the model."),
    (NO_SUPPORT_HERE, "No support has a tip here."),
    (NO_ROOM_HERE, "There is no room for a support here."),
    (NO_BRACE_HERE, "No brace fits between these two supports."),
    (FOOT_IN_MODEL, "The foot would stand in the model."),
    (LEANS_TOO_FAR, "This support would lean too far."),
    (STOOD_ON, "Another support stands on this one."),
];

/// The key of the message for edits of a model that has no supports.
pub(crate) const NO_SUPPORTS: &str = "ops.no_supports_to_edit";

/// The key of the message for a spot that is not on the model.
pub(crate) const POINT_AT_MODEL: &str = "ops.point_at_model";

/// The key of the message for a spot that names no support.
pub(crate) const NO_SUPPORT_HERE: &str = "ops.no_support_here";

/// The key of the message for a support that does not fit.
pub(crate) const NO_ROOM_HERE: &str = "ops.no_room_here";

/// The key of the message for two supports that no brace fits between.
pub(crate) const NO_BRACE_HERE: &str = "ops.no_brace_here";

/// The key of the message for a foot that does not fit where it is put.
pub(crate) const FOOT_IN_MODEL: &str = "ops.foot_in_model";

/// The key of the message for a strut or a head that would lean further than it may.
pub(crate) const LEANS_TOO_FAR: &str = "ops.leans_too_far";

/// The key of the message for a change to a support that another stands on.
pub(crate) const STOOD_ON: &str = "ops.stood_on";

/// The most edits a step holds, and the most spots one edit names.
const MOST_EDITS: usize = 100_000;

static SCHEMA: LazyLock<KindSchema> = LazyLock::new(schema);

static INPUTS: LazyLock<[InputDef; 1]> = LazyLock::new(|| {
    [InputDef {
        name: name("input"),
        label: "Input".to_owned(),
        needed: true,
        carries: Carries::Bodies,
        from: InputFrom::Step,
    }]
});

/// The Edit supports step.
///
/// The edits are done from the first to the last on the supports that come in. Each finds the
/// supports it changes by the spots of their tips, so that it follows them when an earlier step
/// changes, also to where a rule now puts them; one that finds nothing changes nothing and is
/// listed as lost.
pub struct EditSupportsStep;

impl StepType for EditSupportsStep {
    fn schema(&self) -> &KindSchema {
        &SCHEMA
    }

    fn version(&self) -> u32 {
        2
    }

    fn inputs(&self) -> &[InputDef] {
        INPUTS.as_slice()
    }

    fn makes(&self) -> Carries {
        Carries::Bodies
    }

    fn work(&self) -> Work<'_> {
        Work::Shape(self)
    }
}

impl ShapeStep for EditSupportsStep {
    fn reads(&self, _: &ParamValues) -> PlacementUse {
        PlacementUse::TurnScaleHeight
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let input = call.inputs[0]
            .as_ref()
            .expect("a step runs only with its needed inputs");
        edited(input, call.settings, call.surfaces, call.context)
    }
}

/// What the step makes of `input` with `settings`.
fn edited(
    input: &Bodies,
    settings: &ParamValues,
    surfaces: &SurfaceCache,
    task: &TaskContext,
) -> Result<StepOutput, StepError> {
    let edits: Vec<&Item> = items(settings, "edits")
        .iter()
        .filter(|item| item.on)
        .collect();
    let mut set = match &input.supports {
        Some(supports) => supports.set.moved(&supports.placement),
        None if edits.is_empty() => {
            return Ok(StepOutput {
                bodies: Bodies {
                    spare: Vec::new(),
                    ..input.clone()
                },
                facts: "no supports".to_owned(),
                warnings: Vec::new(),
                places: Vec::new(),
            });
        }
        None => {
            let mut base = starting_base();
            // Only an added support asks for the model to be held off the plate.
            if !edits.iter().any(|item| item.kind.as_str() == "add") {
                base.lift_mm = 0.0;
                base.raft = Raft::None;
            }
            empty_set(base)
        }
    };
    let model = model_parts(input, set.base.lift_mm, surfaces, task)?;
    let own: Vec<SupportType> = items(settings, "types")
        .iter()
        .map(|item| support_type(&item.values))
        .collect();
    let pass = begin(&mut set, &own);
    let clearances = Clearances::default();
    let placed = Placed::new(&model, &clearances);
    // The spots the edits so far chose for a tip, also those of an edit that is off or lost.
    let mut chosen = Vec::new();
    for item in items(settings, "edits") {
        if item.on {
            task.check()?;
            let applied = Hand {
                set: &mut set,
                model: &model,
                placed: &placed,
                chosen: Some(&chosen),
                pass,
                task,
            }
            .apply(item)?
            .map_err(StepError::Failed)?;
            set.edits.push(applied.result(item.number));
        }
        match item.kind.as_str() {
            "add" => chosen.push(spot(&item.values, "spot")),
            "move_tip" => chosen.push(spot(&item.values, "to")),
            _ => {}
        }
    }
    finished(input, &model, set, task)
}

/// Makes `set`, as it came in, ready for edits by a step whose own types are `own`, and answers
/// how many support steps ran before this one. A name is looked up in the types that came in
/// first, then in the step's own.
fn begin(set: &mut SupportSet, own: &[SupportType]) -> u16 {
    let pass = set.passes;
    set.passes += 1;
    set.rules.clear();
    set.edits.clear();
    add_types(set, own.iter().cloned());
    pass
}

/// The one support that an edit changes, meshed, to be shown before the edit is made.
#[derive(Debug, Clone, PartialEq)]
pub struct Tried {
    /// The supports the edit changes, in the coordinates of their description: after the edit,
    /// and for a removal as they are before it.
    pub tree_mesh: Mesh,
    /// Takes the mesh's coordinates to the plate, in millimetres.
    pub placement: DAffine3,
}

/// What `edit` would do to the supports of `bodies`, with the types of the step that would hold it
/// in `types`; why not, where nothing of it can be done. `bodies` stay as they are.
pub fn try_edit(
    bodies: &Bodies,
    edit: &Item,
    types: &[SupportType],
    surfaces: &SurfaceCache,
    task: &TaskContext,
) -> Result<Result<Tried, Message>, Cancelled> {
    let supports = match &bodies.supports {
        Some(supports) => supports.clone(),
        // A support can be added to a model that has none.
        None if edit.kind.as_str() == "add" => Supports {
            set: Arc::new(empty_set(starting_base())),
            placement: DAffine3::IDENTITY,
        },
        None => return Ok(Err(message(NO_SUPPORTS))),
    };
    let there = described(bodies, &supports.placement);
    let model = model_parts(&there, supports.set.base.lift_mm, surfaces, task)?;
    let mut set = (*supports.set).clone();
    let pass = begin(&mut set, types);
    let before = set.clone();
    let clearances = Clearances::default();
    let placed = Placed::new(&model, &clearances);
    let applied = Hand {
        set: &mut set,
        model: &model,
        placed: &placed,
        // A new edit names a support where it stands.
        chosen: None,
        pass,
        task,
    }
    .apply(edit)?;
    let applied = match applied {
        Ok(applied) => applied,
        Err(why) => return Ok(Err(why)),
    };
    if applied.changed.is_empty()
        && let Some(&(_, why)) = applied.failed.first()
    {
        return Ok(Err(message(why.key(edit.kind.as_str()))));
    }
    // A removed support is no longer there after the edit.
    let mut shown = if edit.kind.as_str() == "remove" {
        before
    } else {
        set
    };
    shown
        .trees
        .retain(|tree| tree.points().any(|tip| applied.changed.contains(&tip)));
    shown.drop_unused();
    let tree_mesh = mesher::mesh_without_raft(&mut shown, &placed, task)?;
    Ok(Ok(Tried {
        tree_mesh,
        placement: supports.placement,
    }))
}

/// `bodies` in the coordinates of the description of their supports, which `placement` takes to
/// the plate. The step works in those, so an edit tried there fares as it will in the step.
pub fn described(bodies: &Bodies, placement: &DAffine3) -> Bodies {
    let back = placement.inverse();
    Bodies {
        bodies: bodies
            .bodies
            .iter()
            .map(|body| Body {
                placement: back * body.placement,
                ..body.clone()
            })
            .collect(),
        spare: Vec::new(),
        supports: bodies.supports.clone(),
        frame: back * bodies.frame,
    }
}

/// Which of the edits `adds`, taken one after another on the supports of `bodies` with the types of
/// the step that would hold them in `types`, find room for their support.
pub fn try_adds(
    bodies: &Bodies,
    adds: &[Item],
    types: &[SupportType],
    surfaces: &SurfaceCache,
    task: &TaskContext,
) -> Result<Result<Vec<bool>, Message>, Cancelled> {
    let Some(supports) = &bodies.supports else {
        return Ok(Err(message(NO_SUPPORTS)));
    };
    let there = described(bodies, &supports.placement);
    let model = model_parts(&there, supports.set.base.lift_mm, surfaces, task)?;
    let mut set = (*supports.set).clone();
    let pass = begin(&mut set, types);
    let clearances = Clearances::default();
    let placed = Placed::new(&model, &clearances);
    let mut stand = Vec::with_capacity(adds.len());
    for add in adds {
        task.check()?;
        let applied = Hand {
            set: &mut set,
            model: &model,
            placed: &placed,
            chosen: None,
            pass,
            task,
        }
        .apply(add)?;
        match applied {
            Ok(applied) => stand.push(applied.failed.is_empty()),
            Err(why) => return Ok(Err(why)),
        }
    }
    Ok(Ok(stand))
}

/// Why an edit, or a part of it, is not done.
#[derive(Debug, Clone, Copy)]
enum Fault {
    /// No support has a tip at the spot.
    NoSupport,
    /// The change is refused.
    Refused(Refused),
}

impl Fault {
    /// What the set keeps of the reason.
    fn lost(self) -> LostWhy {
        match self {
            Fault::NoSupport => LostWhy::NoSupport,
            Fault::Refused(Refused::NoSurface) => LostWhy::NoSurface,
            Fault::Refused(
                Refused::NoRoom | Refused::Carries | Refused::TooSteep | Refused::BelowTheTip,
            ) => LostWhy::NoRoom,
        }
    }

    /// The key of the message that tells a person why an edit of kind `kind` is not made.
    fn key(self, kind: &str) -> &'static str {
        match self {
            Fault::NoSupport => NO_SUPPORT_HERE,
            Fault::Refused(Refused::NoSurface) => POINT_AT_MODEL,
            Fault::Refused(Refused::NoRoom) if kind == "move_foot" => FOOT_IN_MODEL,
            Fault::Refused(Refused::NoRoom | Refused::BelowTheTip) if kind == "brace" => {
                NO_BRACE_HERE
            }
            Fault::Refused(Refused::NoRoom | Refused::BelowTheTip) => NO_ROOM_HERE,
            Fault::Refused(Refused::TooSteep) => LEANS_TOO_FAR,
            Fault::Refused(Refused::Carries) => STOOD_ON,
        }
    }
}

/// What became of one edit.
struct Applied {
    /// The tips whose supports were changed; for a removal, as they were numbered before it.
    changed: Vec<usize>,
    /// How far from where it was put the edit was done, mm.
    off_mm: f64,
    /// How many parts the edit has.
    of: u32,
    /// Each part that was not done, by its place in the edit, and why.
    failed: Vec<(u32, Fault)>,
    /// The tips each part names, by the place of the part.
    named: Vec<(u32, usize)>,
    /// The spots of the tips found, as they were then, by the place of the part.
    taken: Vec<(u32, Spot)>,
    /// The tips of the supports left with nothing to stand on, and why each found nothing.
    dropped: Vec<(Spot, LostWhy)>,
}

impl Applied {
    /// An edit of one part, done to the support of `tip` `off_mm` from where it was put.
    fn done(tip: usize, off_mm: f64) -> Applied {
        Applied {
            changed: vec![tip],
            off_mm,
            of: 1,
            failed: Vec::new(),
            named: Vec::new(),
            taken: Vec::new(),
            dropped: Vec::new(),
        }
    }

    /// An edit of one part that was not done.
    fn not(why: Fault) -> Applied {
        Applied::not_part(0, why)
    }

    /// An edit not done because its part `part` was not.
    fn not_part(part: u32, why: Fault) -> Applied {
        Applied {
            changed: Vec::new(),
            off_mm: 0.0,
            of: 1,
            failed: vec![(part, why)],
            named: Vec::new(),
            taken: Vec::new(),
            dropped: Vec::new(),
        }
    }

    fn state(&self) -> EditState {
        let failed = self.failed.first().map(|(_, why)| why.lost());
        let dropped = self.dropped.first().map(|&(_, why)| why);
        let gone = self.dropped.len() as u32;
        match failed.or(dropped) {
            Some(why) => EditState::Lost {
                lost: self.failed.len() as u32 + gone,
                of: self.of + gone,
                why,
            },
            None if self.off_mm > HELD_MM => EditState::Moved {
                by_mm: self.off_mm as f32,
            },
            None => EditState::Held,
        }
    }

    /// What the set keeps of how the edit `edit` fared.
    fn result(&self, edit: u32) -> EditResult {
        EditResult {
            edit,
            state: self.state(),
            lost: self.failed.iter().map(|&(part, _)| part).collect(),
            dropped: self.dropped.iter().map(|&(spot, _)| spot).collect(),
            taken: self.taken.clone(),
        }
    }
}

/// The supports an edit is done on, and the model under them.
struct Hand<'a, 'b> {
    set: &'a mut SupportSet,
    model: &'a ModelParts,
    placed: &'a Placed<'b>,
    /// For an edit kept in the list, which may follow a support that a rule put elsewhere, the
    /// spots that the edits before it chose for a tip.
    chosen: Option<&'a [Spot]>,
    /// The support steps before this one.
    pass: u16,
    task: &'a TaskContext,
}

impl Hand<'_, '_> {
    /// Does the edit of `item`. The message is why the edit cannot be read at all.
    fn apply(&mut self, item: &Item) -> Result<Result<Applied, Message>, Cancelled> {
        let values = &item.values;
        let applied = match item.kind.as_str() {
            "add" => return self.add(item),
            "remove" => self.remove(&spots(values))?,
            "move_tip" => self.move_tip(spot(values, "spot"), spot(values, "to")),
            "move_foot" => self.move_foot(spot(values, "spot"), point(values, "to")),
            "set_type" => match self.size(values) {
                Ok(size) => self.set_type(&spots(values), &size),
                Err(why) => return Ok(Err(why)),
            },
            "brace" => self.brace([spot(values, "first"), spot(values, "second")]),
            _ => unreachable!("a list of edits holds only the kinds of edit"),
        };
        Ok(Ok(applied))
    }

    fn add(&mut self, item: &Item) -> Result<Result<Applied, Message>, Cancelled> {
        let values = &item.values;
        let size = match self.size(values) {
            Ok(size) => size,
            Err(why) => return Ok(Err(why)),
        };
        let spot = spot(values, "spot");
        let Some(off_mm) = self.off_surface(spot) else {
            let gone = Fault::Refused(Refused::NoSurface);
            return Ok(Ok(Applied::not(gone)));
        };
        let group = Group {
            size,
            shape: match choice(values, "shape") {
                "vertical" => Shape::Vertical,
                "angled" => Shape::Angled,
                _ => Shape::Tree,
            },
            lean_deg: number(values, "lean").to_degrees() as f32,
            spacing_mm: spacing_mm(),
        };
        let maker = Maker::Hand {
            pass: self.pass,
            edit: item.number,
        };
        let added = edit::add(
            self.set,
            spot,
            group,
            maker,
            self.model,
            self.placed,
            self.task,
        )?;
        Ok(Ok(match added {
            Ok(tip) => Applied::done(tip, off_mm),
            Err(why) => Applied::not(Fault::Refused(why)),
        }))
    }

    fn remove(&mut self, spots: &[Spot]) -> Result<Applied, Cancelled> {
        let mut applied = self.found(spots);
        let tips = self.set.tips.clone();
        // A support that stood on a removed one and finds no stand of its own goes with it.
        for gone in edit::remove(self.set, &applied.changed, self.placed, self.task)? {
            let why = match gone.why {
                NoStand::NoSurface => LostWhy::NoSurface,
                NoStand::NoRoom | NoStand::NothingBelow => LostWhy::NoRoom,
            };
            let maker = tips.iter().find(|tip| tip.spot == gone.spot);
            // An edit of this step that added it is the one not done.
            let added = match maker.map(|tip| tip.maker) {
                Some(Maker::Hand { pass, edit }) if pass == self.pass => {
                    self.set.edits.iter_mut().find(|add| add.edit == edit)
                }
                _ => None,
            };
            match added {
                Some(add) => {
                    add.state = EditState::Lost {
                        lost: 1,
                        of: 1,
                        why,
                    };
                    add.lost = vec![0];
                }
                None => applied.dropped.push((gone.spot, why)),
            }
        }
        Ok(applied)
    }

    fn set_type(&mut self, spots: &[Spot], size: &SupportType) -> Applied {
        let mut applied = self.found(spots);
        let refused = edit::set_type(self.set, &applied.changed, size, self.placed);
        for (tip, why) in refused {
            applied.changed.retain(|&named| named != tip);
            let parts = applied.named.iter().filter(|&&(_, named)| named == tip);
            let why = Fault::Refused(why);
            applied.failed.extend(parts.map(|&(part, _)| (part, why)));
        }
        applied
    }

    fn move_tip(&mut self, spot: Spot, to: Spot) -> Applied {
        let (tip, off_mm) = match self.tip(spot) {
            Ok(found) => found,
            Err(why) => return Applied::not(why),
        };
        let Some(to_off_mm) = self.off_surface(to) else {
            return Applied::not_part(1, Fault::Refused(Refused::NoSurface));
        };
        let taken = self.set.tips[tip].spot;
        match edit::move_tip(self.set, tip, to, self.model, self.placed) {
            Ok(()) => Applied {
                taken: vec![(0, taken)],
                ..Applied::done(tip, off_mm.max(to_off_mm))
            },
            Err(why) => Applied::not_part(1, Fault::Refused(why)),
        }
    }

    fn move_foot(&mut self, spot: Spot, to: DVec3) -> Applied {
        let (tip, off_mm) = match self.tip(spot) {
            Ok(found) => found,
            Err(why) => return Applied::not(why),
        };
        let to = self.model.frame.transform_point3(to).as_vec3().truncate();
        match edit::move_foot(self.set, tip, to, self.placed) {
            Ok(()) => Applied {
                taken: vec![(0, self.set.tips[tip].spot)],
                ..Applied::done(tip, off_mm)
            },
            Err(why) => Applied::not(Fault::Refused(why)),
        }
    }

    fn brace(&mut self, spots: [Spot; 2]) -> Applied {
        let mut applied = self.found(&spots);
        // A brace needs both its ends.
        applied.of = 2;
        if !applied.failed.is_empty() {
            applied.changed.clear();
            return applied;
        }
        // Both spots can name the one tip that is there.
        let first = applied.changed[0];
        let second = *applied.changed.last().unwrap_or(&first);
        if let Err(why) = edit::brace(self.set, first, second, self.placed) {
            applied.changed.clear();
            let why = Fault::Refused(why);
            applied.failed = vec![(0, why), (1, why)];
        }
        applied
    }

    /// The tips `spots` name, each once, with the farthest of them and why each of the others
    /// names none.
    fn found(&self, spots: &[Spot]) -> Applied {
        let mut applied = Applied {
            changed: Vec::new(),
            off_mm: 0.0,
            of: spots.len() as u32,
            failed: Vec::new(),
            named: Vec::new(),
            taken: Vec::new(),
            dropped: Vec::new(),
        };
        for (part, &spot) in (0..).zip(spots) {
            match self.tip(spot) {
                Ok((tip, off_mm)) => {
                    applied.named.push((part, tip));
                    applied.taken.push((part, self.set.tips[tip].spot));
                    applied.off_mm = applied.off_mm.max(off_mm);
                    if !applied.changed.contains(&tip) {
                        applied.changed.push(tip);
                    }
                }
                Err(why) => applied.failed.push((part, why)),
            }
        }
        applied
    }

    /// The tip `spot` names and how far off it is, mm.
    fn tip(&self, spot: Spot) -> Result<(usize, f64), Fault> {
        let frame = &self.model.frame;
        let found = match self.chosen {
            Some(chosen) => edit::follow_tip(self.set, spot, chosen, frame),
            None => edit::find_tip(self.set, spot, frame),
        };
        found.ok_or_else(|| match self.off_surface(spot) {
            Some(_) => Fault::NoSupport,
            None => Fault::Refused(Refused::NoSurface),
        })
    }

    /// How far `spot` is from the surface point it names, mm; `None` where the model has no
    /// surface within reach that faces as it does.
    fn off_surface(&self, spot: Spot) -> Option<f64> {
        let near: Vec3 = self.model.frame.transform_point3(spot.at).as_vec3();
        // A normal goes by the inverse transpose, which keeps it square to its face.
        let facing = self.model.frame.matrix3.inverse().transpose() * spot.facing;
        let facing = facing.normalize_or_zero().as_vec3();
        let hit = self
            .placed
            .surface_at(near, Some(facing), REACH_MM as f32, Some(spot.origin))?;
        Some(hit.distance_mm)
    }

    /// The support type the edit of `values` names.
    fn size(&self, values: &ParamValues) -> Result<SupportType, Message> {
        let wanted = text(values, "type");
        let found = self.set.types.iter().find(|size| size.name == wanted);
        found.cloned().ok_or_else(|| {
            message(NO_SUPPORT_TYPE).with_arg(name("name"), Value::Text(wanted.to_owned()))
        })
    }
}

fn message(key: &str) -> Message {
    Message::parse(key).expect("a built-in message key is valid")
}

/// The spot the setting `setting` holds.
fn spot(values: &ParamValues, setting: &str) -> Spot {
    match values.get(&name(setting)) {
        Some(&Value::Spot { at, facing, origin }) => Spot { at, facing, origin },
        _ => unreachable!("`{setting}` is a spot that is always held"),
    }
}

/// The spots of an edit of several.
fn spots(values: &ParamValues) -> Vec<Spot> {
    let Some(Value::List(spots)) = values.get(&name("spots")) else {
        unreachable!("`spots` is a list that is always held");
    };
    spots
        .iter()
        .map(|value| match value {
            &Value::Spot { at, facing, origin } => Spot { at, facing, origin },
            _ => unreachable!("a list of spots holds only spots"),
        })
        .collect()
}

/// The point the setting `setting` holds.
fn point(values: &ParamValues, setting: &str) -> DVec3 {
    match values.get(&name(setting)) {
        Some(&Value::Point3(point)) => point,
        _ => unreachable!("`{setting}` is a point that is always held"),
    }
}

/// The setting `setting` of a rule, which a support added by hand has as a rule's supports do.
pub fn of_rule(setting: &str) -> ParamDef {
    rule_items()
        .first()
        .and_then(|rule| rule.params.get(&name(setting)))
        .expect("every kind of rule says what it puts at its spots")
        .clone()
}

/// The spacing of the group of an added support, mm: the one a new rule starts with.
fn spacing_mm() -> f32 {
    match of_rule("spacing").default {
        Some(Value::Number { value, .. }) => value as f32,
        _ => unreachable!("a rule's spacing starts at a number"),
    }
}

/// The settings of the step's own.
fn schema() -> KindSchema {
    let def = |id: &str, label: &str, ty, default, help: &str| ParamDef {
        name: name(id),
        label: label.to_owned(),
        ty,
        default,
        help: help.to_owned(),
    };
    let at = |id: &str, label: &str, help: &str| def(id, label, ParamType::Spot, None, help);
    let several = || {
        let ty = ParamType::List {
            item: Box::new(ParamType::Spot),
            min_len: 0,
            max_len: MOST_EDITS,
        };
        let help = "A tip of each support the edit changes.";
        def("spots", "Supports", ty, None, help)
    };
    let tip = || at("spot", "Support", "A tip of the support the edit changes.");
    let kind = |id: &str, label: &str, params: Vec<ParamDef>| ItemKind {
        id: name(id),
        label: label.to_owned(),
        params: ParamSchema::new(params).expect("the settings of an edit are valid"),
    };
    let kinds = vec![
        kind(
            "add",
            "Add",
            vec![
                at("spot", "Place", "Where the tip touches the model."),
                of_rule("type"),
                of_rule("shape"),
                of_rule("lean"),
            ],
        ),
        kind("remove", "Remove", vec![several()]),
        kind(
            "move_tip",
            "Move tip",
            vec![tip(), at("to", "To", "Where the tip goes.")],
        ),
        kind(
            "move_foot",
            "Move foot",
            vec![
                tip(),
                def(
                    "to",
                    "To",
                    ParamType::Point3,
                    None,
                    "Where the foot goes, in the coordinates of the model as imported.",
                ),
            ],
        ),
        kind("set_type", "Set type", vec![several(), of_rule("type")]),
        kind(
            "brace",
            "Brace",
            vec![
                at("first", "First support", "A tip of one support to tie."),
                at("second", "Second support", "A tip of the other."),
            ],
        ),
    ];
    let edits = ParamType::Items {
        kinds,
        max_len: MOST_EDITS,
    };
    let types = fields(Kind::SupportRules)
        .iter()
        .find(|field| field.def.name.as_str() == "types")
        .expect("a rule list holds types")
        .def
        .clone();
    let params = ParamSchema::new(vec![
        def(
            "edits",
            "Hand edits",
            edits,
            Some(Value::Items(Vec::new())),
            "What was done by hand, taken from the first to the last.",
        ),
        types,
    ])
    .expect("the Edit supports schema is valid");
    KindSchema {
        id: KindId::parse(EDIT_SUPPORTS).expect("a built-in kind id is valid"),
        label: "Edit supports".to_owned(),
        params,
    }
}
