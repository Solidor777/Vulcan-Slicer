// SPDX-License-Identifier: AGPL-3.0-only
//! Where each cutter stands to the parts it cuts, kept through a change that is not aimed at it.
//!
//! A Boolean takes the place of its cutter as seen from the first model that holds the step. A
//! command that moves models, or changes which model is first, reads that relation ahead of its
//! edit and puts each cutter back into it afterwards, so that no hole changes by itself.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DAffine3, DMat3, DVec3};
use vulcan_graph::frames::{Frames, turn_angles, turn_matrix, turn_of};
use vulcan_graph::scene::{self, BOOLEAN, MODEL, PLACE};
use vulcan_graph::{
    Document, KindId, Message, ObjectId, QualifiedName, Transaction, Value, copies,
};

use super::lay::HOLES_CHANGED;
use super::place::{self, is_live};
use super::{is_attached, is_kind, link, name, users};
use crate::steps::GraphMod;
use crate::{CommandContext, CommandError};

/// Turns and places this near, in matrix entries and millimetres, are the same.
const SAME: f64 = 1e-6;

/// A Boolean step that names a cutter, and how the cutter stands to it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Cut {
    pub(super) step: ObjectId,
    /// The first model that holds the step.
    pub(super) holder: ObjectId,
    pub(super) stance: Stance,
}

/// How a cutter stands to a part. A scale of the part takes the point the cutter stands at along,
/// as it does the places of attachments, and leaves the cutter's size.
#[derive(Debug, Clone, Copy)]
pub(super) struct Stance {
    /// The turn of the cutter as seen in the part's own axes.
    turn: DMat3,
    /// The cutter's reference point in the part's own coordinates.
    at: DVec3,
}

impl Stance {
    fn of(document: &Document, frames: &Frames, holder: ObjectId, tool: ObjectId) -> Stance {
        let (part, level) = (frames.level(holder), frames.level(tool));
        Stance {
            turn: turn_of(part.matrix3).transpose() * turn_of(level.matrix3),
            at: part
                .inverse()
                .transform_point3(level.transform_point3(reference(document, tool))),
        }
    }

    /// The rigid motion, in plate coordinates below any raise of supports, that gives `tool`
    /// this stance to `holder`. `None` when it has it.
    fn motion(
        self,
        document: &Document,
        frames: &Frames,
        holder: ObjectId,
        tool: ObjectId,
    ) -> Option<DAffine3> {
        let (part, level) = (frames.level(holder), frames.level(tool));
        let at = level.transform_point3(reference(document, tool));
        let turn = turn_of(part.matrix3) * self.turn * turn_of(level.matrix3).transpose();
        let wanted = part.transform_point3(self.at);
        let still = turn.abs_diff_eq(DMat3::IDENTITY, SAME) && wanted.abs_diff_eq(at, SAME);
        (!still).then(|| DAffine3::from_mat3_translation(turn, wanted - turn * at))
    }
}

/// The reference point of `model`, the middle of its imported mesh.
fn reference(document: &Document, model: ObjectId) -> DVec3 {
    match copies::still_place(document, model).get(&name("pivot")) {
        Some(&Value::Point3(point)) => point,
        _ => DVec3::ZERO,
    }
}

/// The cuts of every cutter, in the order of their holders.
#[derive(Debug, Clone, Default)]
pub(crate) struct Cutters(BTreeMap<ObjectId, Vec<Cut>>);

/// The first model that has `step` among its steps.
fn holder(document: &Document, step: ObjectId) -> Option<ObjectId> {
    document
        .objects()
        .filter(|object| is_kind(object, MODEL))
        .map(|object| object.id())
        .find(|&model| scene::steps_of(document, model).contains(&step))
}

/// The cutter that `step` cuts with, when it is a Boolean that is on.
pub(super) fn cutter_of(document: &Document, step: ObjectId) -> Option<ObjectId> {
    let object = document.object(step)?;
    let on = object.value(&name("on")) != Some(&Value::Bool(false));
    (is_kind(object, BOOLEAN) && on)
        .then(|| link(document, step, "with"))
        .flatten()
        .filter(|&tool| document.object(tool).is_some())
}

