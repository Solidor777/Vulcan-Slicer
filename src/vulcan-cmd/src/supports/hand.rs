// SPDX-License-Identifier: AGPL-3.0-only
//! The commands that change supports by hand, choose them and step through the islands.
//!
//! A hand edit is an item of an Edit supports step. A command that records one first tries it on a
//! worker on the supports as they are, so that one that cannot be done is refused with its reason.

use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::surface::SurfaceCache;
use vulcan_geom::{Spot, placed_bounds};
use vulcan_graph::built_in_name as name;
use vulcan_graph::copies;
use vulcan_graph::scene::{self, EDIT_SUPPORTS, MODEL, SUPPORTS};
use vulcan_graph::{
    Bodies, ChoiceOption, Document, Item, KindId, Message, ObjectId, ParamDef, ParamType,
    ParamValues, QualifiedName, Unit, Value,
};
use vulcan_ops::edit_supports::{described, of_rule, try_adds, try_edit};
use vulcan_ops::supports::{model_parts, support_type};
use vulcan_profile::Kind;
use vulcan_support::edit::find_tip;
use vulcan_support::placed::{Clearances, Placed};
use vulcan_support::{EditResult, Maker, Shape, SupportSet, SupportType};
use vulcan_task::{Queue, TaskContext};

use super::rules::{is_kind, items, known_types, layer_mm, named, push_type};
use crate::checks::CheckState;
use crate::command::{command_id, schema, setting};
use crate::engine::Engine;
use crate::objects::is_live;
use crate::profiles::{SharedLibrary, found, lock, refusal};
use crate::steps::register_messages;
use crate::{
    CommandContext, CommandDef, CommandError, CommandId, JobFinish, JobKind, JobStart, JobWork,
    KeyChord, Registrar, RegistryError, Session, SupportSelection,
};

/// The workspace in which the keys of these commands work.
const WORKSPACE: &str = "support";

/// How far from the mirrored place the surface may be for a mirrored support, millimetres.
const MIRROR_REACH_MM: f32 = 1.0;

const SELECT_FIRST: &str = "support.select_first";
const TWO: &str = "support.two";
const NO_MATCH: &str = "support.no_match";
const NO_ISLANDS: &str = "support.no_islands";
const NO_ROOM_ACROSS: &str = "support.no_room_across";
const NO_SUPPORTS_CHECKED: &str = "support.no_supports_checked";
const NOT_CHECKED: &str = "support.not_checked";
const CHECK_FAILED: &str = "support.check_failed";

const TEXTS: [(&str, &str); 8] = [
    (SELECT_FIRST, "Select a support first."),
    (TWO, "Select two supports to brace them."),
    (
        NO_MATCH,
        "{lost} of {of} have no matching place on the other side.",
    ),
    (NO_ISLANDS, "The model has no islands."),
    (
        NO_ROOM_ACROSS,
        "{lost} of {of} have no room on the other side.",
    ),
    (
        NO_SUPPORTS_CHECKED,
        "Add supports to have the model checked for islands.",
    ),
    (NOT_CHECKED, "The layers are not checked yet."),
    (CHECK_FAILED, "The layers could not be checked."),
];

/// What the edit commands share.
#[derive(Clone)]
struct Shared {
    /// The saved profiles, which hold the support types.
    library: SharedLibrary,
    /// The surface trees of the meshes that edits were tried on.
    surfaces: Arc<SurfaceCache>,
}

