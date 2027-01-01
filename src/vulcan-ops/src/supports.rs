// SPDX-License-Identifier: AGPL-3.0-only
//! The step that raises a model and puts supports under it by a list of rules.

use std::sync::{Arc, LazyLock};

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::anchor::Surface;
use vulcan_geom::paint::Painted;
use vulcan_geom::skin::{Calm, Skin};
use vulcan_geom::surface::SurfaceCache;
use vulcan_graph::built_in_name as name;
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlaceFound, PlacementUse, ShapeStep, StepCall, StepError,
    StepOutput, StepType, Work,
};
use vulcan_graph::{
    Bodies, Body, BodyRole, ChoiceOption, Item, KindId, KindSchema, Message, ParamDef, ParamSchema,
    ParamType, ParamValues, Supports, Unit, Value,
};
use vulcan_profile::{Kind, fields};
use vulcan_support::find::Where;
use vulcan_support::fins;
use vulcan_support::mesher;
use vulcan_support::placed::{Clearances, ModelParts, Placed};
use vulcan_support::rules::{Rule, Surfaced, run};
use vulcan_support::{Base, Braces, Group, NoStand, Raft, Shape, SupportSet, SupportType};
use vulcan_task::{Cancelled, TaskContext};

use crate::import::grouped;
use crate::paint::{find_on, paint_marks, paint_setting};

#[cfg(test)]
mod tests;

/// The English text of each message of this module, by key.
pub(crate) const TEXTS: [(&str, &str); 8] = [
    (NO_SUPPORT_TYPE, "There is no support type named {name}."),
    (
        RAFT_LEFT_OUT,
        "The raft is left out, because the model rises less than the raft is thick.",
    ),
    (
        UNSUPPORTED[0].1,
        "1 spot could not be supported: no room for a tip.",
    ),
    (
        UNSUPPORTED[0].2,
        "{count} spots could not be supported: no room for a tip.",
    ),
    (
        UNSUPPORTED[1].1,
        "1 spot could not be supported: there is nothing below to stand on.",
    ),
    (
        UNSUPPORTED[1].2,
        "{count} spots could not be supported: there is nothing below to stand on.",
    ),
    (
        UNSUPPORTED[2].1,
        "1 spot could not be supported: the surface is not there.",
    ),
    (
        UNSUPPORTED[2].2,
        "{count} spots could not be supported: the surface is not there.",
    ),
];

/// The key of the message for a rule whose support type is nowhere.
pub(crate) const NO_SUPPORT_TYPE: &str = "ops.no_support_type";

/// The key of the message for a raft that does not fit under the model.
pub(crate) const RAFT_LEFT_OUT: &str = "ops.raft_left_out";

/// The keys of the messages for spots without a support: the reason, then the key for one spot
/// and the key for more.
pub(crate) const UNSUPPORTED: [(NoStand, &str, &str); 3] = [
    (NoStand::NoRoom, "ops.no_room_one", "ops.no_room"),
    (
        NoStand::NothingBelow,
        "ops.nothing_below_one",
        "ops.nothing_below",
    ),
    (NoStand::NoSurface, "ops.no_surface_one", "ops.no_surface"),
];

/// The share of the work that is done when only the mesh is left.
const MESHING: f32 = 0.9;

/// A corner no higher than this rests on the plate, mm: more than rounding moves one.
const ON_PLATE_MM: f64 = 1e-3;

/// How far beyond half a tip's width the skin starts to come back round a tip, mm.
const CALM_MARGIN_MM: f32 = 0.2;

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

/// The Supports step.
///
/// On a model that has supports already it is a further pass: it keeps their tips, adds what its
/// rules find that they do not hold, and takes the lift, the raft, the braces and whether
/// supports may stand on the model from them in place of its own.
pub struct SupportsStep;

impl StepType for SupportsStep {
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

impl ShapeStep for SupportsStep {
    fn reads(&self, _: &ParamValues) -> PlacementUse {
        PlacementUse::TurnScaleHeight
    }

