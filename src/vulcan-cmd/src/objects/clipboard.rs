// SPDX-License-Identifier: AGPL-3.0-only
//! Copying, cutting and pasting models and groups, or steps of a model.
//!
//! For models the clip holds records as values, so a paste works after a cut and after later changes of
//! what was copied. Where that is still there and unchanged, the paste is a linked copy; else the
//! records are inserted anew and the pasted models stand alone.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DAffine3, DVec3};
use vulcan_geom::{Box3, INSIDE};
use vulcan_graph::copies::own_place;
use vulcan_graph::frames::size_of;
use vulcan_graph::scene::{self, FOLD, IMPORT, MODEL, OTHER_PIECE, PLACE, SLICE};
use vulcan_graph::{
    Catalog, Document, KindId, Object, ObjectId, ParamType, ParamValues, QualifiedName,
    Transaction, Value,
};

use super::copy::{self, GAP_MM};
use super::cutters::{Cutters, cutter_of, edit_keeping};
use super::object::{Removal, chosen, kept_offset, objects_setting, reference, refusal, topmost};
use super::{command_id, is_attached, model_boxes, name, places, plate_size, schema, users};
use crate::clip::{Clip, Piece, StepClip};
use crate::command::setting;
use crate::shape::{SpareModel, spare_of};
use crate::steps::{GraphMod, default_after, import_middle, model_of_step, references, remove};
use crate::{
    CommandContext, CommandDef, CommandError, KeyChord, MessageDef, Mod, Registrar, RegistryError,
    Selection, Session,
};

#[cfg(test)]
mod tests;

const EMPTY: &str = "clipboard.empty";
const STEPS_STAY: &str = "clipboard.steps_stay";

/// Turns and sizes this near, in matrix entries, are the same.
const SAME: f64 = 1e-6;

/// The records of a clip by the ids they had.
type Records<'a> = BTreeMap<ObjectId, &'a Object>;

/// The record the setting `setting` of `record` points to.
fn target(record: &Object, setting: &str) -> Option<ObjectId> {
    match record.value(&name(setting))? {
        Value::Ref(target) => *target,
        _ => None,
    }
}

/// `node` and everything that moves with it.
fn subtree(document: &Document, node: ObjectId) -> BTreeSet<ObjectId> {
    let mut found = BTreeSet::new();
    let mut waiting = vec![node];
    while let Some(id) = waiting.pop() {
        if found.insert(id) {
            waiting.extend(scene::members(document, Some(id)));
        }
    }
    found
}

/// `node` and everything among `records` that moves with it.
fn held_subtree(records: &Records<'_>, node: ObjectId) -> BTreeSet<ObjectId> {
    let mut found = BTreeSet::from([node]);
    let mut waiting = vec![node];
    while let Some(id) = waiting.pop() {
        for record in records.values() {
            if target(record, "parent") == Some(id) && found.insert(record.id()) {
                waiting.push(record.id());
            }
        }
    }
    found
}

/// The steps of `model`, first to last, as `find` knows them.
fn chain<'a>(find: &impl Fn(ObjectId) -> Option<&'a Object>, model: &Object) -> Vec<&'a Object> {
    let first = target(model, "last").and_then(find);
    let mut steps: Vec<&Object> =
        std::iter::successors(first, |&step| target(step, "input").and_then(find)).collect();
    steps.reverse();
    steps
}

/// The models that the Boolean steps of the models among `nodes` cut with.
fn cutters_of(document: &Document, nodes: &BTreeSet<ObjectId>) -> Vec<ObjectId> {
    nodes
        .iter()
        .flat_map(|&node| scene::steps_of(document, node))
        .filter_map(|step| cutter_of(document, step))
        .collect()
}