/// Registers the commands and their messages.
pub(super) fn register(
    registrar: &mut Registrar<'_>,
    library: &SharedLibrary,
) -> Result<(), RegistryError> {
    register_messages(registrar, &TEXTS)?;
    let shared = Shared {
        library: SharedLibrary::clone(library),
        surfaces: Arc::default(),
    };
    let key = |text| KeyChord::parse(text).expect("a built-in shortcut is valid");

    let select = CommandDef::new(command_id("support.select"), "Select supports", select);
    registrar.command(
        select
            .with_params(schema(vec![model(), spots()]))
            .internal(),
    )?;

    let edits: [(&str, &str, &str, Vec<ParamDef>); 6] = [
        (
            "support.place",
            "Add support",
            "add",
            vec![
                model(),
                spot("spot", "Place", "Where the tip touches the model."),
                of_rule("type"),
                of_rule("shape"),
                of_rule("lean"),
            ],
        ),
        (
            "support.remove",
            "Remove supports",
            "remove",
            vec![model(), spots()],
        ),
        (
            "support.move_tip",
            "Move tip",
            "move_tip",
            vec![model(), tip(), spot("to", "To", "Where the tip goes.")],
        ),
        (
            "support.move_foot",
            "Move foot",
            "move_foot",
            vec![
                model(),
                tip(),
                setting(
                    "to",
                    "To",
                    ParamType::Point3,
                    None,
                    "Where the foot goes, in the coordinates of the model as imported.",
                ),
            ],
        ),
        (
            "support.set_type",
            "Set support type",
            "set_type",
            vec![model(), spots(), of_rule("type")],
        ),
        (
            "support.brace",
            "Brace supports",
            "brace",
            vec![model(), spots()],
        ),
    ];
    for (id, label, kind, settings) in edits {
        let shared = shared.clone();
        let mut command = CommandDef::job(command_id(id), label, move |start, params| {
            record(start, params, kind, &shared)
        })
        .with_params(schema(settings));
        command = match kind {
            "remove" => needs_selection(command).with_shortcut(key("Delete")),
            "brace" => needs_selection(command).with_shortcut(key("B")),
            "set_type" => needs_selection(command).internal(),
            _ => command.internal(),
        };
        registrar.command(command.with_shortcut_workspace(WORKSPACE))?;
    }

    let across = ["left_right", "front_back"]
        .map(|id| ChoiceOption {
            id: id.to_owned(),
            label: id.replace('_', " "),
        })
        .to_vec();
    let across = setting(
        "across",
        "Across",
        ParamType::Choice { options: across },
        Some(Value::Choice("left_right".to_owned())),
        "Which way the other side is.",
    );
    let surfaces = Arc::clone(&shared.surfaces);
    let library = SharedLibrary::clone(&shared.library);
    let mirror = CommandDef::job(
        command_id("support.mirror"),
        "Mirror supports",
        move |start, params| mirror(start, params, &library, &surfaces),
    );
    registrar.command(
        needs_selection(mirror.with_params(schema(vec![model(), spots(), across])))
            .with_shortcut(key("M"))
            .with_shortcut_workspace(WORKSPACE),
    )?;

    let item = || {
        let ty = ParamType::Int {
            min: 1,
            max: i64::MAX,
        };
        setting("item", "Edit", ty, None, "The number of the hand edit.")
    };
    let step = || {
        let ty = ParamType::Ref {
            kinds: Vec::new(),
            optional: false,
        };
        setting("step", "Step", ty, None, "The Edit supports step.")
    };
    let re_place = CommandDef::new(command_id("support.re_place"), "Re-place support", re_place);
    let place = spot("spot", "Place", "Where the edit is to be done.");
    registrar.command(
        re_place
            .with_params(schema(vec![step(), item(), place]))
            .internal(),
    )?;
    let confirm = CommandDef::new(command_id("support.confirm"), "Confirm support", confirm);
    registrar.command(confirm.with_params(schema(vec![step(), item()])).internal())?;

    let remove_lost = CommandDef::new(
        command_id("support.remove_lost"),
        "Remove lost edit",
        remove_lost,
    );
    registrar.command(
        remove_lost
            .with_params(schema(vec![step(), item()]))
            .internal(),
    )?;

    let islands = [
        ("support.next_island", "Next island", "N", true),
        (
            "support.previous_island",
            "Previous island",
            "Shift+N",
            false,
        ),
    ];
    for (id, label, chord, forward) in islands {
        let command = CommandDef::new(command_id(id), label, move |context, params| {
            go_to_island(context, params, forward)
        });
        registrar.command(
            command
                .with_params(schema(vec![model()]))
                .with_shortcut(key(chord))
                .with_shortcut_workspace(WORKSPACE),
        )?;
    }
    Ok(())
}

/// `command`, off while no support is chosen or given.
fn needs_selection(command: CommandDef) -> CommandDef {
    let reason = QualifiedName::parse(SELECT_FIRST).expect("a built-in message key is valid");
    command.with_enabled_because(
        |session, given| {
            matches!(given.get(&name("spots")), Some(Value::List(spots)) if !spots.is_empty())
                || !session.supports().spots.is_empty()
        },
        reason,
    )
}