    fn saves(&self) -> bool {
        true
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let input = call.inputs[0]
            .as_ref()
            .expect("a step runs only with its needed inputs");
        let saved = call.saved.map(|saved| saved.set.as_ref());
        support(input, call.settings, saved, call.surfaces, call.context)
    }
}

/// What the step makes of `input` with `settings`; with `saved`, the supports are those and no
/// rule is run.
pub(crate) fn support(
    input: &Bodies,
    settings: &ParamValues,
    saved: Option<&SupportSet>,
    surfaces: &SurfaceCache,
    task: &TaskContext,
) -> Result<StepOutput, StepError> {
    let incoming = input.supports.as_ref();
    let base = saved
        .or_else(|| incoming.map(|supports| supports.set.as_ref()))
        .map_or_else(|| base(settings), |set| set.base);
    let model = model_parts(input, base.lift_mm, surfaces, task)?;
    let (painted, places) = painted(&model, settings, task)?;
    if let Some(set) = saved {
        let output = finished(input, &model, set.clone(), task)?;
        return Ok(StepOutput { places, ..output });
    }
    let mut start = match incoming {
        Some(supports) => supports.set.moved(&supports.placement),
        None => empty_set(base),
    };
    let own = items(settings, "types")
        .iter()
        .map(|item| support_type(&item.values));
    add_types(&mut start, own);
    let rules = items(settings, "rules")
        .iter()
        .filter(|item| item.on)
        .map(|item| rule(item, &start.types))
        .collect::<Result<Vec<_>, _>>()?;
    let layer_mm = number(settings, "layer");
    let surfaced: Vec<Surfaced> = input
        .bodies
        .iter()
        .filter(|body| body.role != BodyRole::Support)
        .zip(painted)
        .map(|(body, paint)| Surfaced {
            skin: body.skin.clone(),
            paint,
        })
        .collect();
    let set = run(&model, &surfaced, &rules, start, layer_mm, task)?;
    let output = finished(input, &model, set, task)?;
    Ok(StepOutput { places, ..output })
}

/// The painted area of each part of `model` by the `paint` of `settings`, in the parts' order, and
/// how each mark fared. A part that takes no tips has none.
fn painted(
    model: &ModelParts,
    settings: &ParamValues,
    task: &TaskContext,
) -> Result<(Vec<Option<Painted>>, Vec<PlaceFound>), Cancelled> {
    let marks = paint_marks(settings);
    let surfaces: Vec<Surface<'_>> = model
        .parts
        .iter()
        .filter(|(.., tips)| *tips)
        .map(|(mesh, tree, ..)| Surface { mesh, tree })
        .collect();
    // The frame turns and scales along the imported axes.
    let frame = model.frame.matrix3;
    let size = DVec3::new(
        frame.x_axis.length(),
        frame.y_axis.length(),
        frame.z_axis.length(),
    );
    let (areas, places) = find_on(&marks, &surfaces, size, task)?;
    let mut areas = areas.into_iter();
    let painted = model
        .parts
        .iter()
        .map(|(.., tips)| if *tips { areas.next() } else { None })
        .collect();
    Ok((painted, places))
}

/// Adds to `set` each type of `own` whose name no type of it has yet.
pub(crate) fn add_types(set: &mut SupportSet, own: impl IntoIterator<Item = SupportType>) {
    for size in own {
        if set.types.iter().all(|known| known.name != size.name) {
            set.types.push(size);
        }
    }
}

/// The bodies of `bodies` that are not supports, as supports meet them, raised by `lift_mm`; tips
/// may stand on the parts among them.
/// Bodies that carry supports have been raised already and stay where they are; the frame, which
/// never holds the lift, is raised in both cases.
pub fn model_parts(
    bodies: &Bodies,
    lift_mm: f32,
    surfaces: &SurfaceCache,
    task: &TaskContext,
) -> Result<ModelParts, Cancelled> {
    let lift = DAffine3::from_translation(DVec3::Z * f64::from(lift_mm));
    let raise = if bodies.supports.is_some() {
        DAffine3::IDENTITY
    } else {
        lift
    };
    let parts = bodies
        .bodies
        .iter()
        .filter(|body| body.role != BodyRole::Support)
        .map(|body| {
            let tree = surfaces.of(&body.mesh, task)?;
            let tips = body.role == BodyRole::Part;
            Ok((Arc::clone(&body.mesh), tree, raise * body.placement, tips))
        })
        .collect::<Result<_, Cancelled>>()?;
    Ok(ModelParts {
        parts,
        frame: lift * bodies.frame,
    })
}

/// The support type of an item of kind `type`.
pub fn support_type(values: &ParamValues) -> SupportType {
    let size = |setting| number(values, setting) as f32;
    let Some(Value::Int(most_tips)) = values.get(&name("most_tips")) else {
        unreachable!("an item holds every setting of its kind");
    };
    SupportType {
        name: text(values, "name").to_owned(),
        tip_mm: size("tip"),
        tip_depth_mm: size("tip_depth"),
        head_mm: size("head"),
        trunk_mm: size("trunk"),
        foot_mm: size("foot"),
        foot_height_mm: size("foot_height"),
        widest_trunk_mm: size("widest_trunk"),
        most_tips: *most_tips as u32,
        distance_mm: size("distance"),
        steepest_lean_deg: number(values, "steepest_lean").to_degrees() as f32,
        small_pillars: values.get(&name("small_pillars")) == Some(&Value::Bool(true)),
        tines: values.get(&name("tines")) == Some(&Value::Bool(true)),
        gap_mm: size("gap"),
        tine_distance_mm: size("tine_distance"),
    }
}

/// The result of the step: the bodies of `input` where `model` has them, each skin fading out round
/// the tips and the contacts of the fins, the supports of `set` meshed as one body, which is there also when there are none, and what a person should know about
/// them. `model` is that of [`model_parts`] of `input`, which also gives the frame.
pub fn finished(
    input: &Bodies,
    model: &ModelParts,
    mut set: SupportSet,
    task: &TaskContext,
) -> Result<StepOutput, StepError> {
    task.set_progress(MESHING);
    let clearances = Clearances::default();
    let walls = fins::walls(&set, task)?;
    let placed = Placed::new(model, &clearances);
    let placed = match &walls {
        Some(walls) => placed.beside(walls),
        None => placed,
    };
    let mesh = mesher::mesh(&mut set, &placed, task)?;
    let facts = facts(set.fins.len(), set.tips.len(), &mesh);
    let warnings = warnings(&set, model);
    let mut bodies: Vec<Body> = input
        .bodies
        .iter()
        .filter(|body| body.role != BodyRole::Support)
        .zip(&model.parts)
        .map(|(body, (_, _, placement, _))| Body {
            placement: *placement,
            skin: body.skin.as_deref().map(|skin| calmed(skin, &set, model)),
            ..body.clone()
        })
        .collect();
    // The description's coordinates are the ones the step works in.
    bodies.push(Body {
        mesh: Arc::new(mesh),
        placement: DAffine3::IDENTITY,
        role: BodyRole::Support,
        skin: None,
    });
    task.set_progress(1.0);
    Ok(StepOutput {
        bodies: Bodies {
            bodies,
            spare: Vec::new(),
            supports: Some(Supports {
                set: Arc::new(set),
                placement: DAffine3::IDENTITY,
            }),
            frame: input.frame,
        },
        facts,
        warnings,
        places: Vec::new(),
    })
}

/// `skin` fading out round each tip of `set` and each place a fin of it holds, the set's
/// description being in the coordinates of `model`.
fn calmed(skin: &Skin, set: &SupportSet, model: &ModelParts) -> Arc<Skin> {
    let back = model.frame.inverse();
    let calm_at = |at: Vec3, group: u16| {
        let tip = back.transform_point3(at.as_dvec3()) * skin.size;
        let size = &set.groups[usize::from(group)].size;
        Calm {
            at: tip.as_vec3(),
            radius_mm: size.tip_mm / 2.0 + CALM_MARGIN_MM,
        }
    };
    let tips = set.trees.iter().flat_map(|tree| {
        tree.nodes()
            .iter()
            .enumerate()
            .filter_map(move |(node, at)| {
                at.point?;
                Some(calm_at(at.position, tree.head_group(node)))
            })
    });
    let held = set
        .fins
        .iter()
        .flat_map(|fin| fins::contacts(fin).map(move |at| calm_at(at, fin.group)));
    let calm = tips.chain(held).collect();
    Arc::new(Skin {
        calm,
        ..skin.clone()
    })
}

/// The volume `mesh` encloses where `placement` puts it, mm3, by the divergence theorem: the
/// signed volumes of the tetrahedra from the origin to each face.
pub fn volume_mm3(mesh: &Mesh, placement: &DAffine3) -> f64 {
    let signed = (0..mesh.faces.len())
        .map(|face| {
            let [a, b, c] = mesh.corners(face).map(|corner| corner.as_dvec3());
            a.dot(b.cross(c)) / 6.0
        })
        // The sum of no numbers is -0, which would show its sign.
        .fold(0.0, |sum, of_face| sum + of_face);
    signed * placement.matrix3.determinant()
}

/// How many fins there are, when there are any, how many supports, one to a tip, and the volume
/// of their mesh.
fn facts(fins: usize, tips: usize, mesh: &Mesh) -> String {
    let mm3 = volume_mm3(mesh, &DAffine3::IDENTITY);
    let fins = match fins {
        0 => String::new(),
        1 => "1 fin, ".to_owned(),
        _ => format!("{} fins, ", grouped(fins as u64)),
    };
    let what = if tips == 1 { "support" } else { "supports" };
    let tips = grouped(tips as u64);
    format!("{fins}{tips} {what}, {:.1} ml", mm3 / 1000.0)
}

/// Whether `model` rests on the plate.
fn stands(model: &ModelParts) -> bool {
    model.parts.iter().any(|(mesh, _, placement, _)| {
        let mut corners = mesh.vertices.iter();
        corners.any(|corner| placement.transform_point3(corner.as_dvec3()).z <= ON_PLATE_MM)
    })
}

/// One warning for each reason a spot got no support, and one for a raft that does not fit under
/// a lifted `model`.
fn warnings(set: &SupportSet, model: &ModelParts) -> Vec<Message> {
    let message = |key| Message::parse(key).expect("a built-in message key is valid");
    let mut warnings: Vec<Message> = UNSUPPORTED
        .iter()
        .filter_map(|&(why, one, more)| {
            let count = set
                .rules
                .iter()
                .flat_map(|rule| &rule.unreached)
                .filter(|spot| spot.why == why)
                .count();
            match count {
                0 => None,
                1 => Some(message(one)),
                _ => Some(message(more).with_arg(name("count"), Value::Int(count as i64))),
            }
        })
        .collect();
    if set.base.raft() != set.base.raft && !stands(model) {
        warnings.push(message(RAFT_LEFT_OUT));
    }
    warnings
}

/// A set with no supports in it, on `base`.
pub fn empty_set(base: Base) -> SupportSet {
    SupportSet {
        base,
        passes: 0,
        types: Vec::new(),
        groups: Vec::new(),
        tips: Vec::new(),
        trees: Vec::new(),
        braces: Vec::new(),
        fins: Vec::new(),
        rules: Vec::new(),
        edits: Vec::new(),
        tree_ends: Vec::new(),
        fin_ends: Vec::new(),
    }
}

/// What supports share where no Supports step says: what a new one starts with.
pub fn starting_base() -> Base {
    let params = &SupportsStep.schema().params;
    let settings = params
        .resolve(&ParamValues::new())
        .expect("every setting of the step has a default");
    base(&settings)
}

/// What all the supports share, by the step's own settings.
fn base(settings: &ParamValues) -> Base {
    let thickness_mm = number(settings, "raft_thickness") as f32;
    let from_mm = number(settings, "brace_from") as f32;
    Base {
        lift_mm: number(settings, "lift") as f32,
        raft: match choice(settings, "raft") {
            "plate" => Raft::Plate { thickness_mm },
            "strips" => Raft::Strips { thickness_mm },
            _ => Raft::None,
        },
        braces: match choice(settings, "braces") {
            "zigzag" => Braces::Zigzag { from_mm },
            "cross" => Braces::Cross { from_mm },
            _ => Braces::None,
        },
        on_model: settings.get(&name("on_model")) == Some(&Value::Bool(true)),
    }
}

/// The rule of an item of `rules`, its type looked up in `types`.
fn rule(item: &Item, types: &[SupportType]) -> Result<Rule, StepError> {
    let values = &item.values;
    let degrees = |setting| number(values, setting).to_degrees() as f32;
    let angles = || (degrees("angle_from"), degrees("angle_to"));
    // A largest value of 0 stands for no limit.
    let limits = |from, to| {
        let most = number(values, to) as f32;
        [
            number(values, from) as f32,
            if most == 0.0 { f32::INFINITY } else { most },
        ]
    };
    let place = match item.kind.as_str() {
        "islands" => Where::Islands,
        "lowest" => Where::Lowest,
        "painted" => Where::Painted,
        "overhangs" => {
            let (from_deg, to_deg) = angles();
            Where::Overhangs { from_deg, to_deg }
        }
        "edges" => {
            let (from_deg, to_deg) = angles();
            let of = choice(values, "of");
            Where::Edges {
                overhangs: of != "islands",
                islands: of != "overhangs",
                from_deg,
                to_deg,
            }
        }
        _ => unreachable!("a list of rules holds only the kinds of rule"),
    };
    let wanted = text(values, "type");
    let Some(size) = types.iter().find(|size| size.name == wanted) else {
        let why = Message::parse(NO_SUPPORT_TYPE).expect("a built-in message key is valid");
        let why = why.with_arg(name("name"), Value::Text(wanted.to_owned()));
        return Err(StepError::Failed(why));
    };
    Ok(Rule {
        number: item.number,
        place,
        height_mm: limits("height_from", "height_to"),
        area_mm2: if matches!(place, Where::Lowest | Where::Painted) {
            [0.0, f32::INFINITY]
        } else {
            limits("area_from", "area_to")
        },
        group: Group {
            size: size.clone(),
            shape: match choice(values, "shape") {
                "vertical" => Shape::Vertical,
                "angled" => Shape::Angled,
                "fin" => Shape::Fin,
                _ => Shape::Tree,
            },
            lean_deg: degrees("lean"),
            spacing_mm: number(values, "spacing") as f32,
        },
        join: values.get(&name("join")) == Some(&Value::Bool(true)),
    })
}

pub(crate) fn number(values: &ParamValues, setting: &str) -> f64 {
    match values.get(&name(setting)) {
        Some(Value::Number { value, .. }) => *value,
        _ => unreachable!("`{setting}` is a number that is always held"),
    }
}

pub(crate) fn choice<'a>(values: &'a ParamValues, setting: &str) -> &'a str {
    match values.get(&name(setting)) {
        Some(Value::Choice(id)) => id,
        _ => unreachable!("`{setting}` is a choice that is always held"),
    }
}

