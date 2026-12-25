// SPDX-License-Identifier: AGPL-3.0-only
//! The commands that change supports by hand, choose them and step through the islands.
//!
//! A hand edit is an item of an Edit supports step. A command that records one first tries it on a
//! worker on the supports as they are, so that one that cannot be done is refused with its reason.

use std::sync::Arc;

use glam::{DVec3, Vec3};
use vulcan_geom::surface::SurfaceCache;
use vulcan_geom::{Spot, placed_bounds};
use vulcan_graph::built_in_name as name;
use vulcan_graph::copies;
use vulcan_graph::scene::{self, EDIT_SUPPORTS, MODEL, SUPPORTS};
use vulcan_graph::{
    Bodies, Body, ChoiceOption, Document, Item, KindId, Message, ObjectId, ParamDef, ParamType,
    ParamValues, QualifiedName, Unit, Value,
};
use vulcan_ops::edit_supports::try_edit;
use vulcan_ops::supports::{model_parts, support_type};
use vulcan_profile::Kind;
use vulcan_profile::support::rule_items;
use vulcan_support::edit::find_tip;
use vulcan_support::placed::{Clearances, Placed};
use vulcan_support::{Maker, Shape, SupportSet, SupportType};
use vulcan_task::{Queue, TaskContext};

use super::rules::{is_kind, items, known_types, layer_mm, named, push_type};
use crate::command::{command_id, schema, setting};
use crate::engine::Engine;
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

const TEXTS: [(&str, &str); 4] = [
    (SELECT_FIRST, "Select a support first."),
    (TWO, "Select two supports to brace them."),
    (
        NO_MATCH,
        "{lost} of {of} have no matching place on the other side.",
    ),
    (NO_ISLANDS, "The model has no islands."),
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

/// The setting `id` of a rule, which a support added by hand has as a rule's supports do.
fn of_rule(id: &str) -> ParamDef {
    rule_items()
        .first()
        .and_then(|rule| rule.params.get(&name(id)))
        .expect("every kind of rule says what it puts at its spots")
        .clone()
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

/// The Edit supports step that takes the next edit of `model`: its last one, unless a Supports step
/// follows it.
fn open_step(document: &Document, model: ObjectId) -> Option<ObjectId> {
    scene::steps_of(document, model)
        .into_iter()
        .rev()
        .take_while(|&step| !is_kind(document, step, SUPPORTS))
        .find(|&step| is_kind(document, step, EDIT_SUPPORTS))
}

/// The type called `wanted` as a new edit of `model` finds it, and whether the step that takes the
/// edit has to be given a copy of it.
fn type_for(
    document: &Document,
    model: ObjectId,
    wanted: &str,
    library: &SharedLibrary,
) -> Result<(ParamValues, bool), CommandError> {
    let chain = scene::steps_of(document, model);
    let end = open_step(document, model)
        .and_then(|open| chain.iter().position(|&step| step == open))
        .map_or(chain.len(), |at| at + 1);
    let known = known_types(document, &chain[..end]);
    if let Some(item) = named(&known, wanted) {
        return Ok((item.values.clone(), false));
    }
    let mut values = found(&lock(library), Kind::SupportType, wanted)?.values;
    values.insert(name("name"), Value::Text(wanted.to_owned()));
    Ok((values, true))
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
            let [first, second] = spots[..] else {
                return Err(CommandError::Failed(message(TWO)));
            };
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
        let (values, missing) = type_for(document, model, wanted, &shared.library)?;
        if missing {
            copied.push(values);
        }
    }
    let item = edits_ty
        .new_item(&name(kind), &given, &[])
        .map_err(CommandError::Params)?;
    let own = open_step(document, model).map_or(&[][..], |step| items(document, step, "types"));
    let types: Vec<SupportType> = own
        .iter()
        .map(|item| &item.values)
        .chain(&copied)
        .map(support_type)
        .collect();
    let supported = scene::steps_of(document, model)
        .into_iter()
        .any(|step| is_kind(document, step, SUPPORTS));
    // A first added support has no supports to be tried on: the steps that hold it make them.
    let tried = if supported || kind != "add" {
        let bodies = start.shapes.bodies(model, None);
        Some(bodies.map_err(CommandError::Failed)?)
    } else {
        None
    };
    let surfaces = Arc::clone(&shared.surfaces);
    Ok(JobWork {
        kind: JobKind::Edit,
        queue: Queue::LivePreview,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            vulcan_prof::scope!(crate::CMD, "support.try");
            if let Some(bodies) = tried {
                try_edit(&bodies, &item, &types, &surfaces, task)
                    // A cancelled job's error is dropped with it.
                    .map_err(|_| refusal("Stopped.".to_owned()))?
                    .map_err(CommandError::Failed)?;
            }
            let finish: JobFinish = Box::new(move |context| {
                push_edits(context, model, vec![(kind, item.values)], copied)
            });
            Ok(finish)
        }),
    })
}

