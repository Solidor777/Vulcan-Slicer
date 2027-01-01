// SPDX-License-Identifier: AGPL-3.0-only
//! The supports and fins in the 3D view: picking, adding, dragging and bracing them, the meshes
//! that highlight them and the bar of the Support workspace.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use eframe::egui::{self, Key, Modifiers, Pos2, Rect, Ui};
use glam::{DAffine3, DVec2, DVec3, Vec3};
use vulcan_cmd::supports::ghost::{CutAway, Ghost, GhostAsk};
use vulcan_cmd::{ParamValues, SupportSelection, Value};
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::{Message, ObjectId, Supports, built_in_name, scene};
use vulcan_profile::Kind;
use vulcan_profile::support::rule_items;
use vulcan_render::screen::ScreenRect;
use vulcan_render::{Camera, CutPlane, ItemKind};
use vulcan_support::pick::{self, FinPart, Grab, Grabbed, Part};
use vulcan_support::{Maker, Shape};

use self::ends::end_under;
use self::fins::{Begun, handle_under};
use self::kept::{Chosen, Kept, Marked};
use super::bars::{View3dText, named};
use super::escape_free;
use super::picture::{Extra, Hit};
use super::scene::Model;
use super::view::plate_point;
use super::{SupportTool, command_id, name};
use crate::PanelContext;
use crate::support::{RePlace, ask_re_place, asked_re_place, pointed_rule, shown_model};
use crate::theme::{self, Role};

mod ends;
mod fins;
mod kept;

/// How far the pointer may pass a support and still take it, in points.
const SLACK_PT: f64 = 6.0;

/// The radius of the ball at the spot of a lost support, in millimetres.
const BALL_MM: f64 = 0.8;

/// The shapes a support can be added with.
const SHAPES: [(Shape, View3dText); 4] = [
    (Shape::Tree, View3dText::Tree),
    (Shape::Vertical, View3dText::Vertical),
    (Shape::Angled, View3dText::Angled),
    (Shape::Fin, View3dText::Fin),
];

/// What the next click does to a fin; `None` when it does nothing to one. A lost end that waits
/// for its new place goes first. Else, when the Add tool `draws` fins, the click places the first
/// end, or with `drawing` the second.
pub(super) fn fin_click(ctx: &egui::Context, draws: bool, drawing: bool) -> Option<View3dText> {
    match asked_re_place(ctx) {
        Some(wanted) => wanted.fin_end.then_some(View3dText::ClickFinMoved),
        None if !draws => None,
        None if drawing => Some(View3dText::ClickFinEnd),
        None => Some(View3dText::ClickFinStart),
    }
}

/// The camera and the place of the picture, which take points of the screen to the plate, and
/// the cross-section the picture is drawn with.
#[derive(Clone, Copy)]
pub(super) struct Sight {
    pub(super) camera: Camera,
    pub(super) rect: Rect,
    pub(super) cut: Option<CutPlane>,
}

/// What the cross-section `cut` of the picture takes away from the pointer.
pub(super) fn cut_away(cut: CutPlane) -> CutAway {
    CutAway {
        normal: cut.normal,
        at: cut.at,
        slab_mm: cut.slab_mm,
    }
}

/// A ray of the pointer: where it starts and which way it goes, of length 1.
#[derive(Clone, Copy)]
struct Ray {
    from: DVec3,
    direction: DVec3,
}

impl Sight {
    pub(super) fn viewport(&self) -> DVec2 {
        DVec2::new(self.rect.width().into(), self.rect.height().into())
    }

    pub(super) fn point(&self, pos: Pos2) -> DVec2 {
        let at = pos - self.rect.min;
        DVec2::new(at.x.into(), at.y.into())
    }

    fn ray(&self, pos: Pos2) -> Ray {
        let ray = self.camera.ray(self.point(pos), self.viewport());
        Ray {
            from: ray.origin,
            direction: ray.dir,
        }
    }

    /// How far the world point `at` lies past each side of what the cross-section keeps; above
    /// 0 where it takes away.
    fn sides(&self, at: DVec3) -> [f64; 2] {
        self.cut_away().map_or([-1.0; 2], |cut| cut.beyond(at))
    }

    /// How far the world point `at` lies into what the cross-section takes away; above 0 there.
    fn beyond(&self, at: DVec3) -> f64 {
        let [past, under] = self.sides(at);
        past.max(under)
    }

    fn cut_away(&self) -> Option<CutAway> {
        self.cut.map(cut_away)
    }

    /// The length that `SLACK_PT` points span at the depth of `at`, in millimetres.
    fn slack_mm(&self, at: DVec3) -> f64 {
        SLACK_PT * self.camera.pixel_size_at(at, self.viewport())
    }
}

/// The support mesh of a model and what it is made from.
#[derive(Clone, Copy)]
struct Held<'a> {
    supports: &'a Supports,
    mesh: &'a Arc<Mesh>,
    placement: DAffine3,
}

fn held(model: &Model) -> Option<Held<'_>> {
    let (mesh, placement) = model.parts.get(model.own)?;
    Some(Held {
        supports: model.supports.as_ref()?,
        mesh,
        placement: *placement,
    })
}