/// The `model` setting.
fn model() -> ParamDef {
    let ty = ParamType::Ref {
        kinds: vec![KindId::parse(MODEL).expect("a built-in kind id is valid")],
        optional: true,
    };
    let help = "The model; empty for the selected one.";
    setting("model", "Model", ty, Some(Value::Ref(None)), help)
}

/// The `spots` setting.
fn spots() -> ParamDef {
    let ty = ParamType::List {
        item: Box::new(ParamType::Spot),
        min_len: 0,
        max_len: usize::MAX,
    };
    let help = "A tip of each support; empty for the selected supports.";
    let none = Some(Value::List(Vec::new()));
    setting("spots", "Supports", ty, none, help)
}

/// A required spot setting.
fn spot(id: &str, label: &str, help: &str) -> ParamDef {
    setting(id, label, ParamType::Spot, None, help)
}

/// The `spot` setting that names a support.
fn tip() -> ParamDef {
    spot("spot", "Support", "A tip of the support.")
}

fn message(key: &str) -> Message {
    Message::parse(key).expect("a built-in message key is valid")
}

/// The spots the run gives.
fn given_spots(params: &ParamValues) -> Vec<Spot> {
    let Some(Value::List(spots)) = params.get(&name("spots")) else {
        return Vec::new();
    };
    spots.iter().filter_map(spot_of).collect()
}

/// The spot `value` holds.
fn spot_of(value: &Value) -> Option<Spot> {
    match value {
        &Value::Spot { at, facing } => Some(Spot { at, facing }),
        _ => None,
    }
}

fn spot_value(spot: Spot) -> Value {
    Value::Spot {
        at: spot.at,
        facing: spot.facing,
    }
}

/// The model a run is about: the one given, else the one of the chosen supports when the run takes
/// those, else the selected one, else the one of the chosen supports.
fn model_of(session: &Session, params: &ParamValues) -> Option<ObjectId> {
    if let Some(&Value::Ref(Some(model))) = params.get(&name("model")) {
        return Some(model);
    }
    let chosen = session.supports();
    let takes_chosen = params.contains_key(&name("spots")) && given_spots(params).is_empty();
    let document = session.editor().document();
    chosen
        .model
        .filter(|_| takes_chosen && !chosen.spots.is_empty())
        .or_else(|| {
            let ids = session.selection().ids().iter().copied();
            ids.into_iter().find(|&id| is_kind(document, id, MODEL))
        })
        .or(chosen.model)
}

/// [`model_of`], refused when there is none.
fn needed_model(session: &Session, params: &ParamValues) -> Result<ObjectId, CommandError> {
    model_of(session, params).ok_or_else(|| CommandError::Failed(message("step.no_model")))
}

/// The spots a run is about: those given, else the chosen ones of `model`.
fn spots_of(session: &Session, params: &ParamValues, model: ObjectId) -> Vec<Spot> {
    let given = given_spots(params);
    let chosen = session.supports();
    if given.is_empty() && chosen.model == Some(model) {
        chosen.spots.clone()
    } else {
        given
    }
}

fn select(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let session = context.session();
    let model = needed_model(session, params)?;
    session.choose_supports(SupportSelection {
        model: Some(model),
        spots: given_spots(params),
    });
    Ok(())
}

/// The setting type of `setting` of the Edit supports step, which knows the kinds of its items.
fn edit_setting(session: &Session, setting: &str) -> ParamType {
    let kind = KindId::parse(EDIT_SUPPORTS).expect("a built-in kind id is valid");
    let catalog = session.editor().catalog();
    catalog
        .kind(&kind)
        .and_then(|kind| kind.params.get(&name(setting)))
        .expect("the Edit supports step has its settings")
        .ty
        .clone()
}

/// The Edit supports step that takes the next edit of `model`: its last one that is neither off
/// nor frozen, unless a Supports step follows it.
fn open_step(document: &Document, model: ObjectId) -> Option<ObjectId> {
    scene::steps_of(document, model)
        .into_iter()
        .rev()
        .take_while(|&step| !is_kind(document, step, SUPPORTS))
        .find(|&step| is_kind(document, step, EDIT_SUPPORTS) && is_live(document, step))
}