/// How many cutters stand between `tool` and a model that is none.
fn depth(document: &Document, tool: ObjectId) -> usize {
    std::iter::successors(users(document, tool).next(), |&user| {
        users(document, user).next()
    })
    .count()
}

impl Cutters {
    /// The cuts as the document has them now.
    pub(super) fn of(context: &CommandContext<'_>) -> Cutters {
        let document = context.session().editor().document();
        let mut found = Vec::new();
        let mut seen = BTreeSet::new();
        for model in document.objects().filter(|object| is_kind(object, MODEL)) {
            for step in scene::steps_of(document, model.id()) {
                if let Some(tool) = cutter_of(document, step)
                    && seen.insert(step)
                {
                    found.push((tool, step, model.id()));
                }
            }
        }
        let mut cutters = Cutters::default();
        if found.is_empty() {
            return cutters;
        }
        let frames = Frames::of(document, GraphMod::step_types());
        for (tool, step, holder) in found {
            let stance = Stance::of(document, &frames, holder, tool);
            let cut = Cut {
                step,
                holder,
                stance,
            };
            cutters.add(tool, cut);
        }
        cutters
    }

    /// Whether `tool` stands to the holder of `step` in `other` as it does here.
    pub(super) fn same_cut(&self, other: &Cutters, tool: ObjectId, step: ObjectId) -> bool {
        match (self.stance_of(tool, step), other.stance_of(tool, step)) {
            (Some(a), Some(b)) => a.turn.abs_diff_eq(b.turn, SAME) && a.at.abs_diff_eq(b.at, SAME),
            (a, b) => a.is_none() && b.is_none(),
        }
    }

    /// The cuts whose step and cutter have a new record in `made`, which names it by the old
    /// id, as cuts of the new records.
    pub(super) fn carried(&self, made: &BTreeMap<ObjectId, ObjectId>) -> Cutters {
        let mut carried = Cutters::default();
        for (tool, cuts) in &self.0 {
            let Some(&tool) = made.get(tool) else {
                continue;
            };
            for cut in cuts {
                if let Some(&step) = made.get(&cut.step) {
                    let holder = made.get(&cut.holder).copied().unwrap_or(cut.holder);
                    carried.add(
                        tool,
                        Cut {
                            step,
                            holder,
                            ..*cut
                        },
                    );
                }
            }
        }
        carried
    }

    /// Has [`keep`](Cutters::keep) give `tool` the stance of `cut`.
    pub(super) fn add(&mut self, tool: ObjectId, cut: Cut) {
        self.0.entry(tool).or_default().push(cut);
    }

    /// How `tool` stands to the holder of `step`.
    pub(super) fn stance_of(&self, tool: ObjectId, step: ObjectId) -> Option<Stance> {
        let cuts = self.0.get(&tool)?;
        cuts.iter()
            .find(|cut| cut.step == step)
            .map(|cut| cut.stance)
    }

    /// Puts each cutter that is not among `meant`, the models the person moves, back where it
    /// stood to the first of its parts that is left. A cutter that hung on that part hangs on the
    /// model that now holds the cut. Returns what to tell the person when a cutter that moved
    /// along cuts another part differently.
    pub(super) fn keep(
        &self,
        edit: &mut Transaction<'_>,
        meant: &BTreeSet<ObjectId>,
    ) -> Result<Option<Message>, CommandError> {
        let mut tools: Vec<ObjectId> = self.0.keys().copied().collect();
        tools.sort_by_key(|&tool| depth(edit.document(), tool));
        let mut moved = Vec::new();
        for tool in tools {
            let document = edit.document();
            if meant.contains(&tool) || document.object(tool).is_none() {
                continue;
            }
            let anchor = self.0[&tool].iter().find_map(|cut| {
                (cutter_of(document, cut.step) == Some(tool))
                    .then(|| holder(document, cut.step))
                    .flatten()
                    .map(|now| (cut, now))
            });
            let Some((cut, now)) = anchor else {
                continue;
            };
            if now != cut.holder && link(document, tool, "parent") == Some(cut.holder) {
                edit.set(tool, &name("parent"), Value::Ref(Some(now)))?;
            }
            let document = edit.document();
            // An attached cutter goes where its parent does.
            if is_attached(document, tool) {
                continue;
            }
            let frames = Frames::of(document, GraphMod::step_types());
            if let Some(motion) = cut.stance.motion(document, &frames, now, tool) {
                let raised = frames.end(tool) * frames.level(tool).inverse();
                carry(edit, &frames, tool, raised * motion * raised.inverse())?;
                moved.push(tool);
            }
        }
        Ok(self.changed(edit.document(), &moved))
    }

