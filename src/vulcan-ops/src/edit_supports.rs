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
use vulcan_support::fins;
use vulcan_support::mesher;
use vulcan_support::placed::{Clearances, ModelParts, Obstacle, Placed};
use vulcan_support::rules;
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
pub(crate) const TEXTS: [(&str, &str); 12] = [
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
    (NO_FIN_HERE, "No fin stands here."),
    (FIN_TOO_SHORT, "The two ends are too close together."),
    (NO_WALL_HERE, "No wall can stand between these two places."),
    (
        RING_FIN,
        "A fin that runs in a ring cannot be moved. Delete it and draw new ones.",
    ),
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

/// The key of the message for two ends that name no fin.
pub(crate) const NO_FIN_HERE: &str = "ops.no_fin_here";

/// The key of the message for a fin whose ends are too near each other.
pub(crate) const FIN_TOO_SHORT: &str = "ops.fin_too_short";

/// The key of the message for a fin that no part of can stand.
pub(crate) const NO_WALL_HERE: &str = "ops.no_wall_here";

/// The key of the message for a move of a fin that runs in a ring.
pub(crate) const RING_FIN: &str = "ops.ring_fin";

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
/// supports it changes by the spots of their tips, and a fin by the spots of its two ends, so that
/// it follows them when an earlier step changes, also to where a rule now puts them; one that finds
/// nothing changes nothing and is listed as lost. Trunks that an edit adds, moves or grows again
/// keep clear of the fins.
pub struct EditSupportsStep;

impl StepType for EditSupportsStep {
    fn schema(&self) -> &KindSchema {
        &SCHEMA
    }

    fn version(&self) -> u32 {
        4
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
            // Only an added support or fin asks for the model to be held off the plate.
            if !edits.iter().any(|item| adds(item)) {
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
    let mut walls = Walls::of(&set, task)?;
    // The tips of rules as they come in: one that an edit moves is a person's own.
    let ruled: Vec<Spot> = set
        .tips
        .iter()
        .filter(|tip| matches!(tip.maker, Maker::Rule { .. }))
        .map(|tip| tip.spot)
        .collect();
    // What the edits so far chose, also those of an edit that is off or lost.
    let mut chosen = Chosen::default();
    for item in items(settings, "edits") {
        if item.on {
            task.check()?;
            let applied = Hand {
                set: &mut set,
                model: &model,
                walls: &mut walls,
                chosen: Some(&chosen),
                pass,
                task,
            }
            .apply(item)?
            .map_err(StepError::Failed)?;
            set.edits.push(applied.result(item.number));
        }
        let values = &item.values;
        match item.kind.as_str() {
            "add" => chosen.tips.push(spot(values, "spot")),
            "move_tip" => chosen.tips.push(spot(values, "to")),
            "add_fin" => chosen.fins.push(ends(values, ["first", "second"])),
            "move_fin" => chosen.fins.push(ends(values, ["to_first", "to_second"])),
            _ => {}
        }
    }
    let doubled = rules::held_by_hand(&set, &ruled);
    if !doubled.is_empty() {
        Hand {
            set: &mut set,
            model: &model,
            walls: &mut walls,
            chosen: None,
            pass,
            task,
        }
        .remove(&doubled, &[])?;
    }
    finished(input, &model, set, task)
}

/// Whether `edit` puts in a support or a fin of its own.
fn adds(edit: &Item) -> bool {
    matches!(edit.kind.as_str(), "add" | "add_fin")
}

/// The walls of the fins of a set, which the trees keep clear of, and the answers about free room
/// given beside them.
struct Walls {
    obstacle: Option<Obstacle>,
    clearances: Clearances,
}

impl Walls {
    fn of(set: &SupportSet, task: &TaskContext) -> Result<Walls, Cancelled> {
        Ok(Walls {
            obstacle: fins::walls(set, task)?,
            clearances: Clearances::default(),
        })
    }

    /// `model` with the walls beside it.
    fn placed<'a>(&'a self, model: &'a ModelParts) -> Placed<'a> {
        let placed = Placed::new(model, &self.clearances);
        match &self.obstacle {
            Some(walls) => placed.beside(walls),
            None => placed,
        }
    }
}

/// The places that the edits of a list chose.
#[derive(Default)]
struct Chosen {
    /// The spots of the tips they added or moved.
    tips: Vec<Spot>,
    /// The ends of the fins they drew or moved.
    fins: Vec<[Spot; 2]>,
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

/// What one edit changes, meshed, to be shown before the edit is made.
#[derive(Debug, Clone, PartialEq)]
pub struct Tried {
    /// The supports and fins the edit changes, in the coordinates of their description: after the
    /// edit, and for a removal as they are before it.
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
        // A support or a fin can be added to a model that has none.
        None if adds(edit) => Supports {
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
    let mut walls = Walls::of(&set, task)?;
    let applied = Hand {
        set: &mut set,
        model: &model,
        walls: &mut walls,
        // A new edit names a support or a fin where it stands.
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
        && applied.fins.is_empty()
        && let Some(&(_, why)) = applied.failed.first()
    {
        return Ok(Err(message(why.key(edit.kind.as_str()))));
    }
    // What is removed is no longer there after the edit.
    let mut shown = if edit.kind.as_str() == "remove" {
        before
    } else {
        set
    };
    shown
        .trees
        .retain(|tree| tree.points().any(|tip| applied.changed.contains(&tip)));
    let mut fins = 0..;
    shown
        .fins
        .retain(|_| fins.next().is_some_and(|fin| applied.fins.contains(&fin)));
    shown.drop_unused();
    let tree_mesh = mesher::mesh_without_raft(&mut shown, &walls.placed(&model), task)?;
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
/// the step that would hold them in `types`, find room for their support or fin.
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
    let mut walls = Walls::of(&set, task)?;
    let mut stand = Vec::with_capacity(adds.len());
    for add in adds {
        task.check()?;
        let applied = Hand {
            set: &mut set,
            model: &model,
            walls: &mut walls,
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
    /// No fin has its ends at the two spots.
    NoFin,
    /// No part of a fin can stand.
    NoWall,
    /// The change is refused.
    Refused(Refused),
}

impl Fault {
    /// Why a change to a fin that is refused for `why` is not made.
    fn of_fin(why: Refused) -> Fault {
        match why {
            Refused::NoRoom => Fault::NoWall,
            why => Fault::Refused(why),
        }
    }

    /// What the set keeps of the reason.
    fn lost(self) -> LostWhy {
        match self {
            Fault::NoSupport | Fault::NoFin => LostWhy::NoSupport,
            Fault::NoWall => LostWhy::NoRoom,
            Fault::Refused(Refused::NoSurface) => LostWhy::NoSurface,
            Fault::Refused(
                Refused::NoRoom
                | Refused::Carries
                | Refused::TooSteep
                | Refused::BelowTheTip
                | Refused::TooShort
                | Refused::Ring,
            ) => LostWhy::NoRoom,
        }
    }

    /// The key of the message that tells a person why an edit of kind `kind` is not made.
    fn key(self, kind: &str) -> &'static str {
        match self {
            Fault::NoSupport => NO_SUPPORT_HERE,
            Fault::NoFin => NO_FIN_HERE,
            Fault::NoWall => NO_WALL_HERE,
            Fault::Refused(Refused::TooShort) => FIN_TOO_SHORT,
            Fault::Refused(Refused::Ring) => RING_FIN,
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
    /// The fins that were changed; for a removal, as they were numbered before it.
    fins: Vec<usize>,
    /// How far from where it was put the edit was done, mm.
    off_mm: f64,
    /// How many parts the edit has.
    of: u32,
    /// Each part that was not done, by its place in the edit, and why.
    failed: Vec<(u32, Fault)>,
    /// The tips each part names, by the place of the part.
    named: Vec<(u32, usize)>,
    /// The fins each part names, by the place of the part.
    named_fins: Vec<(u32, usize)>,
    /// The spots of the tips and of the ends of the fins found, as they were then, by the place of
    /// the part; the ends of a fin in the order in which the edit names them.
    taken: Vec<(u32, Spot)>,
    /// The tips of the supports left with nothing to stand on, and why each found nothing.
    dropped: Vec<(Spot, LostWhy)>,
    /// How much of the line of a fin drawn by the edit has no wall, mm.
    missing_mm: f32,
}

impl Applied {
    /// An edit of `of` parts that has changed nothing.
    fn of(of: u32) -> Applied {
        Applied {
            changed: Vec::new(),
            fins: Vec::new(),
            off_mm: 0.0,
            of,
            failed: Vec::new(),
            named: Vec::new(),
            named_fins: Vec::new(),
            taken: Vec::new(),
            dropped: Vec::new(),
            missing_mm: 0.0,
        }
    }

    /// An edit of one part, done to the support of `tip` `off_mm` from where it was put.
    fn done(tip: usize, off_mm: f64) -> Applied {
        Applied {
            changed: vec![tip],
            off_mm,
            ..Applied::of(1)
        }
    }

    /// An edit of one part that was not done.
    fn not(why: Fault) -> Applied {
        Applied::not_part(0, why)
    }

    /// An edit not done because its part `part` was not.
    fn not_part(part: u32, why: Fault) -> Applied {
        Applied {
            failed: vec![(part, why)],
            ..Applied::of(1)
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
            missing_mm: self.missing_mm,
        }
    }
}

/// The supports an edit is done on, and the model under them.
struct Hand<'a> {
    set: &'a mut SupportSet,
    model: &'a ModelParts,
    /// The walls of the fins of the set as it is.
    walls: &'a mut Walls,
    /// For an edit kept in the list, which may follow a support or a fin that a rule put
    /// elsewhere, what the edits before it chose.
    chosen: Option<&'a Chosen>,
    /// The support steps before this one.
    pass: u16,
    task: &'a TaskContext,
}

impl Hand<'_> {
    /// Does the edit of `item`. The message is why the edit cannot be read at all.
    fn apply(&mut self, item: &Item) -> Result<Result<Applied, Message>, Cancelled> {
        let values = &item.values;
        let applied = match item.kind.as_str() {
            "add" => return self.add(item),
            "add_fin" => return self.add_fin(item),
            "move_fin" => self.move_fin(
                ends(values, ["first", "second"]),
                ends(values, ["to_first", "to_second"]),
            )?,
            "remove" => self.remove(&spots(values), &fin_ends(values))?,
            "move_tip" => self.move_tip(spot(values, "spot"), spot(values, "to")),
            "move_foot" => self.move_foot(spot(values, "spot"), point(values, "to")),
            "set_type" => match self.size(values) {
                Ok(size) => self.set_type(&spots(values), &fin_ends(values), &size)?,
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
        let placed = self.walls.placed(self.model);
        let added = edit::add(self.set, spot, group, maker, self.model, &placed, self.task)?;
        Ok(Ok(match added {
            Ok(tip) => Applied::done(tip, off_mm),
            Err(why) => Applied::not(Fault::Refused(why)),
        }))
    }

    // A fin is drawn against the model alone, not beside the walls: those hold the fin's own old
    // wall, which would stand in its way, and the other fins are kept from as walls that stand.

    /// Draws a fin. Its parts are its two ends.
    fn add_fin(&mut self, item: &Item) -> Result<Result<Applied, Message>, Cancelled> {
        let values = &item.values;
        let size = match self.size(values) {
            Ok(size) => size,
            Err(why) => return Ok(Err(why)),
        };
        let ends = ends(values, ["first", "second"]);
        let off = ends.map(|end| self.off_surface(end));
        let [Some(first_mm), Some(second_mm)] = off else {
            let gone = Fault::Refused(Refused::NoSurface);
            let failed = (0..).zip(off).filter(|(_, off_mm)| off_mm.is_none());
            return Ok(Ok(Applied {
                failed: failed.map(|(part, _)| (part, gone)).collect(),
                ..Applied::of(2)
            }));
        };
        let group = Group {
            size,
            shape: Shape::Fin,
            lean_deg: rule_start("lean").to_degrees() as f32,
            spacing_mm: spacing_mm(),
        };
        let maker = Maker::Hand {
            pass: self.pass,
            edit: item.number,
        };
        let clearances = Clearances::default();
        let alone = Placed::new(self.model, &clearances);
        let added = edit::add_fin(self.set, ends, group, maker, self.model, &alone);
        Ok(Ok(match added {
            Ok(fin) => {
                *self.walls = Walls::of(self.set, self.task)?;
                Applied {
                    fins: vec![fin],
                    off_mm: first_mm.max(second_mm),
                    missing_mm: self.set.fins[fin].missing_mm,
                    ..Applied::of(2)
                }
            }
            Err(why) => {
                let why = Fault::of_fin(why);
                Applied {
                    failed: vec![(0, why), (1, why)],
                    ..Applied::of(2)
                }
            }
        }))
    }

    /// Draws the fin that `named` names anew between `to`. Its parts are the fin and the two
    /// places it goes to.
    fn move_fin(&mut self, named: [Spot; 2], to: [Spot; 2]) -> Result<Applied, Cancelled> {
        let found = self.fin(named);
        let off = to.map(|end| self.off_surface(end));
        let mut failed = Vec::new();
        if let Err(why) = found {
            failed.push((0, why));
        }
        for (part, off_mm) in (1..).zip(off) {
            if off_mm.is_none() {
                failed.push((part, Fault::Refused(Refused::NoSurface)));
            }
        }
        let (Ok((fin, off_mm)), [Some(first_mm), Some(second_mm)]) = (found, off) else {
            return Ok(Applied {
                failed,
                ..Applied::of(3)
            });
        };
        let held = in_order(self.set.fins[fin].ends, named, &self.model.frame);
        let clearances = Clearances::default();
        let alone = Placed::new(self.model, &clearances);
        if let Err(why) = edit::move_fin(self.set, fin, to, self.model, &alone) {
            let why = Fault::of_fin(why);
            return Ok(Applied {
                failed: vec![(1, why), (2, why)],
                ..Applied::of(3)
            });
        }
        *self.walls = Walls::of(self.set, self.task)?;
        Ok(Applied {
            fins: vec![fin],
            off_mm: off_mm.max(first_mm).max(second_mm),
            taken: held.map(|end| (0, end)).to_vec(),
            missing_mm: self.set.fins[fin].missing_mm,
            ..Applied::of(3)
        })
    }

    fn remove(&mut self, spots: &[Spot], fins: &[[Spot; 2]]) -> Result<Applied, Cancelled> {
        let mut applied = self.found(spots, fins);
        // The fins go first, so that no support is grown again round one of them.
        if !applied.fins.is_empty() {
            edit::remove_fins(self.set, &applied.fins);
            *self.walls = Walls::of(self.set, self.task)?;
        }
        let tips = self.set.tips.clone();
        let placed = self.walls.placed(self.model);
        // A support that stood on a removed one and finds no stand of its own goes with it.
        for gone in edit::remove(self.set, &applied.changed, &placed, self.task)? {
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

    fn set_type(
        &mut self,
        spots: &[Spot],
        fins: &[[Spot; 2]],
        size: &SupportType,
    ) -> Result<Applied, Cancelled> {
        let mut applied = self.found(spots, fins);
        let placed = self.walls.placed(self.model);
        let refused = edit::set_type(self.set, &applied.changed, size, &placed);
        for (tip, why) in refused {
            applied.changed.retain(|&named| named != tip);
            let parts = applied.named.iter().filter(|&&(_, named)| named == tip);
            let why = Fault::Refused(why);
            applied.failed.extend(parts.map(|&(part, _)| (part, why)));
        }
        let clearances = Clearances::default();
        let alone = Placed::new(self.model, &clearances);
        let before: Vec<f32> = self.set.fins.iter().map(|fin| fin.missing_mm).collect();
        let refused = edit::set_fin_type(self.set, &applied.fins, size, &alone);
        for (fin, why) in refused {
            applied.fins.retain(|&named| named != fin);
            let parts = applied
                .named_fins
                .iter()
                .filter(|&&(_, named)| named == fin);
            let why = Fault::of_fin(why);
            applied.failed.extend(parts.map(|&(part, _)| (part, why)));
        }
        // What a fin lacked before is not this edit's doing.
        let opened = applied
            .fins
            .iter()
            .map(|&fin| self.set.fins[fin].missing_mm - before[fin]);
        applied.missing_mm = opened.fold(0.0, f32::max);
        if !applied.fins.is_empty() {
            *self.walls = Walls::of(self.set, self.task)?;
        }
        Ok(applied)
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
        let placed = self.walls.placed(self.model);
        match edit::move_tip(self.set, tip, to, self.model, &placed) {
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
        let placed = self.walls.placed(self.model);
        match edit::move_foot(self.set, tip, to, &placed) {
            Ok(()) => Applied {
                taken: vec![(0, self.set.tips[tip].spot)],
                ..Applied::done(tip, off_mm)
            },
            Err(why) => Applied::not(Fault::Refused(why)),
        }
    }

    fn brace(&mut self, spots: [Spot; 2]) -> Applied {
        let mut applied = self.found(&spots, &[]);
        // A brace needs both its ends.
        applied.of = 2;
        if !applied.failed.is_empty() {
            applied.changed.clear();
            return applied;
        }
        // Both spots can name the one tip that is there.
        let first = applied.changed[0];
        let second = *applied.changed.last().unwrap_or(&first);
        let placed = self.walls.placed(self.model);
        if let Err(why) = edit::brace(self.set, first, second, &placed) {
            applied.changed.clear();
            let why = Fault::Refused(why);
            applied.failed = vec![(0, why), (1, why)];
        }
        applied
    }

    /// The tips `spots` name and the fins `fins` name, each once, with the farthest of them and
    /// why each of the others names none. The parts are the spots, then the fins.
    fn found(&self, spots: &[Spot], fins: &[[Spot; 2]]) -> Applied {
        let mut applied = Applied::of((spots.len() + fins.len()) as u32);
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
        for (part, &named) in (spots.len() as u32..).zip(fins) {
            match self.fin(named) {
                Ok((fin, off_mm)) => {
                    applied.named_fins.push((part, fin));
                    let held = in_order(self.set.fins[fin].ends, named, &self.model.frame);
                    applied.taken.extend(held.map(|end| (part, end)));
                    applied.off_mm = applied.off_mm.max(off_mm);
                    if !applied.fins.contains(&fin) {
                        applied.fins.push(fin);
                    }
                }
                Err(why) => applied.failed.push((part, why)),
            }
        }
        applied
    }

    /// The fin whose ends `ends` name and how far off the farther one is, mm.
    fn fin(&self, ends: [Spot; 2]) -> Result<(usize, f64), Fault> {
        let frame = &self.model.frame;
        let found = match self.chosen {
            Some(chosen) => edit::follow_fin(self.set, ends, &chosen.fins, frame),
            None => edit::find_fin(self.set, ends, frame),
        };
        found.ok_or_else(|| {
            if ends.iter().all(|&end| self.off_surface(end).is_some()) {
                Fault::NoFin
            } else {
                Fault::Refused(Refused::NoSurface)
            }
        })
    }

    /// The tip `spot` names and how far off it is, mm.
    fn tip(&self, spot: Spot) -> Result<(usize, f64), Fault> {
        let frame = &self.model.frame;
        let found = match self.chosen {
            Some(chosen) => edit::follow_tip(self.set, spot, &chosen.tips, frame),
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
        let placed = self.walls.placed(self.model);
        let hit = placed.surface_at(near, Some(facing), REACH_MM as f32, Some(spot.origin))?;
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

/// The two spots the settings `settings` hold.
fn ends(values: &ParamValues, settings: [&str; 2]) -> [Spot; 2] {
    settings.map(|setting| spot(values, setting))
}

/// `held`, the ends of a fin, in the order in which `named` names them. `frame` takes imported
/// coordinates to millimetres on the plate.
fn in_order(held: [Spot; 2], named: [Spot; 2], frame: &DAffine3) -> [Spot; 2] {
    let apart = |one: Spot, two: Spot| frame.transform_vector3(one.at - two.at).length();
    let straight = apart(held[0], named[0]) + apart(held[1], named[1]);
    if apart(held[1], named[0]) + apart(held[0], named[1]) < straight {
        [held[1], held[0]]
    } else {
        held
    }
}

/// The spots of the supports an edit of several names.
fn spots(values: &ParamValues) -> Vec<Spot> {
    spot_list(values, "spots")
}

/// The ends of the fins an edit of several names, two spots to a fin.
fn fin_ends(values: &ParamValues) -> Vec<[Spot; 2]> {
    spot_list(values, "fins").as_chunks().0.to_vec()
}

/// The spots the list setting `setting` holds.
fn spot_list(values: &ParamValues, setting: &str) -> Vec<Spot> {
    let Some(Value::List(spots)) = values.get(&name(setting)) else {
        unreachable!("`{setting}` is a list that is always held");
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

/// The shape setting of an added support: that of a rule without the fin, which is not put at
/// one place but drawn between two.
pub fn added_shape() -> ParamDef {
    let mut def = of_rule("shape");
    if let ParamType::Choice { options } = &mut def.ty {
        options.retain(|option| option.id != "fin");
    }
    def
}

/// The spacing of the group of an added support, mm: the one a new rule starts with.
fn spacing_mm() -> f32 {
    rule_start("spacing") as f32
}

/// What the number setting `setting` of a rule starts at.
fn rule_start(setting: &str) -> f64 {
    match of_rule(setting).default {
        Some(Value::Number { value, .. }) => value,
        _ => unreachable!("`{setting}` of a rule starts at a number"),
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
    let list = |id: &str, label: &str, help: &str| {
        let ty = ParamType::List {
            item: Box::new(ParamType::Spot),
            min_len: 0,
            max_len: MOST_EDITS,
        };
        def(id, label, ty, Some(Value::List(Vec::new())), help)
    };
    let several = || {
        let help = "A tip of each support the edit changes.";
        list("spots", "Supports", help)
    };
    let of_fins = || {
        let help = "The two ends of each fin the edit changes.";
        list("fins", "Fins", help)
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
                added_shape(),
                of_rule("lean"),
            ],
        ),
        kind(
            "add_fin",
            "Draw fin",
            vec![
                at("first", "First end", "Where the fin begins on the model."),
                at("second", "Second end", "Where the fin ends on the model."),
                of_rule("type"),
            ],
        ),
        kind("remove", "Remove", vec![several(), of_fins()]),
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
        kind(
            "move_fin",
            "Move fin",
            vec![
                at("first", "First end", "One end of the fin the edit changes."),
                at("second", "Second end", "The other end of the fin."),
                at("to_first", "First end to", "Where the first end goes."),
                at("to_second", "Second end to", "Where the second end goes."),
            ],
        ),
        kind(
            "set_type",
            "Set type",
            vec![several(), of_fins(), of_rule("type")],
        ),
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