/// The type called `wanted` as a new edit of `model` finds it, for the step that takes the edit to
/// keep, so that the edit has its type whatever becomes of the steps before it.
fn type_for(
    document: &Document,
    model: ObjectId,
    wanted: &str,
    library: &SharedLibrary,
) -> Result<ParamValues, CommandError> {
    let chain = scene::steps_of(document, model);
    let end = open_step(document, model)
        .and_then(|open| chain.iter().position(|&step| step == open))
        .map_or(chain.len(), |at| at + 1);
    let known = known_types(document, &chain[..end]);
    if let Some(item) = named(&known, wanted) {
        return Ok(item.values.clone());
    }
    let mut values = found(&lock(library), Kind::SupportType, wanted)?.values;
    values.insert(name("name"), Value::Text(wanted.to_owned()));
    Ok(values)
}

/// The types that an edit of `model` is tried with: those of the step that takes it, then
/// `copied`.
fn tried_types(document: &Document, model: ObjectId, copied: &[ParamValues]) -> Vec<SupportType> {
    let own = open_step(document, model).map_or(&[][..], |step| items(document, step, "types"));
    own.iter()
        .map(|item| &item.values)
        .chain(copied)
        .map(support_type)
        .collect()
}

/// Records the edits `new`, each a kind with its values, for `model` in one history entry, with the
/// steps that are needed to hold them. The step gets a copy of each of the types `copied`.
fn push_edits(
    context: &mut CommandContext<'_>,
    model: ObjectId,
    new: Vec<(&str, ParamValues)>,
    copied: Vec<ParamValues>,
) -> Result<(), CommandError> {
    let edits_ty = edit_setting(context.session(), "edits");
    let types_ty = edit_setting(context.session(), "types");
    context.edit(|edit| {
        let document = edit.document();
        let chain = scene::steps_of(document, model);
        if !chain.iter().any(|&step| is_kind(document, step, SUPPORTS)) {
            let layer = Value::mm(layer_mm(document, model));
            copies::add_supports(edit, model, ParamValues::from([(name("layer"), layer)]))?;
        }
        let step = match open_step(edit.document(), model) {
            Some(step) => step,
            None => {
                let document = edit.document();
                let own = copies::own_place(document, model);
                let after = scene::steps_of(document, model)
                    .into_iter()
                    .rfind(|&step| Some(step) != own);
                let kind = KindId::parse(EDIT_SUPPORTS).expect("a built-in kind id is valid");
                let step = edit.insert(&kind, ParamValues::new())?;
                scene::insert_step(edit, model, step, after)?;
                step
            }
        };
        if !copied.is_empty() {
            let mut types = items(edit.document(), step, "types").to_vec();
            for values in &copied {
                let wanted = match values.get(&name("name")) {
                    Some(Value::Text(wanted)) => wanted.clone(),
                    _ => String::new(),
                };
                if named(&types, &wanted).is_none() {
                    push_type(&mut types, &types_ty, &wanted, values)?;
                }
            }
            edit.set(step, &name("types"), Value::Items(types))?;
        }
        let mut list = items(edit.document(), step, "edits").to_vec();
        for (kind, values) in &new {
            let item = edits_ty
                .new_item(&name(kind), values, &list)
                .map_err(CommandError::Params)?;
            list.push(item);
        }
        edit.set(step, &name("edits"), Value::Items(list))?;
        Ok(())
    })
}

/// The job that records one edit of kind `kind`, when it can be done.
fn record(
    start: &JobStart<'_>,
    params: &ParamValues,
    kind: &'static str,
    shared: &Shared,
) -> Result<JobWork, CommandError> {
    let session = start.session;
    let document = session.editor().document();
    let model = needed_model(session, params)?;
    let edits_ty = edit_setting(session, "edits");

    let mut given = params.clone();
    if params.contains_key(&name("spots")) {
        let spots = spots_of(session, params, model);
        if kind == "brace" {
            let [first, second] = brace_ends(start, model, spots)?;
            given.insert(name("first"), spot_value(first));
            given.insert(name("second"), spot_value(second));
            given.remove(&name("spots"));
        } else {
            let spots = spots.into_iter().map(spot_value).collect();
            given.insert(name("spots"), Value::List(spots));
        }
    }
    given.remove(&name("model"));

    let mut copied = Vec::new();
    if let Some(Value::Text(wanted)) = given.get(&name("type")) {
        copied.push(type_for(document, model, wanted, &shared.library)?);
    }
    let item = edits_ty
        .new_item(&name(kind), &given, &[])
        .map_err(CommandError::Params)?;
    let types = tried_types(document, model, &copied);
    let bodies = start
        .shapes
        .bodies(model, None)
        .map_err(CommandError::Failed)?;
    let surfaces = Arc::clone(&shared.surfaces);
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            vulcan_prof::scope!(crate::CMD, "support.try");
            try_edit(&bodies, &item, &types, &surfaces, task)
                // A cancelled job's error is dropped with it.
                .map_err(|_| refusal("Stopped.".to_owned()))?
                .map_err(CommandError::Failed)?;
            let finish: JobFinish = Box::new(move |context| {
                push_edits(context, model, vec![(kind, item.values)], copied)
            });
            Ok(finish)
        }),
    })
}