/// A support to mirror, as the edit that adds its twin needs it.
struct Twin {
    spot: Spot,
    size: String,
    shape: Shape,
    lean_deg: f32,
}

/// What the support of the tip `spot` names is built to.
fn twin_of(set: &SupportSet, spot: Spot) -> Option<Twin> {
    let (tip, _) = find_tip(set, spot)?;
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
    let back = supports.placement.inverse();
    let there = Bodies {
        bodies: bodies
            .bodies
            .iter()
            .map(|body| Body {
                placement: back * body.placement,
                ..body.clone()
            })
            .collect(),
        supports: bodies.supports.clone(),
        frame: back * bodies.frame,
    };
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
        .filter_map(|spot| twin_of(&supports.set, spot))
        .collect();
    let mut types = Vec::with_capacity(twins.len());
    for twin in &twins {
        types.push(type_for(document, model, &twin.size, library)?);
    }
    let across_x = !matches!(
        params.get(&name("across")),
        Some(Value::Choice(across)) if across == "front_back"
    );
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
            for ((twin, place), (values, missing)) in twins.into_iter().zip(places).zip(types) {
                let Some(place) = place else {
                    continue;
                };
                if missing {
                    copied.push(values);
                }
                let shape = match twin.shape {
                    Shape::Vertical => "vertical",
                    Shape::Angled => "angled",
                    Shape::Tree => "tree",
                };
                let lean = Value::Number {
                    value: f64::from(twin.lean_deg).to_radians(),
                    unit: Unit::Radian,
                };
                adds.push((
                    "add",
                    ParamValues::from([
                        (name("spot"), spot_value(place)),
                        (name("type"), Value::Text(twin.size)),
                        (name("shape"), Value::Choice(shape.to_owned())),
                        (name("lean"), lean),
                    ]),
                ));
            }
            let lost = of - adds.len();
            let finish: JobFinish = Box::new(move |context| {
                if lost > 0 {
                    let count = |count: usize| Value::Int(count as i64);
                    context.say(
                        message(NO_MATCH)
                            .with_arg(name("lost"), count(lost))
                            .with_arg(name("of"), count(of)),
                    );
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
        })
    }

    /// The spot of the tip that `spot` names among the supports that come in.
    fn named_before(&self, spot: Spot) -> Option<Spot> {
        tip_spot(self.before.as_ref()?, spot)
    }

    /// The spot of the tip that `spot` names, among the supports that come in or, for one that an
    /// earlier edit of the step made, among those the step gives.
    fn found(&self, spot: Spot) -> Spot {
        self.named_before(spot)
            .or_else(|| tip_spot(self.after.as_ref()?, spot))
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

fn tip_spot(set: &SupportSet, spot: Spot) -> Option<Spot> {
    let (tip, _) = find_tip(set, spot)?;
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
                    ("move_tip", "to") => target.after.as_ref().and_then(|set| tip_spot(set, spot)),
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
    let item = &target.edits[target.at];
    let mut values = item.values.clone();
    let held = |setting: &str| values.get(&name(setting)).and_then(spot_of);
    let lost = |spot: Spot| target.named_before(spot).is_none();
    let setting = match item.kind.as_str() {
        "add" | "move_foot" => "spot",
        "move_tip" if held("spot").is_some_and(lost) => "spot",
        "move_tip" => "to",
        "brace" if held("first").is_some_and(lost) => "first",
        "brace" if held("second").is_some_and(lost) => "second",
        "brace" => "first",
        _ => "spots",
    };
    if setting == "spots" {
        if let Some(Value::List(spots)) = values.get_mut(&name("spots")) {
            let at = spots
                .iter()
                .position(|value| spot_of(value).is_some_and(lost))
                .unwrap_or(0);
            if let Some(value) = spots.get_mut(at) {
                *value = spot_value(new);
            }
        }
    } else {
        values.insert(name(setting), spot_value(new));
    }
    target.store(context, values)
}

/// Looks at the island after, or before, the one gone to last.
fn go_to_island(
    context: &mut CommandContext<'_>,
    params: &ParamValues,
    forward: bool,
) -> Result<(), CommandError> {
    let session = context.session();
    let model = needed_model(session, params)?;
    let islands = session.found_islands();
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
        let islands = model_of(&self.session, settings)
            .and_then(|model| self.checks(model))
            .map(|checks| checks.islands.iter().map(|island| island.at).collect())
            .unwrap_or_default();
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
                .is_some_and(|supports| find_tip(&supports.set, spot).is_some())
        });
    }
}