/// The records of `nodes`, with all that moves with them or cuts them, as a clip.
fn gather(context: &CommandContext<'_>, nodes: &[ObjectId]) -> Result<Clip, CommandError> {
    let document = context.session().editor().document();
    let top = topmost(document, nodes);
    let mut held = BTreeSet::new();
    let mut waiting = top.clone();
    while let Some(node) = waiting.pop() {
        if !held.contains(&node) {
            let found = subtree(document, node);
            waiting.extend(cutters_of(document, &found));
            held.extend(found);
        }
    }
    let mut ids = held.clone();
    for &node in &held {
        for step in scene::steps_of(document, node) {
            ids.insert(step);
            let fold = document.object(step).and_then(|step| target(step, "fold"));
            ids.extend(fold);
        }
    }
    let records = ids
        .into_iter()
        .filter_map(|id| document.object(id).cloned())
        .collect();
    let starts = held
        .iter()
        .map(|&node| (node, context.shapes().start_frame(node)))
        .collect();
    let mut pieces = Vec::with_capacity(top.len());
    for node in top {
        pieces.push(Piece {
            node,
            bounds: copy::bounds_of(context, node)?,
            attached: is_attached(document, node),
        });
    }
    Ok(Clip::Models {
        pieces,
        records,
        starts,
        cutters: Cutters::of(context),
    })
}

fn copy_to_clip(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
) -> Result<(), CommandError> {
    let steps = references(params, "steps");
    let clip = if steps.is_empty() {
        gather(context, &chosen(context, params)?)?
    } else {
        Clip::Steps(gather_steps(context.session(), steps)?)
    };
    context.session().choose_clip(clip);
    Ok(())
}

/// The steps `ids` name, a fold standing for all its steps.
fn named_steps(document: &Document, ids: &[ObjectId]) -> BTreeSet<ObjectId> {
    let fold = KindId::parse(FOLD).expect("a built-in kind id is valid");
    let mut steps = BTreeSet::new();
    for &id in ids {
        if document
            .object(id)
            .is_some_and(|object| *object.kind() == fold)
        {
            let held = |step: &&Object| target(step, "fold") == Some(id);
            steps.extend(document.objects().filter(held).map(Object::id));
        } else {
            steps.insert(id);
        }
    }
    steps
}

/// Whether `id` is a step that Copy takes: any but Import, Slice and Other piece.
fn is_copied(document: &Document, id: ObjectId) -> bool {
    document.object(id).is_some_and(|object| {
        object.value(&name("on")).is_some()
            && ![IMPORT, SLICE, OTHER_PIECE].contains(&object.kind().to_string().as_str())
    })
}

/// Whether Copy and Cut with the settings `given` take anything of the steps they name; true
/// when they name none.
fn takes_steps(session: &Session, given: &ParamValues) -> bool {
    let ids = references(given, "steps");
    let document = session.editor().document();
    ids.is_empty()
        || named_steps(document, ids)
            .into_iter()
            .any(|step| is_copied(document, step))
}

/// The steps among `ids` that Copy takes, all of one model, in the order of its chain, as a clip.
fn gather_steps(session: &Session, ids: &[ObjectId]) -> Result<StepClip, CommandError> {
    let document = session.editor().document();
    let mut chosen = named_steps(document, ids);
    chosen.retain(|&step| is_copied(document, step));
    let first = *chosen.first().ok_or_else(|| refusal(STEPS_STAY))?;
    let chain = scene::steps_of(document, model_of_step(session, first)?);
    if !chosen.iter().all(|step| chain.contains(step)) {
        return Err(refusal("step.not_in_model"));
    }
    let steps: Vec<Object> = chain
        .iter()
        .filter(|step| chosen.contains(step))
        .filter_map(|&step| document.object(step).cloned())
        .collect();
    let folds: BTreeSet<ObjectId> = steps
        .iter()
        .filter_map(|step| target(step, "fold"))
        .collect();
    let folds = folds
        .into_iter()
        .filter_map(|fold| document.object(fold).cloned())
        .collect();
    Ok(StepClip { steps, folds })
}

/// Copies the named steps to the clip and removes those it took.
fn cut_steps(context: &mut CommandContext<'_>, ids: &[ObjectId]) -> Result<(), CommandError> {
    let copied = gather_steps(context.session(), ids)?;
    let taken = copied.steps.iter().map(Object::id).collect();
    remove(
        context,
        &ParamValues::from([(name("steps"), Value::RefList(taken))]),
    )?;
    context.session().choose_clip(Clip::Steps(copied));
    Ok(())
}