/// The two tips a brace ties: `spots` when they are two, else one tip of each of the two trunks
/// that carry them, since a choice of a whole trunk holds all its tips.
fn brace_ends(
    start: &JobStart<'_>,
    model: ObjectId,
    spots: Vec<Spot>,
) -> Result<[Spot; 2], CommandError> {
    if let [first, second] = spots[..] {
        return Ok([first, second]);
    }
    let two = || CommandError::Failed(message(TWO));
    let bodies = start
        .shapes
        .bodies(model, None)
        .map_err(CommandError::Failed)?;
    let set = &bodies.supports.as_ref().ok_or_else(two)?.set;
    let mut ends: Vec<(usize, Spot)> = Vec::new();
    for spot in spots {
        let tree = find_tip(set, spot, &bodies.frame).and_then(|(tip, _)| set.tree_of(tip));
        if let Some(tree) = tree
            && ends.iter().all(|&(held, _)| held != tree)
        {
            ends.push((tree, spot));
        }
    }
    match ends[..] {
        [(_, first), (_, second)] => Ok([first, second]),
        _ => Err(two()),
    }
}

/// A support to mirror, as the edit that adds its twin needs it.
struct Twin {
    spot: Spot,
    size: String,
    shape: Shape,
    lean_deg: f32,
}

/// What the support of the tip `spot` names is built to.
fn twin_of(set: &SupportSet, spot: Spot, frame: &DAffine3) -> Option<Twin> {
    let (tip, _) = find_tip(set, spot, frame)?;
    let tree = &set.trees[set.tree_of(tip)?];
    let node = tree
        .nodes()
        .iter()
        .position(|node| node.point == Some(tip))?;
    let group = &set.groups[usize::from(tree.head_group(node))];
    Some(Twin {
        spot: set.tips[tip].spot,
        size: group.size.name.clone(),
        shape: group.shape,
        lean_deg: group.lean_deg,
    })
}

/// The spots mirrored across the upright plane through the middle of the parts' box, on the
/// surface; none for a spot with no surface there. `bodies` carry supports.
///
/// The box is taken in the coordinates of the description, whose directions are those of the plate
/// before the model's own Place turns it.
fn mirrored(
    bodies: &Bodies,
    spots: &[Spot],
    across_x: bool,
    surfaces: &SurfaceCache,
    task: &TaskContext,
) -> Result<Vec<Option<Spot>>, vulcan_task::Cancelled> {
    let Some(supports) = &bodies.supports else {
        return Ok(vec![None; spots.len()]);
    };
    let there = described(bodies, &supports.placement);
    let model = model_parts(&there, supports.set.base.lift_mm, surfaces, task)?;
    let Some(bounds) = model
        .parts
        .iter()
        .filter_map(|(mesh, _, placement)| placed_bounds(mesh, placement))
        .reduce(vulcan_geom::Box3::union)
    else {
        return Ok(vec![None; spots.len()]);
    };
    let middle = (bounds.min + bounds.max) / 2.0;
    let flip = if across_x {
        DVec3::new(-1.0, 1.0, 1.0)
    } else {
        DVec3::new(1.0, -1.0, 1.0)
    };
    let clearances = Clearances::default();
    let placed = Placed::new(&model, &clearances);
    let twin = |spot: &Spot| {
        let at = model.frame.transform_point3(spot.at);
        let at = middle + (at - middle) * flip;
        // A normal goes by the inverse transpose, which keeps it square to its face.
        let facing = model.frame.matrix3.inverse().transpose() * spot.facing;
        let facing: Vec3 = (facing.normalize_or_zero() * flip).as_vec3();
        let hit = placed.surface_at(at.as_vec3(), Some(facing), MIRROR_REACH_MM)?;
        Some(Spot {
            at: model.frame.inverse().transform_point3(hit.at),
            facing: (model.frame.matrix3.transpose() * hit.normal).normalize_or_zero(),
        })
    };
    Ok(spots.iter().map(twin).collect())
}