/// A support or a fin the pointer meets.
struct Met<'a> {
    model: ObjectId,
    held: Held<'a>,
    grabbed: Grabbed,
    /// Where it is taken, world millimetres.
    at: DVec3,
}

impl Met<'_> {
    /// The spots of the tips the grab stands for; none of a fin.
    fn spots(&self) -> Vec<Spot> {
        let set = &self.held.supports.set;
        let tips = match self.grabbed {
            Grabbed::Support(grab) => pick::tips_of(set, grab),
            Grabbed::Fin { .. } => Vec::new(),
        };
        tips.into_iter().map(|tip| set.tips[tip].spot).collect()
    }

    /// The ends of the fin that is met; none of a support.
    fn fins(&self) -> Vec<[Spot; 2]> {
        match self.grabbed {
            Grabbed::Fin { fin, .. } => vec![self.held.supports.set.fins[fin].ends],
            Grabbed::Support(_) => Vec::new(),
        }
    }

    /// Whether what is met is among `chosen`.
    fn is_among(&self, chosen: &Chosen) -> bool {
        match self.grabbed {
            Grabbed::Support(grab) => {
                let tips = pick::tips_of(&self.held.supports.set, grab);
                tips.iter().any(|tip| chosen.tips.contains(tip))
            }
            Grabbed::Fin { fin, .. } => chosen.fins.contains(&fin),
        }
    }
}

/// How far along the ray what is grabbed was met, millimetres.
fn along_mm(grabbed: Grabbed) -> f32 {
    match grabbed {
        Grabbed::Support(grab) => grab.along_mm,
        Grabbed::Fin { along_mm, .. } => along_mm,
    }
}

/// The support or fin under the pointer. `front` is what the picture shows there: a model that
/// lies nearer hides it.
fn under<'a>(sight: &Sight, models: &'a [Model], ray: Ray, front: Option<&Hit>) -> Option<Met<'a>> {
    let met = models.iter().filter_map(|model| {
        let held = held(model)?;
        let back = held.supports.placement.inverse();
        let from = back.transform_point3(ray.from).as_vec3();
        let direction = back.transform_vector3(ray.direction).as_vec3();
        let slack = |along: f32| {
            let at = ray.from + ray.direction * f64::from(along);
            sight.slack_mm(at) as f32
        };
        let beyond = |at: Vec3| {
            let at = held.supports.placement.transform_point3(at.as_dvec3());
            sight.sides(at).map(|past| past as f32)
        };
        let grabbed = pick::grabbed(&held.supports.set, from, direction, slack, beyond)?;
        Some(Met {
            model: model.id,
            held,
            grabbed,
            at: ray.from + ray.direction * f64::from(along_mm(grabbed)),
        })
    });
    let met = met.min_by(|a, b| along_mm(a.grabbed).total_cmp(&along_mm(b.grabbed)))?;
    let hidden = front.filter(|hit| !hit.support).is_some_and(|hit| {
        let depth = (hit.point - ray.from).dot(ray.direction);
        f64::from(along_mm(met.grabbed)) > depth + sight.slack_mm(hit.point)
    });
    (!hidden).then_some(met)
}

/// The value that holds `spot`.
pub(crate) fn spot_value(spot: Spot) -> Value {
    Value::Spot {
        at: spot.at,
        facing: spot.facing,
        origin: spot.origin,
    }
}

fn run(cx: &mut PanelContext<'_>, command: &str, settings: ParamValues) {
    cx.run_command(command_id(command), settings, None);
}

/// Runs `command` on the supports of `model` with `own` as its settings.
fn run_on(cx: &mut PanelContext<'_>, command: &str, model: ObjectId, own: ParamValues) {
    let mut settings = own;
    settings.insert(name("model"), Value::Ref(Some(model)));
    run(cx, command, settings);
}

/// Chooses the supports of the tips at `spots` and the fins with the ends `fins`.
fn choose(cx: &mut PanelContext<'_>, model: ObjectId, spots: &[Spot], fins: &[[Spot; 2]]) {
    let list = |spots: &[Spot]| Value::List(spots.iter().map(|&spot| spot_value(spot)).collect());
    let own = ParamValues::from([
        (name("spots"), list(spots)),
        (name("fins"), list(fins.as_flattened())),
    ]);
    run_on(cx, "support.select", model, own);
}

/// The chosen ones without `items` when all of those are among them, else with them.
fn toggled<T: Copy + PartialEq>(chosen: &[T], items: Vec<T>) -> Vec<T> {
    if !items.iter().all(|item| chosen.contains(item)) {
        return added(chosen, items);
    }
    let left = chosen.iter().filter(|item| !items.contains(item));
    left.copied().collect()
}

/// `items` added to the chosen ones.
fn added<T: Copy + PartialEq>(chosen: &[T], items: Vec<T>) -> Vec<T> {
    let new = items.into_iter().filter(|item| !chosen.contains(item));
    chosen.iter().copied().chain(new).collect()
}

fn select(cx: &mut PanelContext<'_>, model: Option<ObjectId>) {
    let objects = Value::RefList(model.into_iter().collect());
    run(
        cx,
        "select.set",
        ParamValues::from([(name("objects"), objects)]),
    );
}

/// Selects `model`, unless it is the one the view is about.
fn select_model(cx: &mut PanelContext<'_>, model: ObjectId) {
    if cx.session().selection().primary() != Some(model) {
        select(cx, Some(model));
    }
}