/// The step that pasted steps follow when `step` is chosen: the last of its group when that is
/// folded, else `step` itself.
fn past_fold(session: &Session, model: ObjectId, step: ObjectId) -> ObjectId {
    let document = session.editor().document();
    let fold_of = |step| document.object(step).and_then(|step| target(step, "fold"));
    let Some(fold) = fold_of(step).filter(|fold| !session.open_folds().contains(fold)) else {
        return step;
    };
    let mut chain = scene::steps_of(document, model).into_iter();
    chain
        .rfind(|&held| fold_of(held) == Some(fold))
        .unwrap_or(step)
}

/// Puts the steps of `copied` into a chain: after the step the settings name, else after the
/// selected one, else where `step.add` puts a step of the selected model, and before the own
/// Place of the model. A folded group is followed as a whole.
fn paste_steps(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
    copied: &StepClip,
) -> Result<(), CommandError> {
    let session = context.session();
    let document = session.editor().document();
    let given = match params.get(&name("after")) {
        Some(Value::Ref(step)) => *step,
        _ => None,
    };
    let (model, mut after) = match given.or_else(|| session.selected_step()) {
        Some(step) => {
            let model = model_of_step(session, step)?;
            (model, past_fold(session, model, step))
        }
        None => {
            let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
            let model = session
                .selection()
                .primary()
                .filter(|&id| {
                    document
                        .object(id)
                        .is_some_and(|model| *model.kind() == kind)
                })
                .ok_or_else(|| refusal("step.no_model"))?;
            let kinds = copied.steps.iter().map(Object::kind);
            let shown = session.shown().get(&model).copied();
            let end = default_after(document, model, kinds, shown);
            (model, end.ok_or_else(|| refusal("step.no_model"))?)
        }
    };
    if own_place(document, model) == Some(after) {
        let chain = scene::steps_of(document, model);
        if let Some(&[before, _]) = chain.last_chunk::<2>() {
            after = before;
        }
    }
    let models = KindId::parse(MODEL).expect("a built-in kind id is valid");
    for step in &copied.steps {
        scene::check_add_step(document, step.kind(), Some(after)).map_err(CommandError::Failed)?;
        for value in step.values().values() {
            let Value::Ref(Some(other)) = *value else {
                continue;
            };
            let read = document.object(other);
            if read.is_some_and(|read| *read.kind() == models) {
                scene::check_reads(document, GraphMod::step_types(), model, other)
                    .map_err(CommandError::Failed)?;
            }
        }
    }
    let shown = session.shown().get(&model).copied();
    let mut taken = model_boxes(context, document);
    let spares = copied
        .steps
        .iter()
        .map(|step| spare_of(context, model, step, &mut taken))
        .collect::<Result<Vec<_>, _>>()?;
    let mut pasted = Vec::new();
    edit_keeping(context, &BTreeSet::from([model]), |edit| {
        pasted = insert_steps(edit, model, after, copied, spares)?;
        Ok(())
    })?;
    let last = pasted.last().copied().unwrap_or(after);
    if shown == Some(after) {
        context.show_step(model, Some(last));
    }
    context.select_step(Some(last));
    context.paste_made(pasted);
    Ok(())
}

/// The number that the faces a step makes carry, from its settings `values`; 0 for a step that
/// makes none.
fn mark(values: &ParamValues) -> u32 {
    match values.get(&name("mark")) {
        Some(&Value::Int(mark)) => u32::try_from(mark).unwrap_or(0),
        _ => 0,
    }
}

/// Has the places in `value` that lie on a surface marked with a key of `marks` lie on the
/// surface marked with its value instead.
fn move_places(value: &mut Value, marks: &BTreeMap<u32, u32>) {
    match value {
        Value::Spot { origin, .. } => {
            if let Some(&mark) = marks.get(&(*origin & !INSIDE)) {
                *origin = mark | (*origin & INSIDE);
            }
        }
        Value::List(values) => {
            for value in values {
                move_places(value, marks);
            }
        }
        Value::Items(items) => {
            for value in items.iter_mut().flat_map(|item| item.values.values_mut()) {
                move_places(value, marks);
            }
        }
        _ => {}
    }
}