/// The job that adds, for each support, one at the mirrored place.
fn mirror(
    start: &JobStart<'_>,
    params: &ParamValues,
    library: &SharedLibrary,
    surfaces: &Arc<SurfaceCache>,
) -> Result<JobWork, CommandError> {
    let session = start.session;
    let document = session.editor().document();
    let model = needed_model(session, params)?;
    let bodies = start
        .shapes
        .bodies(model, None)
        .map_err(CommandError::Failed)?;
    let Some(supports) = &bodies.supports else {
        return Err(CommandError::Failed(message("ops.no_supports_to_edit")));
    };
    let given = spots_of(session, params, model);
    let of = given.len();
    let twins: Vec<Twin> = given
        .into_iter()
        .filter_map(|spot| twin_of(&supports.set, spot, &bodies.frame))
        .collect();
    let mut types = Vec::with_capacity(twins.len());
    for twin in &twins {
        types.push(type_for(document, model, &twin.size, library)?);
    }
    let across_x = !matches!(
        params.get(&name("across")),
        Some(Value::Choice(across)) if across == "front_back"
    );
    let tried = tried_types(document, model, &types);
    let edits_ty = edit_setting(session, "edits");
    let surfaces = Arc::clone(surfaces);
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            vulcan_prof::scope!(crate::CMD, "support.mirror");
            let spots: Vec<Spot> = twins.iter().map(|twin| twin.spot).collect();
            let places = mirrored(&bodies, &spots, across_x, &surfaces, task)
                // A cancelled job's error is dropped with it.
                .map_err(|_| refusal("Stopped.".to_owned()))?;
            let mut adds = Vec::new();
            let mut copied = Vec::new();
            let mut items: Vec<Item> = Vec::new();
            for ((twin, place), values) in twins.into_iter().zip(places).zip(types) {
                let Some(place) = place else {
                    continue;
                };
                copied.push(values);
                let shape = match twin.shape {
                    Shape::Vertical => "vertical",
                    Shape::Angled => "angled",
                    Shape::Tree => "tree",
                };
                let lean = Value::Number {
                    value: f64::from(twin.lean_deg).to_radians(),
                    unit: Unit::Radian,
                };
                let values = ParamValues::from([
                    (name("spot"), spot_value(place)),
                    (name("type"), Value::Text(twin.size)),
                    (name("shape"), Value::Choice(shape.to_owned())),
                    (name("lean"), lean),
                ]);
                let item = edits_ty
                    .new_item(&name("add"), &values, &items)
                    .map_err(CommandError::Params)?;
                items.push(item);
                adds.push(("add", values));
            }
            let stand = try_adds(&bodies, &items, &tried, &surfaces, task)
                // A cancelled job's error is dropped with it.
                .map_err(|_| refusal("Stopped.".to_owned()))?
                .map_err(CommandError::Failed)?;
            let unmatched = of - adds.len();
            let mut stand = stand.into_iter();
            adds.retain(|_| stand.next() == Some(true));
            let crowded = of - unmatched - adds.len();
            let finish: JobFinish = Box::new(move |context| {
                let count = |count: usize| Value::Int(count as i64);
                for (key, lost) in [(NO_MATCH, unmatched), (NO_ROOM_ACROSS, crowded)] {
                    if lost > 0 {
                        context.say(
                            message(key)
                                .with_arg(name("lost"), count(lost))
                                .with_arg(name("of"), count(of)),
                        );
                    }
                }
                if adds.is_empty() {
                    return Ok(());
                }
                push_edits(context, model, adds, copied)
            });
            Ok(finish)
        }),
    })
}

/// A hand edit that a command changes.
struct Target {
    step: ObjectId,
    /// The edits of the step.
    edits: Vec<Item>,
    /// Which of them.
    at: usize,
    /// The supports that come into the step.
    before: Option<SupportSet>,
    /// The supports the step gives.
    after: Option<SupportSet>,
    /// Takes imported coordinates to the plate, in millimetres.
    frame: DAffine3,
}