/// What waits for the answer to an ask before its command runs.
#[derive(Clone)]
enum Then {
    /// Takes the first end of a fin, then asks for the fin to the second place, when there
    /// already is one, clicked at that point of the screen.
    Begin(Option<Box<(GhostAsk, Pos2)>>),
    Place,
    Move,
    RePlace(RePlace),
}

struct Pending {
    model: ObjectId,
    ask: GhostAsk,
    then: Then,
    /// Where on the screen the click or the release was.
    pos: Pos2,
}

/// A held drag of the primary button that changes supports or fins.
pub(super) struct SupportDrag {
    model: ObjectId,
    dragged: Dragged,
}

/// What a drag holds.
enum Dragged {
    /// The tip of the support with a tip at this spot.
    Tip(Spot),
    /// The foot of that support.
    Foot(Spot),
    /// A chosen fin, by an end or by its middle.
    Fin {
        ends: [Spot; 2],
        part: FinPart,
        grabbed_at: DVec3,
    },
    /// A new fin, from the place of the press on.
    NewFin(Tooling),
}

impl SupportDrag {
    /// What a release at `pos` asks of the ghost; none for a new fin, which is shown as the one
    /// of the pointer is.
    fn ask(&self, sight: &Sight, pos: Pos2) -> Option<GhostAsk> {
        let Ray { from, direction } = sight.ray(pos);
        Some(match self.dragged {
            Dragged::Tip(spot) => GhostAsk::MoveTip {
                spot,
                from,
                direction,
                cut: sight.cut_away(),
            },
            Dragged::Foot(spot) => GhostAsk::MoveFoot {
                spot,
                to: plate_point(&sight.camera, sight.point(pos), sight.viewport()),
            },
            Dragged::Fin {
                ends,
                part,
                grabbed_at,
            } => GhostAsk::MoveFin {
                ends,
                part,
                grabbed_at,
                from,
                direction,
                cut: sight.cut_away().filter(|_| part != FinPart::Middle),
            },
            Dragged::NewFin(_) => return None,
        })
    }
}

/// The tool, type and shape of the Support workspace in the frame being drawn.
#[derive(Clone)]
pub(super) struct Tooling {
    pub(super) tool: SupportTool,
    pub(super) type_name: String,
    pub(super) shape: Shape,
}

impl Tooling {
    fn add_ask(&self, sight: &Sight, pos: Pos2) -> GhostAsk {
        let ray = sight.ray(pos);
        // Every kind of rule starts from the same lean.
        let rules = rule_items();
        let lean = rules
            .first()
            .and_then(|rule| rule.params.get(&built_in_name("lean")));
        let lean = match lean.and_then(|lean| lean.default.as_ref()) {
            Some(&Value::Number { value, .. }) => value,
            _ => 0.0,
        };
        GhostAsk::Add {
            from: ray.from,
            direction: ray.direction,
            type_name: self.type_name.clone(),
            // A fin has two places and an ask of its own; a single place is that of a tree.
            shape: match self.shape {
                Shape::Fin => Shape::Tree,
                shape => shape,
            },
            lean,
            cut: sight.cut_away(),
        }
    }
}

/// Some supports and fins of a support mesh as a mesh of their own, made again when they change.
#[derive(Default)]
struct Highlight {
    source: Option<Arc<Mesh>>,
    marked: Arc<Marked>,
    made: Option<Arc<Mesh>>,
}

impl Highlight {
    fn follow(&mut self, held: Held<'_>, marked: Arc<Marked>, colour: [f32; 3]) -> Option<Extra> {
        let same = self
            .source
            .as_ref()
            .is_some_and(|source| Arc::ptr_eq(source, held.mesh));
        if !same || self.marked != marked {
            let set = &held.supports.set;
            // The faces of the trees come first in the mesh, then those of the fins.
            let part = |ends: &[u32], first: u32, index: usize| {
                let start = index.checked_sub(1).map_or(first, |before| ends[before]);
                &held.mesh.faces[start as usize..ends[index] as usize]
            };
            let after_trees = set.tree_ends.last().copied().unwrap_or(0);
            let trees = marked.trees.iter();
            let fins = marked.fins.iter();
            let faces = trees
                .flat_map(|&tree| part(&set.tree_ends, 0, tree))
                .chain(fins.flat_map(|&fin| part(&set.fin_ends, after_trees, fin)));
            self.made = copied(held.mesh, faces);
            self.source = Some(Arc::clone(held.mesh));
            self.marked = marked;
        }
        Some(Extra {
            mesh: Arc::clone(self.made.as_ref()?),
            placement: held.placement,
            colour,
            kind: ItemKind::Marking,
        })
    }
}

/// The mesh of `faces` of `source`; none of no faces.
fn copied<'a>(source: &Mesh, faces: impl Iterator<Item = &'a [u32; 3]>) -> Option<Arc<Mesh>> {
    let mut vertices: Vec<Vec3> = Vec::new();
    let mut taken = HashMap::new();
    let faces: Vec<[u32; 3]> = faces
        .map(|face| {
            face.map(|corner| {
                *taken.entry(corner).or_insert_with(|| {
                    vertices.push(source.vertices[corner as usize]);
                    vertices.len() as u32 - 1
                })
            })
        })
        .collect();
    (!faces.is_empty()).then(|| Arc::new(Mesh::new(vertices, faces)))
}