/// Inserts the steps and folds of `copied` anew behind `after` in the chain of `model`, each
/// with its model of spare pieces from `spares`, and returns the steps in their order. A pasted
/// step is not frozen, turns and scales about the middle of `model`, and has its places on the
/// surfaces of the steps pasted before it.
fn insert_steps(
    edit: &mut Transaction<'_>,
    model: ObjectId,
    after: ObjectId,
    copied: &StepClip,
    spares: Vec<Option<SpareModel>>,
) -> Result<Vec<ObjectId>, CommandError> {
    let middle = import_middle(edit.document(), model);
    // The mark each copied step had, and the one its pasted step has.
    let mut marks = BTreeMap::new();
    let mut folds = BTreeMap::new();
    for fold in &copied.folds {
        let new = edit.insert(fold.kind(), fold.values().clone())?;
        folds.insert(fold.id(), new);
    }
    let mut made = Vec::new();
    let mut last = after;
    for (record, spare) in copied.steps.iter().zip(spares) {
        let mut values = record.values().clone();
        values.retain(|setting, _| {
            setting.as_str() != "frozen" && !setting.as_str().starts_with("kept_")
        });
        if let Some(pivot) = values.get_mut(&name("pivot"))
            && let Some(middle) = &middle
        {
            pivot.clone_from(middle);
        }
        for (setting, value) in &mut values {
            move_places(value, &marks);
            let Value::Ref(Some(to)) = *value else {
                continue;
            };
            if setting.as_str() == "fold" {
                *value = Value::Ref(folds.get(&to).copied());
            } else if setting.as_str() == "input" || edit.document().object(to).is_none() {
                *value = Value::Ref(None);
            }
        }
        values.insert(name("node"), Value::List(Vec::new()));
        // A mark of 0 is replaced by the step's own id.
        if let Some(mark) = values.get_mut(&name("mark")) {
            *mark = Value::Int(0);
        }
        let step = edit.insert(record.kind(), values)?;
        scene::insert_step(edit, model, step, Some(last))?;
        scene::fit_fold(edit, model, step)?;
        if let Some(spare) = spare {
            spare.make(edit, step)?;
        }
        let new = edit
            .document()
            .object(step)
            .map_or(0, |step| mark(step.values()));
        let old = mark(record.values());
        if old != 0 {
            marks.insert(old, new);
        }
        made.push(step);
        last = step;
    }
    scene::remove_empty_folds(edit)?;
    Ok(made)
}

/// Copies the chosen nodes to the clip and removes what it took, but the cutters that cut models
/// which stay.
fn cut(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let steps = references(params, "steps");
    if !steps.is_empty() {
        return cut_steps(context, steps);
    }
    let clip = gather(context, &chosen(context, params)?)?;
    let Clip::Models {
        pieces, records, ..
    } = &clip
    else {
        unreachable!("models are gathered into a clip of models");
    };
    let document = context.session().editor().document();
    let mut gone: BTreeSet<ObjectId> = records
        .iter()
        .map(Object::id)
        .filter(|&id| super::is_node(document, id))
        .collect();
    let chosen: BTreeSet<ObjectId> = pieces
        .iter()
        .flat_map(|piece| subtree(document, piece.node))
        .collect();
    while let Some(kept) = gone.iter().copied().find(|&tool| {
        !chosen.contains(&tool) && users(document, tool).any(|user| !gone.contains(&user))
    }) {
        for node in subtree(document, kept) {
            gone.remove(&node);
        }
    }
    let removal = Removal::of(context, gone.into_iter().collect());
    let said = context.edit(|edit| removal.apply(edit))?;
    if let Some(said) = said {
        context.say(said);
    }
    context.session().choose_clip(clip);
    Ok(())
}

/// The settings of `record` that make its shape and its look, but those named by `but`.
fn settings(record: &Object, but: &[&str]) -> ParamValues {
    let mut values = record.values().clone();
    for setting in but {
        values.remove(&name(setting));
    }
    values
}

/// What of the place of a record counts as part of what it is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Position {
    /// All of it: the record moves with another one of the clip.
    Counts,
    /// Its height and tilt. Where on the plate it stands, and its turn about the vertical, do not:
    /// a linked copy has these for itself.
    OwnIsFree,
    /// None of it: how a cutter stands to its parts is compared on its own.
    Free,
}