impl Target {
    /// The edit the settings `step` and `item` name.
    fn of(context: &CommandContext<'_>, params: &ParamValues) -> Result<Target, CommandError> {
        let document = context.session().editor().document();
        let step = match params.get(&name("step")) {
            Some(&Value::Ref(Some(step))) => Some(step),
            _ => None,
        }
        .filter(|&step| is_kind(document, step, EDIT_SUPPORTS))
        .ok_or_else(|| refusal("Choose an Edit supports step.".to_owned()))?;
        let number = match params.get(&name("item")) {
            Some(&Value::Int(number)) => number,
            _ => 0,
        };
        let edits = items(document, step, "edits").to_vec();
        let at = edits
            .iter()
            .position(|item| i64::from(item.number) == number)
            .ok_or_else(|| refusal(format!("This list has no item {number}.")))?;
        let kind = KindId::parse(MODEL).expect("a built-in kind id is valid");
        let (model, chain) = document
            .objects_of_kind(&kind)
            .map(|model| (model.id(), scene::steps_of(document, model.id())))
            .find(|(_, chain)| chain.contains(&step))
            .ok_or_else(|| CommandError::Failed(message("step.no_model")))?;
        let supports = |step| {
            let supports = context.shapes().supports(model, Some(step));
            let supports = supports.map_err(CommandError::Failed)?;
            Ok::<_, CommandError>(supports.map(|supports| (*supports.set).clone()))
        };
        let index = chain.iter().position(|&id| id == step).unwrap_or(0);
        let before = match index.checked_sub(1) {
            Some(before) => supports(chain[before])?,
            None => None,
        };
        Ok(Target {
            step,
            edits,
            at,
            before,
            after: supports(step)?,
            frame: context.shapes().frame_before(model, step),
        })
    }

    /// The spot of the tip that `spot` names among the supports that come in.
    fn named_before(&self, spot: Spot) -> Option<Spot> {
        tip_spot(self.before.as_ref()?, spot, &self.frame)
    }

    /// How the step's result says the edit fared.
    fn result(&self) -> Option<&EditResult> {
        let number = self.edits[self.at].number;
        let results = &self.after.as_ref()?.edits;
        results.iter().find(|result| result.edit == number)
    }

    /// The spot of the tip that `spot` names, among the supports that come in or, for one that an
    /// earlier edit of the step made, among those the step gives.
    fn found(&self, spot: Spot) -> Spot {
        self.named_before(spot)
            .or_else(|| tip_spot(self.after.as_ref()?, spot, &self.frame))
            .unwrap_or(spot)
    }

    /// Records `values` in place of those of the edit.
    fn store(
        mut self,
        context: &mut CommandContext<'_>,
        values: ParamValues,
    ) -> Result<(), CommandError> {
        self.edits[self.at].values = values;
        context.edit(|edit| Ok(edit.set(self.step, &name("edits"), Value::Items(self.edits))?))
    }
}

fn tip_spot(set: &SupportSet, spot: Spot, frame: &DAffine3) -> Option<Spot> {
    let (tip, _) = find_tip(set, spot, frame)?;
    Some(set.tips[tip].spot)
}

/// Writes the places that an edit found into it.
fn confirm(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let target = Target::of(context, params)?;
    let item = &target.edits[target.at];
    let number = item.number;
    let mut values = item.values.clone();
    let kind = item.kind.as_str().to_owned();
    for (setting, value) in &mut values {
        let setting = setting.as_str();
        match value {
            Value::List(spots) => {
                for value in spots {
                    if let Some(spot) = spot_of(value) {
                        *value = spot_value(target.found(spot));
                    }
                }
            }
            &mut Value::Spot { at, facing } => {
                let spot = Spot { at, facing };
                let found = match (kind.as_str(), setting) {
                    // The tip this edit added says where it was put.
                    ("add", _) => target.after.as_ref().and_then(|set| {
                        let pass = target.before.as_ref()?.passes;
                        let maker = Maker::Hand { pass, edit: number };
                        let tip = set.tips.iter().find(|tip| tip.maker == maker)?;
                        Some(tip.spot)
                    }),
                    ("move_tip", "to") => target
                        .after
                        .as_ref()
                        .and_then(|set| tip_spot(set, spot, &target.frame)),
                    _ => Some(target.found(spot)),
                };
                *value = spot_value(found.unwrap_or(spot));
            }
            _ => {}
        }
    }
    target.store(context, values)
}