    /// The message that names the models whose cut with one of `moved` is not what it was.
    fn changed(&self, document: &Document, moved: &[ObjectId]) -> Option<Message> {
        if moved.is_empty() {
            return None;
        }
        let frames = Frames::of(document, GraphMod::step_types());
        let mut models = BTreeSet::new();
        for &tool in moved {
            for cut in &self.0[&tool] {
                let Some(now) = holder(document, cut.step) else {
                    continue;
                };
                if cut.stance.motion(document, &frames, now, tool).is_some() {
                    models.extend(
                        users(document, tool)
                            .filter(|&user| scene::steps_of(document, user).contains(&cut.step)),
                    );
                }
            }
        }
        let names: Vec<&str> = models
            .iter()
            .filter_map(|&id| match document.object(id)?.value(&name("name"))? {
                Value::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        (!names.is_empty()).then(|| {
            let key = QualifiedName::parse(HOLES_CHANGED).expect("a built-in message key is valid");
            Message::new(key).with_arg(name("models"), Value::Text(names.join(", ")))
        })
    }
}

/// Does `change`, which may move `meant`, the models the person changes, and takes the cutters of
/// what moved along. Tells the person where that cuts another part differently.
pub(crate) fn edit_keeping(
    context: &mut CommandContext<'_>,
    meant: &BTreeSet<ObjectId>,
    change: impl FnOnce(&mut Transaction<'_>) -> Result<(), CommandError>,
) -> Result<(), CommandError> {
    let cutters = Cutters::of(context);
    let said = context.edit(|edit| {
        change(edit)?;
        cutters.keep(edit, meant)
    })?;
    if let Some(said) = said {
        context.say(said);
    }
    Ok(())
}

/// Moves `tool` by the rigid motion `by`, in plate coordinates, through its last Place when that
/// is its own and takes changes, and else through a new one.
fn carry(
    edit: &mut Transaction<'_>,
    frames: &Frames,
    tool: ObjectId,
    by: DAffine3,
) -> Result<(), CommandError> {
    let document = edit.document();
    let place_kind = KindId::parse(PLACE).expect("a built-in kind id is valid");
    let place = scene::steps_of(document, tool)
        .last()
        .copied()
        .filter(|&last| {
            is_live(document, last)
                && document
                    .object(last)
                    .is_some_and(|step| *step.kind() == place_kind)
                && !document.objects().any(|other| {
                    is_kind(other, MODEL)
                        && other.id() != tool
                        && scene::steps_of(document, other.id()).contains(&last)
                })
        });
    // The settings are in the coordinates of the tool's parent.
    let start = frames.start(tool);
    let by = start.inverse() * by * start;
    let (frame, values) = match place {
        Some(place) => {
            let object = document.object(place);
            let values = object.map(|step| step.values().clone()).unwrap_or_default();
            (frames.before(tool, place), values)
        }
        None => (frames.end(tool), copies::still_place(document, tool)),
    };
    let vector = |setting: &str| match values.get(&name(setting)) {
        Some(Value::Point3(vector) | Value::Rotation(vector)) => *vector,
        _ => DVec3::ZERO,
    };
    let (pivot, turn) = (vector("pivot"), vector("turn"));
    let at = (start.inverse() * frame).transform_point3(pivot);
    let turn = turn_angles(by.matrix3 * turn_matrix(turn), turn);
    let shift = by.transform_point3(at + vector("move")) - at;
    let values = [
        (name("turn"), Value::Rotation(turn)),
        (name("move"), Value::Point3(shift)),
    ];
    match place {
        Some(place) => {
            for (setting, value) in values {
                edit.set(place, &setting, value)?;
            }
        }
        None => place::append_own(edit, tool, pivot, values.into_iter().collect())?,
    }
    Ok(())
}