/// Takes out of the `move` and `turn` among `values` what `position` does not count.
fn forget(values: &mut ParamValues, position: Position) {
    let keep = match position {
        Position::Counts => return,
        Position::OwnIsFree => [DVec3::Z, DVec3::new(1.0, 1.0, 0.0)],
        Position::Free => [DVec3::ZERO, DVec3::ZERO],
    };
    let [shift, turn] = keep;
    let moved = vector(values, "move") * shift;
    let turned = vector(values, "turn") * turn;
    values.insert(name("move"), Value::Point3(moved));
    values.insert(name("turn"), Value::Rotation(turned));
}

fn vector(values: &ParamValues, setting: &str) -> DVec3 {
    match values.get(&name(setting)) {
        Some(Value::Point3(vector) | Value::Rotation(vector)) => *vector,
        _ => DVec3::ZERO,
    }
}

/// The kind and settings of each step of `model`, with the Place that holds only its position and
/// its turn about the vertical taken into the Place before it. Making a copy of a model splits
/// its last Place in two, which this reads as the one it was. What `position` does not count of
/// where the model stands is left out.
fn shape_of<'a>(
    catalog: &Catalog,
    find: &impl Fn(ObjectId) -> Option<&'a Object>,
    model: &Object,
    position: Position,
) -> Vec<(KindId, ParamValues)> {
    let place = KindId::parse(PLACE).expect("a built-in kind id is valid");
    // Whether the settings but those of `own` are the ones a new Place has.
    let plain = |values: &ParamValues, own: &[&str]| {
        catalog.kind(&place).is_some_and(|kind| {
            kind.params.defs().iter().all(|def| {
                let setting = def.name.as_str();
                own.contains(&setting)
                    || ["input", "node", "fold", "pivot"].contains(&setting)
                    || values.get(&def.name) == def.default.as_ref()
            })
        })
    };
    let on = |(kind, values): &(KindId, ParamValues)| {
        *kind == place && values.get(&name("on")) != Some(&Value::Bool(false))
    };
    let mut steps: Vec<(KindId, ParamValues)> = chain(find, model)
        .into_iter()
        .map(|step| {
            (
                step.kind().clone(),
                settings(step, &["input", "node", "fold"]),
            )
        })
        .collect();
    while let Some((kind, last)) = steps.last() {
        let (turn, shift) = (vector(last, "turn"), vector(last, "move"));
        let flat = turn.x == 0.0 && turn.y == 0.0 && shift.z == 0.0;
        if *kind != place || !flat || !plain(last, &["turn", "move"]) {
            break;
        }
        let Some(before) = steps[..steps.len() - 1].iter().rposition(on) else {
            break;
        };
        steps.pop();
        let values = &mut steps[before].1;
        let turned = vector(values, "turn") + turn;
        let shifted = vector(values, "move") + shift;
        values.insert(name("turn"), Value::Rotation(turned));
        values.insert(name("move"), Value::Point3(shifted));
    }
    match position {
        Position::Counts => {}
        Position::OwnIsFree => {
            if let Some(at) = steps.iter().rposition(on) {
                forget(&mut steps[at].1, position);
            }
        }
        Position::Free => {
            for step in steps.iter_mut().filter(|step| on(step)) {
                forget(&mut step.1, position);
            }
        }
    }
    // A Place left with nothing to do is no part of the shape.
    while steps.last().is_some_and(|(kind, values)| {
        *kind == place
            && vector(values, "turn") == DVec3::ZERO
            && vector(values, "move") == DVec3::ZERO
            && plain(values, &["turn", "move"])
    }) {
        steps.pop();
    }
    steps
}

/// The pieces of a clip that cuts join, and all they are made of.
struct Joined<'a> {
    pieces: Vec<&'a Piece>,
    /// The pieces and the cutters, without what moves with them.
    heads: BTreeSet<ObjectId>,
    /// The models and groups.
    nodes: BTreeSet<ObjectId>,
}