pub(crate) fn text<'a>(values: &'a ParamValues, setting: &str) -> &'a str {
    match values.get(&name(setting)) {
        Some(Value::Text(text)) => text,
        _ => unreachable!("`{setting}` is a text that is always held"),
    }
}

pub(crate) fn items<'a>(values: &'a ParamValues, setting: &str) -> &'a [Item] {
    match values.get(&name(setting)) {
        Some(Value::Items(items)) => items,
        _ => unreachable!("`{setting}` is a list that is always held"),
    }
}

/// The settings of the step's own.
fn schema() -> KindSchema {
    let def = |id: &str, label: &str, ty, default, help: &str| ParamDef {
        name: name(id),
        label: label.to_owned(),
        ty,
        default: Some(default),
        help: help.to_owned(),
    };
    let length = |id: &str, label: &str, [min, max]: [f64; 2], start: f64, help: &str| {
        let unit = Unit::Millimetre;
        let ty = ParamType::Number { unit, min, max };
        def(id, label, ty, Value::mm(start), help)
    };
    // The first option is where the setting starts, unless `start` names another.
    let options = |id: &str, label: &str, options: [(&str, &str); 3], start: &str, help: &str| {
        let ty = ParamType::Choice {
            options: options
                .map(|(id, label)| ChoiceOption {
                    id: id.to_owned(),
                    label: label.to_owned(),
                })
                .to_vec(),
        };
        def(id, label, ty, Value::Choice(start.to_owned()), help)
    };
    let of_rule_list = |setting: &str| {
        fields(Kind::SupportRules)
            .iter()
            .find(|field| field.def.name.as_str() == setting)
            .expect("a rule list holds rules and types")
            .def
            .clone()
    };
    let rule_list = ParamType::Text {
        multiline: false,
        max_chars: 255,
    };
    let params = ParamSchema::new(vec![
        of_rule_list("rules"),
        def(
            "rule_list",
            "Rule list",
            rule_list,
            Value::Text(String::new()),
            "The saved set of rules these came from.",
        ),
        of_rule_list("types"),
        paint_setting(),
        length(
            "lift",
            "Lift",
            [0.0, 100.0],
            5.0,
            "How far the model is lifted to make room for supports under it.",
        ),
        options(
            "raft",
            "Raft",
            [("none", "None"), ("plate", "Plate"), ("strips", "Strips")],
            "plate",
            "A flat slab (raft) under the supports that helps them stick to the plate.",
        ),
        length(
            "raft_thickness",
            "Raft thickness",
            [0.2, 5.0],
            1.0,
            "A thicker raft sticks better and uses more resin.",
        ),
        options(
            "braces",
            "Braces",
            [("none", "None"), ("zigzag", "Zigzag"), ("cross", "Cross")],
            "zigzag",
            "Thin cross struts that steady tall supports.",
        ),
        length(
            "brace_from",
            "Braces from",
            [1.0, 300.0],
            15.0,
            "Cross struts start above this height.",
        ),
        def(
            "on_model",
            "On model",
            ParamType::Bool,
            Value::Bool(true),
            "Lets a support stand on the model. Off, supports start on the plate only.",
        ),
        length(
            "layer",
            "Layer read",
            [0.01, 0.2],
            0.05,
            "How thick the slices are when looking for places that need support.",
        ),
    ])
    .expect("the Supports schema is valid");
    KindSchema {
        id: KindId::parse("step.supports").expect("a built-in kind id is valid"),
        label: "Supports".to_owned(),
        params,
    }
}