/// Gives an edit that lost its place a new one.
fn re_place(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let target = Target::of(context, params)?;
    let Some(new) = params.get(&name("spot")).and_then(spot_of) else {
        return Ok(());
    };
    // The first part of the edit that was not done.
    let part = target
        .result()
        .and_then(|result| result.lost.first().copied());
    let item = &target.edits[target.at];
    let mut values = item.values.clone();
    let setting = match item.kind.as_str() {
        "add" | "move_foot" => "spot",
        "move_tip" if part == Some(1) => "to",
        "move_tip" => "spot",
        "brace" if part == Some(1) => "second",
        "brace" => "first",
        _ => "spots",
    };
    if setting == "spots" {
        if let Some(Value::List(spots)) = values.get_mut(&name("spots"))
            && let Some(value) = part.and_then(|part| spots.get_mut(part as usize))
        {
            *value = spot_value(new);
        }
    } else {
        values.insert(name(setting), spot_value(new));
    }
    target.store(context, values)
}

/// Takes out of an edit the parts that were not done, and the edit where none of it is left.
fn remove_lost(context: &mut CommandContext<'_>, params: &ParamValues) -> Result<(), CommandError> {
    let mut target = Target::of(context, params)?;
    let Some(result) = target.result().cloned() else {
        return Ok(());
    };
    let item = &mut target.edits[target.at];
    let removal = item.kind.as_str() == "remove";
    let left = match item.values.get_mut(&name("spots")) {
        Some(Value::List(spots)) => {
            let mut parts = 0..;
            spots.retain(|_| {
                parts
                    .next()
                    .is_some_and(|part| !result.lost.contains(&part))
            });
            // What the removal took along is then removed by name.
            if removal {
                spots.extend(result.dropped.iter().copied().map(spot_value));
            }
            !spots.is_empty()
        }
        // An edit of one support, or of a brace's two ends, is done whole or not at all.
        _ => false,
    };
    if !left {
        target.edits.remove(target.at);
    }
    context.edit(|edit| Ok(edit.set(target.step, &name("edits"), Value::Items(target.edits))?))
}

/// Looks at the island after, or before, the one gone to last.
fn go_to_island(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
    forward: bool,
) -> Result<(), CommandError> {
    let session = context.session();
    let model = needed_model(session, params)?;
    let islands = session
        .found_islands()
        .map_err(|why| CommandError::Failed(why.clone()))?;
    let count = islands.len();
    if count == 0 {
        return Err(CommandError::Failed(message(NO_ISLANDS)));
    }
    let index = match session.island() {
        Some((last, index)) if last == model => {
            let step = if forward { 1 } else { count - 1 };
            (index + step) % count
        }
        _ if forward => 0,
        _ => count - 1,
    };
    let at = ParamValues::from([(name("at"), Value::Point3(islands[index]))]);
    session.choose_island((model, index));
    crate::camera::go_to(context, &at)
}

impl Engine {
    /// Gives the session the islands that the command `command` with `settings` steps through.
    pub(crate) fn hand_over_islands(&mut self, command: &CommandId, settings: &ParamValues) {
        if !command.to_string().ends_with("_island") {
            return;
        }
        let checks = model_of(&self.session, settings).and_then(|model| self.checks(model));
        let islands = match checks {
            None => Err(message(NO_SUPPORTS_CHECKED)),
            // Islands found before are stepped through while the layers are checked anew.
            Some(checks) if !checks.islands.is_empty() => {
                Ok(checks.islands.iter().map(|island| island.at).collect())
            }
            Some(checks) => match checks.state {
                CheckState::Ready => Ok(Vec::new()),
                CheckState::Checking { .. } => Err(message(NOT_CHECKED)),
                CheckState::Failed => Err(message(CHECK_FAILED)),
            },
        };
        self.session.set_found_islands(islands);
    }

    /// Takes out of the chosen supports those whose tip the latest supports of their model do not
    /// have.
    pub(crate) fn follow_supports(&mut self) {
        let chosen = self.session.supports();
        let Some(model) = chosen.model.filter(|_| !chosen.spots.is_empty()) else {
            return;
        };
        // While the model is worked out, what was chosen stays.
        let Ok(bodies) = self.evaluator().bodies(model, None) else {
            return;
        };
        self.session.keep_supports(|spot| {
            bodies
                .supports
                .as_ref()
                // A tip near the spot of one that was removed is another support.
                .is_some_and(|supports| {
                    let found = find_tip(&supports.set, spot, &bodies.frame);
                    found.is_some_and(|(tip, _)| supports.set.tips[tip].spot == spot)
                })
        });
    }
}