/// `pieces` in sets: two of them are in one set when one cuts the other, or when a cutter cuts
/// both.
fn joined<'a>(records: &Records<'_>, pieces: &'a [Piece]) -> Vec<Joined<'a>> {
    let mut sets: Vec<Joined<'a>> = Vec::new();
    for piece in pieces {
        let mut set = Joined {
            pieces: vec![piece],
            heads: BTreeSet::new(),
            nodes: BTreeSet::new(),
        };
        let mut waiting = vec![piece.node];
        while let Some(node) = waiting.pop() {
            if set.heads.insert(node) {
                let found = held_subtree(records, node);
                waiting.extend(held_cutters(records, &found));
                set.nodes.extend(found);
            }
        }
        for index in (0..sets.len()).rev() {
            if !sets[index].nodes.is_disjoint(&set.nodes) {
                let other = sets.remove(index);
                set.pieces.extend(other.pieces);
                set.heads.extend(other.heads);
                set.nodes.extend(other.nodes);
            }
        }
        sets.push(set);
    }
    sets
}

/// Whether all of `set` is in the project as the clip holds it, but for where it stands on the
/// plate and what it is called: `records`, the frames they started at and the cuts `then`.
/// `now` holds the cuts of the project.
fn unchanged(
    context: &CommandContext<'_>,
    records: &Records<'_>,
    starts: &BTreeMap<ObjectId, DAffine3>,
    (then, now): (&Cutters, &Cutters),
    set: &Joined<'_>,
) -> bool {
    let editor = context.session().editor();
    let (document, catalog) = (editor.document(), editor.catalog());
    let as_it_was = |&head: &ObjectId| {
        if document.object(head).is_none() || subtree(document, head) != held_subtree(records, head)
        {
            return false;
        }
        // The turn and size that a chosen node takes from its group, and the size of a cutter.
        let (was, is) = (
            starts[&head].matrix3,
            context.shapes().start_frame(head).matrix3,
        );
        if set.pieces.iter().any(|piece| piece.node == head) {
            is.abs_diff_eq(was, SAME)
        } else {
            size_of(is).abs_diff_eq(size_of(was), SAME)
        }
    };
    let find_then = |step| records.get(&step).copied();
    let find_now = |step| document.object(step);
    let cutters: BTreeSet<ObjectId> = held_cutters(records, &set.nodes).into_iter().collect();
    set.heads.iter().all(as_it_was)
        && set.nodes.iter().all(|&id| {
            let (Some(&was), Some(is)) = (records.get(&id), document.object(id)) else {
                return false;
            };
            // A linked copy takes these from the original as it is, or is let go of them.
            let mut but = vec!["last", "copy_of", "node"];
            let position = if cutters.contains(&id) {
                Position::Free
            } else if set.heads.contains(&id) {
                Position::OwnIsFree
            } else {
                Position::Counts
            };
            if position != Position::Counts {
                but.extend(["name", "parent", "offset", "attach"]);
            }
            let compared = |record: &Object| {
                let mut values = settings(record, &but);
                if values.contains_key(&name("move")) {
                    forget(&mut values, position);
                }
                values
            };
            compared(was) == compared(is)
                && shape_of(catalog, &find_then, was, position)
                    == shape_of(catalog, &find_now, is, position)
                && chain(&find_then, was).into_iter().all(|step| {
                    target(step, "with").is_none_or(|tool| then.same_cut(now, tool, step.id()))
                })
        })
}

/// The nodes among `records` that cut a model among `nodes`.
fn held_cutters(records: &Records<'_>, nodes: &BTreeSet<ObjectId>) -> Vec<ObjectId> {
    let find = |step| records.get(&step).copied();
    nodes
        .iter()
        .filter_map(|id| records.get(id))
        .flat_map(|model| chain(&find, model))
        .filter_map(|step| target(step, "with"))
        .filter(|tool| records.contains_key(tool))
        .collect()
}

/// The node among `records` that `node` moves with through all its parents, or `node`.
fn root(records: &Records<'_>, mut node: ObjectId) -> ObjectId {
    while let Some(parent) = records
        .get(&node)
        .and_then(|record| target(record, "parent"))
        .filter(|parent| records.contains_key(parent))
    {
        node = parent;
    }
    node
}

/// The records that pieces which stand alone are made of, and where each of them goes.
struct Alone {
    /// The models and groups.
    nodes: BTreeSet<ObjectId>,
    /// For each node that does not move with another, its parent and its offset.
    stands: BTreeMap<ObjectId, (Option<ObjectId>, Value)>,
}