/// A ball of radius 1: an octahedron whose faces are cut twice into four.
static BALL: LazyLock<Arc<Mesh>> = LazyLock::new(|| {
    let corners = [Vec3::X, Vec3::Y, Vec3::NEG_X, Vec3::NEG_Y];
    let mut faces: Vec<[Vec3; 3]> = Vec::new();
    for side in 0..4 {
        let (a, b) = (corners[side], corners[(side + 1) % 4]);
        faces.push([a, b, Vec3::Z]);
        faces.push([b, a, Vec3::NEG_Z]);
    }
    for _ in 0..2 {
        faces = faces
            .iter()
            .flat_map(|&[a, b, c]| {
                let [ab, bc, ca] = [a + b, b + c, c + a].map(Vec3::normalize);
                [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            })
            .collect();
    }
    let vertices: Vec<Vec3> = faces.iter().flatten().copied().collect();
    let faces = (0..faces.len() as u32)
        .map(|face| [3 * face, 3 * face + 1, 3 * face + 2])
        .collect();
    Arc::new(Mesh::new(vertices, faces))
});

/// The places of the supports that lost theirs, in world millimetres.
fn lost_places(cx: &PanelContext<'_>, models: &[Model]) -> Vec<DVec3> {
    let lost = cx.lost_edits().into_iter();
    let shown = lost.filter(|lost| models.iter().any(|model| model.id == lost.model));
    shown.filter_map(|lost| lost.at).collect()
}

/// The rule whose card is under the pointer, as the maker of its tips, with the support mesh
/// that holds them.
fn pointed_maker<'a>(
    ui: &Ui,
    cx: &PanelContext<'_>,
    models: &'a [Model],
) -> Option<(Held<'a>, Maker)> {
    let (step, rule) = pointed_rule(ui.ctx())?;
    models.iter().find_map(|model| {
        let made = cx.evaluator().supports(model.id, Some(step)).ok()??;
        let held = held(model)?;
        let pass = made.set.passes.checked_sub(1)?;
        Some((held, Maker::Rule { pass, rule }))
    })
}

/// The name of every support type that `model` holds or that is saved.
pub(super) fn type_names(cx: &PanelContext<'_>, model: Option<ObjectId>) -> Vec<String> {
    let document = cx.session().editor().document();
    let steps = model.map_or_else(Vec::new, |model| scene::steps_of(document, model));
    let held = steps
        .into_iter()
        .filter_map(|step| document.object(step))
        .filter_map(|step| match step.value(&name("types")) {
            Some(Value::Items(types)) => Some(types),
            _ => None,
        })
        .flatten()
        .filter_map(|item| match item.values.get(&name("name")) {
            Some(Value::Text(known)) => Some(known.clone()),
            _ => None,
        });
    // The library is locked only while it is read.
    let saved: Vec<String> = {
        let library = cx.library();
        let profiles = library.all(Kind::SupportType).iter();
        profiles.map(|profile| profile.name.clone()).collect()
    };
    let mut names: Vec<String> = Vec::new();
    for found in held.chain(saved) {
        if !names.contains(&found) {
            names.push(found);
        }
    }
    names
}

/// A drop-down named `label` that shows `shown`, with `options`; the one newly picked.
fn drop_down(ui: &mut Ui, label: &str, shown: &str, options: &[String]) -> Option<usize> {
    let mut picked = None;
    named(ui, &[label], |ui| {
        let response = egui::ComboBox::from_id_salt(label)
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (index, option) in options.iter().enumerate() {
                    if ui.selectable_label(option == shown, option).clicked() && option != shown {
                        picked = Some(index);
                    }
                }
            })
            .response
            .accessible_name(label);
        egui::InnerResponse::new((), response)
    });
    picked
}

/// What the view holds for the Support workspace between frames.
#[derive(Default)]
pub(super) struct SupportView {
    /// The ghost ask sent last, its model, whether the model had a result, and the supports it
    /// was sent for.
    asked: Option<(ObjectId, GhostAsk, bool, usize)>,
    pending: Option<Pending>,
    /// The first end of a fin being drawn.
    begun: Option<Begun>,
    /// Why the last edit was not made, and where on the screen it was asked for.
    refused: Option<(Message, Pos2)>,
    kept: Kept,
    chosen: Highlight,
    pointed: Highlight,
}

impl SupportView {
    /// What is chosen of the supports `held`, those of `model`.
    fn chosen(&mut self, cx: &PanelContext<'_>, model: ObjectId, held: Held<'_>) -> &Chosen {
        let chosen = cx.session().supports();
        let (spots, ends): (&[Spot], &[[Spot; 2]]) = if chosen.model == Some(model) {
            (&chosen.spots, &chosen.fins)
        } else {
            (&[], &[])
        };
        let frame = cx.evaluator().frames().end(model);
        self.kept.chosen(&held.supports.set, frame, spots, ends)
    }