/// Puts each of `sets` at a free place beside the models of `taken`, as one, so that its cuts stay
/// as they were. Each node gets the turn and size it had when it was copied.
fn stand_alone(
    context: &CommandContext<'_>,
    records: &Records<'_>,
    starts: &BTreeMap<ObjectId, DAffine3>,
    sets: &[Joined<'_>],
    taken: &mut Vec<Box3>,
) -> Alone {
    let document = context.session().editor().document();
    let mut alone = Alone {
        nodes: BTreeSet::new(),
        stands: BTreeMap::new(),
    };
    for set in sets {
        let bounds = set
            .pieces
            .iter()
            .filter_map(|piece| piece.bounds)
            .reduce(Box3::union);
        let plate = plate_size(document, set.pieces[0].node);
        let shift = match (bounds, plate) {
            (Some(bounds), Some(plate)) => places(bounds, 1, plate, taken, GAP_MM)[0],
            _ => DVec3::ZERO,
        };
        alone.nodes.extend(&set.nodes);
        for &node in &set.nodes {
            let top = root(records, node);
            let let_go = set
                .pieces
                .iter()
                .any(|piece| piece.node == top && piece.attached);
            let parent = records
                .get(&top)
                .and_then(|record| target(record, "parent"))
                .filter(|&parent| !let_go && document.object(parent).is_some());
            let passed = parent.map(|parent| context.shapes().passed_frame(parent));
            let start = DAffine3::from_translation(shift) * starts[&top];
            alone
                .stands
                .insert(top, (parent, kept_offset(passed, start)));
        }
    }
    alone
}

/// Inserts the records of `alone` anew, links among them included, and returns the new id of each.
fn insert(
    edit: &mut Transaction<'_>,
    records: &Records<'_>,
    alone: &Alone,
) -> Result<BTreeMap<ObjectId, ObjectId>, CommandError> {
    let find = |step| records.get(&step).copied();
    let steps: BTreeMap<ObjectId, &Object> = alone
        .nodes
        .iter()
        .filter_map(|id| records.get(id))
        .flat_map(|model| chain(&find, model))
        .map(|step| (step.id(), step))
        .collect();
    let fold = KindId::parse(FOLD).expect("a built-in kind id is valid");
    let folds = records.values().filter(|record| {
        *record.kind() == fold
            && steps
                .values()
                .any(|step| target(step, "fold") == Some(record.id()))
    });
    let ordered: Vec<&Object> = folds
        .copied()
        .chain(steps.values().copied())
        .chain(alone.nodes.iter().filter_map(|id| records.get(id).copied()))
        .collect();
    let inside: BTreeSet<ObjectId> = ordered.iter().map(|record| record.id()).collect();
    let plate = KindId::parse(scene::PLATE).expect("a built-in kind id is valid");
    let mut made = BTreeMap::new();
    // The first pasted model of each set of copies whose first one is not pasted.
    let mut firsts: BTreeMap<ObjectId, ObjectId> = BTreeMap::new();
    let mut links = Vec::new();
    for record in ordered {
        let mut values = record.values().clone();
        for (setting, value) in &mut values {
            let Value::Ref(Some(to)) = *value else {
                continue;
            };
            if inside.contains(&to) {
                // The steps come before the models, which cannot be made without their last one.
                *value = Value::Ref((setting.as_str() == "last").then(|| made[&to]));
                if setting.as_str() != "last" {
                    links.push((record.id(), setting.clone(), to));
                }
            } else if setting.as_str() == "copy_of" {
                *value = Value::Ref(firsts.get(&to).copied());
            } else if edit.document().object(to).is_none() {
                let other = (setting.as_str() == "plate")
                    .then(|| edit.document().objects_of_kind(&plate).next())
                    .flatten();
                *value = Value::Ref(other.map(Object::id));
            }
        }
        if let Some((parent, offset)) = alone.stands.get(&record.id()) {
            values.insert(name("parent"), Value::Ref(*parent));
            values.insert(name("offset"), offset.clone());
            if parent.is_none() && values.contains_key(&name("attach")) {
                values.insert(name("attach"), Value::Items(Vec::new()));
            }
        }
        if values.contains_key(&name("node")) {
            values.insert(name("node"), Value::List(Vec::new()));
        }
        let new = edit.insert(record.kind(), values)?;
        made.insert(record.id(), new);
        if let Some(first) = target(record, "copy_of").filter(|first| !inside.contains(first)) {
            firsts.entry(first).or_insert(new);
        }
    }
    for (from, setting, to) in links {
        edit.set(made[&from], &setting, Value::Ref(Some(made[&to])))?;
    }
    Ok(made)
}

/// Puts the models of the clip at free places of the plate and selects them, or its steps into a
/// chain.
fn paste(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let (pieces, records, starts, cutters) = match context.session().clip().cloned() {
        Some(Clip::Models {
            pieces,
            records,
            starts,
            cutters,
        }) => (pieces, records, starts, cutters),
        Some(Clip::Steps(copied)) => return paste_steps(context, params, &copied),
        None => return Err(refusal(EMPTY)),
    };
    let records: Records<'_> = records.iter().map(|record| (record.id(), record)).collect();
    let now = Cutters::of(context);
    let (same, changed): (Vec<_>, Vec<_>) = joined(&records, &pieces)
        .into_iter()
        .partition(|set| unchanged(context, &records, &starts, (&cutters, &now), set));
    // In the order they were chosen.
    let linked: Vec<ObjectId> = pieces
        .iter()
        .map(|piece| piece.node)
        .filter(|node| {
            same.iter()
                .any(|set| set.pieces.iter().any(|piece| piece.node == *node))
        })
        .collect();
    let document = context.session().editor().document();
    let mut taken = model_boxes(context, document);
    let copies = copy::plan(context, &linked, 1, &mut taken)?;
    let alone = stand_alone(context, &records, &starts, &changed, &mut taken);
    let (made, said) = context.edit(|edit| {
        let mut made = copy::duplicate(edit, &copies)?;
        let inserted = insert(edit, &records, &alone)?;
        made.extend(
            pieces
                .iter()
                .filter_map(|piece| inserted.get(&piece.node).copied()),
        );
        let said = cutters.carried(&inserted).keep(edit, &BTreeSet::new())?;
        Ok((made, said))
    })?;
    if let Some(said) = said {
        context.say(said);
    }
    context.set_selection(Selection::from_ids(made));
    Ok(())
}

/// Copy, cut and paste.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClipboardMod;

impl Mod for ClipboardMod {
    fn namespace(&self) -> &str {
        "clipboard"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let empty = QualifiedName::parse(EMPTY).expect("a built-in message key is valid");
        registrar.message(MessageDef::new(empty.clone(), "Nothing is copied."))?;
        let stay = QualifiedName::parse(STEPS_STAY).expect("a built-in message key is valid");
        registrar.message(MessageDef::new(
            stay.clone(),
            "These steps cannot be copied.",
        ))?;
        let chord = |text| KeyChord::parse(text).expect("a built-in shortcut is valid");
        let steps = || {
            setting(
                "steps",
                "Steps",
                ParamType::RefList { kinds: Vec::new() },
                Some(Value::RefList(Vec::new())),
                "Steps of one model; empty to take models and groups.",
            )
        };
        registrar.command(
            CommandDef::new(command_id("clipboard.copy"), "Copy", copy_to_clip)
                .with_params(schema(vec![objects_setting(), steps()]))
                .with_shortcut(chord("Mod+C"))
                .with_enabled_because(takes_steps, stay.clone()),
        )?;
        registrar.command(
            CommandDef::new(command_id("clipboard.cut"), "Cut", cut)
                .with_params(schema(vec![objects_setting(), steps()]))
                .with_shortcut(chord("Mod+X"))
                .with_enabled_because(takes_steps, stay),
        )?;
        registrar.command(
            CommandDef::new(command_id("clipboard.paste"), "Paste", paste)
                .with_params(schema(vec![reference(
                    "after",
                    "After",
                    "The step that pasted steps follow; empty for the selected one.",
                )]))
                .with_shortcut(chord("Mod+V"))
                .with_enabled_because(|session, _| session.clip().is_some(), empty),
        )
    }
}