    /// The handle of a chosen fin or support at `pos`, else the support or fin the pointer meets
    /// there. The
    /// handles lie over the picture, so no model hides them.
    fn met<'a>(
        &mut self,
        cx: &PanelContext<'_>,
        sight: &Sight,
        models: &'a [Model],
        (pos, front): (Pos2, Option<&Hit>),
        handles: bool,
    ) -> Option<Met<'a>> {
        let of = cx.session().supports().model;
        let model = models.iter().find(|model| Some(model.id) == of);
        if handles
            && let Some(model) = model
            && let Some(held) = held(model)
            && let Some(on) = handle_under(sight, held, &self.chosen(cx, model.id, held).fins, pos)
        {
            let ray = sight.ray(pos);
            let grabbed = Grabbed::Fin {
                fin: on.fin,
                part: on.part,
                along_mm: (on.at - ray.from).dot(ray.direction) as f32,
            };
            return Some(Met {
                model: model.id,
                held,
                grabbed,
                at: on.at,
            });
        }
        if handles
            && let Some(model) = model
            && let Some(held) = held(model)
            && let Some(on) = end_under(sight, held, &self.chosen(cx, model.id, held).tips, pos)
        {
            let grabbed = Grabbed::Support(Grab {
                tree: on.tree,
                part: on.part,
                along_mm: (on.at - sight.ray(pos).from).dot(sight.ray(pos).direction) as f32,
            });
            return Some(Met {
                model: model.id,
                held,
                grabbed,
                at: on.at,
            });
        }
        under(sight, models, sight.ray(pos), front)
    }

    /// Why the edit asked for at the pointer was not made, until the pointer moves away.
    pub(super) fn refusal(&mut self, pointer: Option<Pos2>) -> Option<&Message> {
        let near = |at: Pos2| pointer.is_some_and(|pos| pos.distance(at) <= SLACK_PT as f32);
        self.refused = self.refused.take().filter(|&(_, at)| near(at));
        self.refused.as_ref().map(|(why, _)| why)
    }

    /// The bar of the Support workspace: the type and shape of what the Add tool puts, with what a
    /// click does when that is a fin, or the type of the chosen supports and fins. Returns what the
    /// Add tool puts from now on.
    pub(super) fn bar(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        models: &[Model],
        tooling: &Tooling,
    ) -> Tooling {
        let strings = cx.strings();
        let mut next = tooling.clone();
        let label = strings.text(View3dText::SupportType);
        let hint = fin_click(ui.ctx(), tooling.draws_fins(), self.drawing_fin());
        if tooling.tool == SupportTool::Add {
            let names = type_names(cx, shown_model(cx.session()));
            if let Some(index) = drop_down(ui, label, &tooling.type_name, &names) {
                next.type_name = names[index].clone();
            }
            let shapes = SHAPES.map(|(_, text)| strings.text(text).to_owned());
            let current = SHAPES.iter().position(|&(shape, _)| shape == tooling.shape);
            let current = &shapes[current.unwrap_or(0)];
            let label = strings.text(View3dText::SupportShape);
            if let Some(index) = drop_down(ui, label, current, &shapes) {
                next.shape = SHAPES[index].0;
            }
            if let Some(hint) = hint {
                ui.label(strings.text(hint));
            }
            return next;
        }
        if let Some(hint) = hint {
            ui.label(strings.text(hint));
        }
        let chosen = cx.session().supports().model;
        let model = models.iter().find(|model| Some(model.id) == chosen);
        let Some(model) = model else {
            return next;
        };
        let Some(held) = held(model) else {
            return next;
        };
        let chosen = self.chosen(cx, model.id, held);
        let texts = [
            (chosen.tips.len(), View3dText::OneChosen, View3dText::Chosen),
            (
                chosen.fins.len(),
                View3dText::OneFinChosen,
                View3dText::FinsChosen,
            ),
        ];
        let current = chosen.type_name.clone();
        for (count, one, many) in texts {
            match count {
                0 => {}
                1 => drop(ui.label(strings.text(one))),
                _ => drop(ui.label(strings.format(many, &[("count", &count.to_string())]))),
            }
        }
        if let Some(current) = current {
            let names = type_names(cx, Some(model.id));
            if let Some(index) = drop_down(ui, label, &current, &names) {
                let own = ParamValues::from([(name("type"), Value::Text(names[index].clone()))]);
                run_on(cx, "support.set_type", model.id, own);
            }
        }
        next
    }

    /// Takes a click of the primary button at `pos`, where the picture shows `front`.
    pub(super) fn click(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        (sight, models, tooling): (Sight, &[Model], &Tooling),
        pos: Pos2,
        front: Option<&Hit>,
        toggle: bool,
    ) {
        let handles = tooling.tool == SupportTool::Select;
        let met = self.met(cx, &sight, models, (pos, front), handles);
        self.refused = None;
        let shown = shown_model(cx.session());
        // The model the click is on, when it is not the one the tools work on.
        let other = front
            .and_then(|hit| hit.model)
            .filter(|&model| Some(model) != shown);
        if let Some(wanted) = asked_re_place(ui.ctx()) {
            if !wanted.on_support {
                if let Some(model) = shown {
                    let ask = tooling.add_ask(&sight, pos);
                    self.wait(model, ask, Then::RePlace(wanted), pos);
                }
            } else if let Some(met) = met
                && let Some(&spot) = met.spots().first()
            {
                re_place(ui, cx, met.model, wanted, spot_value(spot));
            }
            return;
        }
        if tooling.tool == SupportTool::Add {
            match (other, shown) {
                (Some(model), _) => select_model(cx, model),
                (None, Some(model)) if tooling.draws_fins() => {
                    self.draw_fin(model, &sight, tooling, pos);
                }
                (None, Some(model)) => {
                    let ask = tooling.add_ask(&sight, pos);
                    self.wait(model, ask, Then::Place, pos);
                }
                (None, None) => {}
            }
            return;
        }
        let chosen = cx.session().supports().clone();
        let none_chosen = chosen.spots.is_empty() && chosen.fins.is_empty();
        let Some(met) = met else {
            if let Some(model) = chosen.model
                && !none_chosen
                && !toggle
            {
                choose(cx, model, &[], &[]);
            }
            match front {
                Some(Hit {
                    model: Some(model), ..
                }) => select_model(cx, *model),
                Some(_) => {}
                None if none_chosen && !toggle => select(cx, None),
                None => {}
            }
            return;
        };
        let mut spots = met.spots();
        let mut fins = met.fins();
        let kept = chosen.model == Some(met.model);
        if tooling.tool == SupportTool::Brace
            && kept
            && let Some(&first) = chosen.spots.first()
            && let Some(&second) = spots.first()
            && !spots.contains(&first)
        {
            let pair = [first, second].map(spot_value).to_vec();
            let own = ParamValues::from([(name("spots"), Value::List(pair))]);
            run_on(cx, "support.brace", met.model, own);
            choose(cx, met.model, &[], &[]);
            return;
        }
        if toggle && kept {
            // The chosen fins are taken by the ends the set holds, as the fin that is met is.
            let held_fins = &self.chosen(cx, met.model, met.held).fins;
            let chosen_fins: Vec<[Spot; 2]> = held_fins
                .iter()
                .map(|&fin| met.held.supports.set.fins[fin].ends)
                .collect();
            spots = toggled(&chosen.spots, spots);
            fins = toggled(&chosen_fins, fins);
        }
        select_model(cx, met.model);
        choose(cx, met.model, &spots, &fins);
    }

    /// Takes a box over `area`, which chooses every support and fin in it that the cross-section
    /// leaves, hidden or not.
    pub(super) fn boxed(
        &self,
        cx: &mut PanelContext<'_>,
        sight: Sight,
        models: &[Model],
        area: ScreenRect,
        add: bool,
    ) {
        let inside = |held: Held<'_>| {
            let placement = held.supports.placement;
            let in_area = |at: Vec3| {
                let at = placement.transform_point3(at.as_dvec3());
                let shown = sight.beyond(at) <= 0.0;
                let on_screen = sight.camera.project(at, sight.viewport());
                shown
                    && on_screen
                        .is_some_and(|at| at.cmpge(area.min).all() && at.cmple(area.max).all())
            };
            let set = &held.supports.set;
            (
                pick::in_view(set, in_area),
                pick::fins_in_view(set, in_area),
            )
        };
        // With a model to work on, the box is over its supports; else over the first it meets.
        let shown = shown_model(cx.session());
        let found = models
            .iter()
            .filter(|model| shown.is_none_or(|shown| model.id == shown))
            .find_map(|model| {
                let held = held(model)?;
                let (tips, fins) = inside(held);
                let met = !tips.is_empty() || !fins.is_empty() || shown.is_some();
                met.then_some((model.id, held, tips, fins))
            });
        let Some((model, held, tips, fins)) = found else {
            return;
        };
        let set = &held.supports.set;
        let mut spots: Vec<Spot> = tips.into_iter().map(|tip| set.tips[tip].spot).collect();
        let mut fins: Vec<[Spot; 2]> = fins.into_iter().map(|fin| set.fins[fin].ends).collect();
        let chosen = cx.session().supports();
        if add && chosen.model == Some(model) {
            let SupportSelection {
                spots: known_spots,
                fins: known_fins,
                ..
            } = chosen;
            spots = added(known_spots, spots);
            fins = added(known_fins, fins);
        }
        select_model(cx, model);
        choose(cx, model, &spots, &fins);
    }

    /// The drag a press at `pos` starts: of a tip or the foot of a chosen support, of an end or
    /// the middle of a chosen fin, or of a new fin from that place on.
    pub(super) fn press(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        (sight, models, tooling): (Sight, &[Model], &Tooling),
        pos: Pos2,
        front: Option<&Hit>,
    ) -> Option<SupportDrag> {
        if tooling.draws_fins() {
            let model = shown_model(cx.session())?;
            // A press on another model selects it, as a click does.
            if front.is_some_and(|hit| hit.model != Some(model))
                || asked_re_place(ui.ctx()).is_some()
            {
                return None;
            }
            if !self.drawing_fin() {
                self.draw_fin(model, &sight, tooling, pos);
            }
            return Some(SupportDrag {
                model,
                dragged: Dragged::NewFin(tooling.clone()),
            });
        }
        if tooling.tool != SupportTool::Select {
            return None;
        }
        let met = self.met(cx, &sight, models, (pos, front), true)?;
        let set = &met.held.supports.set;
        let dragged = match met.grabbed {
            Grabbed::Support(grab) => {
                let foot = match grab.part {
                    Part::Tip(_) => false,
                    Part::Foot => true,
                    Part::Branch(_) | Part::Trunk => return None,
                };
                let chosen = &self.chosen(cx, met.model, met.held).tips;
                let tip = pick::tips_of(set, grab)
                    .into_iter()
                    .find(|tip| chosen.contains(tip))?;
                let spot = set.tips[tip].spot;
                if foot {
                    Dragged::Foot(spot)
                } else {
                    Dragged::Tip(spot)
                }
            }
            Grabbed::Fin { fin, part, .. } => {
                if !met.is_among(self.chosen(cx, met.model, met.held)) {
                    return None;
                }
                Dragged::Fin {
                    ends: set.fins[fin].ends,
                    part,
                    grabbed_at: met.at,
                }
            }
        };
        Some(SupportDrag {
            model: met.model,
            dragged,
        })
    }

    /// Makes the edit of a drag that ends at `pos`, once its ghost is there.
    pub(super) fn release(&mut self, sight: Sight, drag: &SupportDrag, pos: Pos2) {
        if let Dragged::NewFin(tooling) = &drag.dragged {
            self.draw_fin(drag.model, &sight, tooling, pos);
        } else if let Some(ask) = drag.ask(&sight, pos) {
            self.wait(drag.model, ask, Then::Move, pos);
        }
    }

    /// Chooses the support or fin at `pos` for the menu of a right click, and says whether there
    /// is one.
    pub(super) fn menu_at(
        &mut self,
        cx: &mut PanelContext<'_>,
        sight: Sight,
        models: &[Model],
        pos: Pos2,
        front: Option<&Hit>,
    ) -> bool {
        let Some(met) = self.met(cx, &sight, models, (pos, front), true) else {
            return false;
        };
        if !met.is_among(self.chosen(cx, met.model, met.held)) {
            select_model(cx, met.model);
            choose(cx, met.model, &met.spots(), &met.fins());
        }
        true
    }

    fn wait(&mut self, model: ObjectId, ask: GhostAsk, then: Then, pos: Pos2) {
        self.refused = None;
        self.pending = Some(Pending {
            model,
            ask,
            then,
            pos,
        });
    }

    /// Whether an edit still waits for its ghost.
    pub(super) fn waits(&self) -> bool {
        self.pending.is_some()
    }

    /// Forgets an edit that waits for its ghost, the first end of a fin and why the last edit was
    /// not made.
    pub(super) fn cancel(&mut self) {
        self.pending = None;
        self.begun = None;
        self.refused = None;
    }

    /// Asks for the ghost that fits the pointer, a drag or an edit that waits, runs that edit
    /// once its ghost is there, and returns the ghost to show.
    pub(super) fn ghost(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        (sight, models, tooling): (Sight, &[Model], Option<&Tooling>),
        pointer: Option<Pos2>,
        drag: Option<&SupportDrag>,
    ) -> Option<Arc<Ghost>> {
        // Another shape, model or tool forgets the first end of a fin.
        let draws_on = tooling
            .filter(|tooling| tooling.draws_fins())
            .and_then(|_| shown_model(cx.session()));
        if self
            .begun
            .is_some_and(|begun| Some(begun.model) != draws_on)
        {
            self.begun = None;
        }
        self.pending.take_if(|pending| {
            matches!(pending.ask, GhostAsk::AddFin { .. }) && Some(pending.model) != draws_on
        });
        let wanted = tooling.and_then(|tooling| {
            if let Some(pending) = &self.pending {
                return Some((pending.model, pending.ask.clone()));
            }
            let pos = pointer?;
            if let Some(drag) = drag
                && let Some(ask) = drag.ask(&sight, pos)
            {
                return Some((drag.model, ask));
            }
            let adds = tooling.tool == SupportTool::Add && sight.rect.contains(pos);
            let model = shown_model(cx.session()).filter(|_| adds)?;
            let fin = tooling.draws_fins() && asked_re_place(ui.ctx()).is_none();
            let ask = if fin {
                let begun = self.begun.map(|begun| begun.spot);
                tooling.fin_ask(&sight, pos, begun)
            } else {
                tooling.add_ask(&sight, pos)
            };
            Some((model, ask))
        });
        let Some((model, ask)) = wanted else {
            if let Some((model, ..)) = self.asked.take() {
                cx.ask_ghost(model, None);
            }
            return None;
        };
        let made_from = models
            .iter()
            .find(|known| known.id == model)
            .and_then(|known| Some(Arc::as_ptr(&known.supports.as_ref()?.set) as usize))
            .unwrap_or(0);
        let ready = cx.evaluator().supports(model, None).is_ok();
        let asked = Some((model, ask.clone(), ready, made_from));
        if self.asked != asked {
            // A ghost worked out while the model had no result does not answer the ask again.
            if matches!(self.asked, Some((.., false, _))) && ready {
                cx.ask_ghost(model, None);
            }
            cx.ask_ghost(model, Some(ask.clone()));
            self.asked = asked;
            // What was asked just now is answered in a later frame.
            ui.ctx().request_repaint();
            return cx.ghost();
        }
        let ghost = cx.ghost();
        if ghost.as_ref().is_none_or(|ghost| ghost.ask != ask) {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
            return ghost;
        }
        if let Some(pending) = self.pending.take()
            && let Some(made) = &ghost
        {
            let Some(edit) = &made.edit else {
                // A ghost without an edit for a model that has no result yet is an edit that
                // was asked for while a step ran, which the person is told. Where the pointer
                // met no model, there is nothing to say.
                if cx.evaluator().supports(model, None).is_err()
                    && let Err(why) = &made.made
                {
                    self.refused = Some((why.clone(), pending.pos));
                }
                return ghost;
            };
            let fits = made.made.is_ok();
            match pending.then {
                // The place is taken whether or not the fin shown from it can stand.
                Then::Begin(second) => {
                    self.begin_fin(model, edit, second);
                    ui.ctx().request_repaint();
                }
                Then::Place if fits => {
                    let command = match ask {
                        GhostAsk::AddFin { .. } => {
                            self.begun = None;
                            "support.place_fin"
                        }
                        _ => "support.place",
                    };
                    run_on(cx, command, model, edit.values.clone());
                }
                Then::Move if fits => {
                    let command = match ask {
                        GhostAsk::MoveFoot { .. } => "support.move_foot",
                        GhostAsk::MoveFin { .. } => "support.move_fin",
                        _ => "support.move_tip",
                    };
                    run_on(cx, command, model, edit.values.clone());
                }
                // The request may have ended while the ghost was worked out.
                Then::RePlace(wanted) if asked_re_place(ui.ctx()) == Some(wanted) => {
                    if let Some(spot) = edit.values.get(&name("spot")) {
                        re_place(ui, cx, model, wanted, spot.clone());
                    }
                }
                Then::Place | Then::Move | Then::RePlace(_) => {}
            }
        }
        ghost
    }

    /// Takes Esc: it ends the wait for a new place, else takes back the first end of a fin, else
    /// leaves the Add or Brace tool.
    pub(super) fn leave(&mut self, ui: &Ui, cx: &mut PanelContext<'_>, tool: SupportTool) {
        let waiting = asked_re_place(ui.ctx()).is_some();
        if (waiting || tool != SupportTool::Select)
            && escape_free(ui.ctx(), cx)
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            let drawing = self.drawing_fin();
            self.cancel();
            if waiting {
                ask_re_place(ui.ctx(), None);
            } else if !drawing {
                let select = Value::Choice(SupportTool::Select.id().to_owned());
                let settings = ParamValues::from([(name("tool"), select)]);
                run(cx, "view.support_tool", settings);
            }
        }
    }

    /// What is drawn over the models: the highlights, the balls of the lost supports and the
    /// ghost.
    pub(super) fn extras(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        (sight, models): (Sight, &[Model]),
        pointer: Option<Pos2>,
        front: Option<&Hit>,
        ghost: Option<&Ghost>,
    ) -> Vec<Extra> {
        let mut extras = Vec::new();
        let of = cx.session().supports().model;
        let model = models.iter().find(|model| Some(model.id) == of);
        if let Some(model) = model
            && let Some(held) = held(model)
        {
            let marked = Arc::clone(&self.chosen(cx, model.id, held).marked);
            if !marked.is_empty() {
                let colour = theme::mesh_colour(ui.ctx(), Role::ChosenMark);
                extras.extend(self.chosen.follow(held, marked, colour));
            }
        }
        let pointed = pointer
            .filter(|pos| sight.rect.contains(*pos))
            .and_then(|pos| under(&sight, models, sight.ray(pos), front))
            .map(|met| {
                let mut marked = Marked::default();
                match met.grabbed {
                    Grabbed::Support(grab) => marked.trees.insert(grab.tree),
                    Grabbed::Fin { fin, .. } => marked.fins.insert(fin),
                };
                (met.held, Arc::new(marked))
            })
            .or_else(|| {
                let (held, maker) = pointed_maker(ui, cx, models)?;
                Some((held, self.kept.made_by(&held.supports.set, maker)))
            });
        if let Some((held, marked)) = pointed {
            let colour = theme::mesh_colour(ui.ctx(), Role::Handle);
            extras.extend(self.pointed.follow(held, marked, colour));
        }
        let lost = theme::mesh_colour(ui.ctx(), Role::Lost);
        let ball = |at| Extra {
            mesh: Arc::clone(&BALL),
            placement: DAffine3::from_translation(at) * DAffine3::from_scale(DVec3::splat(BALL_MM)),
            colour: lost,
            kind: ItemKind::Marking,
        };
        extras.extend(lost_places(cx, models).into_iter().map(ball));
        if let Some((mesh, placement)) = ghost.and_then(|ghost| ghost.made.as_ref().ok()) {
            extras.push(Extra {
                mesh: Arc::clone(mesh),
                placement: *placement,
                colour: theme::mesh_colour(ui.ctx(), Role::New),
                kind: ItemKind::Ghost,
            });
        }
        extras
    }
}

/// Runs the command that puts the item `wanted` anew at `spot`, and ends the wait.
fn re_place(ui: &Ui, cx: &mut PanelContext<'_>, model: ObjectId, wanted: RePlace, spot: Value) {
    select_model(cx, model);
    let settings = ParamValues::from([
        (name("step"), Value::Ref(Some(wanted.step))),
        (name("item"), Value::Int(i64::from(wanted.item))),
        (name("spot"), spot),
    ]);
    run(cx, "support.re_place", settings);
    ask_re_place(ui.ctx(), None);
}
