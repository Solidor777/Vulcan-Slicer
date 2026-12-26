// SPDX-License-Identifier: AGPL-3.0-only
//! The supports in the 3D view: picking, adding, dragging and bracing them, the meshes that
//! highlight them, the marks on the islands and the bar of the Support workspace.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use eframe::egui::{self, Color32, Key, Modifiers, Painter, Pos2, Rect, Stroke, Ui};
use glam::{DAffine3, DVec2, DVec3, Vec3};
use vulcan_cmd::supports::ghost::{CutAway, Ghost, GhostAsk};
use vulcan_cmd::{ParamValues, Value};
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::{Message, ObjectId, Supports, built_in_name, scene};
use vulcan_profile::Kind;
use vulcan_profile::support::rule_items;
use vulcan_render::screen::ScreenRect;
use vulcan_render::{Camera, CutPlane, ItemKind};
use vulcan_support::pick::{self, Grab, Part};
use vulcan_support::{Maker, Shape};

use self::kept::{Chosen, Kept};
use super::bars::View3dText;
use super::picture::{Extra, Hit};
use super::scene::Model;
use super::view::plate_point;
use super::{SupportTool, command_id, name};
use crate::PanelContext;
use crate::support::{RePlace, ask_re_place, asked_re_place, pointed_rule, shown_model};

mod kept;

/// How far the pointer may pass a support and still take it, in points.
const SLACK_PT: f64 = 6.0;

const CHOSEN_COLOUR: [f32; 3] = [1.0, 0.95, 0.30];
const POINTED_COLOUR: [f32; 3] = [0.75, 0.88, 1.0];
const LOST_COLOUR: [f32; 3] = [0.90, 0.15, 0.10];
/// Far from the colour of supports, so that the one not yet there shows among them.
const GHOST_COLOUR: [f32; 3] = [0.55, 1.0, 0.55];

/// The radius of the ball at the spot of a lost support, in millimetres.
const BALL_MM: f64 = 0.8;

/// The radius of the mark on an island and on the island gone to, in points.
const ISLAND_PT: f32 = 5.0;
const CURRENT_ISLAND_PT: f32 = 9.0;

/// The shapes a support can be added with.
const SHAPES: [(Shape, View3dText); 3] = [
    (Shape::Tree, View3dText::Tree),
    (Shape::Vertical, View3dText::Vertical),
    (Shape::Angled, View3dText::Angled),
];

/// The camera and the place of the picture, which take points of the screen to the plate, and
/// the cross-section the picture is drawn with.
#[derive(Clone, Copy)]
pub(super) struct Sight {
    pub(super) camera: Camera,
    pub(super) rect: Rect,
    pub(super) cut: Option<CutPlane>,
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

    /// How far the world point `at` lies into what the cross-section takes away; above 0 there.
    fn beyond(&self, at: DVec3) -> f64 {
        self.cut.map_or(-1.0, |cut| (at - cut.at).dot(cut.normal))
    }

    fn cut_away(&self) -> Option<CutAway> {
        self.cut.map(|cut| CutAway {
            normal: cut.normal,
            at: cut.at,
        })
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

/// A support the pointer ray meets.
struct Met<'a> {
    model: ObjectId,
    held: Held<'a>,
    grab: Grab,
}

impl Met<'_> {
    /// The spots of the tips the grab stands for.
    fn spots(&self) -> Vec<Spot> {
        let set = &self.held.supports.set;
        let tips = pick::tips_of(set, self.grab).into_iter();
        tips.map(|tip| set.tips[tip].spot).collect()
    }
}

/// The support under the pointer. `front` is what the picture shows there: a model that lies
/// nearer than the support hides it.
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
            sight.beyond(at) as f32
        };
        let grab = pick::grab(&held.supports.set, from, direction, slack, beyond)?;
        Some(Met {
            model: model.id,
            held,
            grab,
        })
    });
    let met = met.min_by(|a, b| a.grab.along_mm.total_cmp(&b.grab.along_mm))?;
    let hidden = front.filter(|hit| !hit.support).is_some_and(|hit| {
        let depth = (hit.point - ray.from).dot(ray.direction);
        f64::from(met.grab.along_mm) > depth + sight.slack_mm(hit.point)
    });
    (!hidden).then_some(met)
}

fn spot_value(spot: Spot) -> Value {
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

fn choose(cx: &mut PanelContext<'_>, model: ObjectId, spots: &[Spot]) {
    let spots = spots.iter().map(|&spot| spot_value(spot)).collect();
    let own = ParamValues::from([(name("spots"), Value::List(spots))]);
    run_on(cx, "support.select", model, own);
}

/// The chosen spots without `spots` when all of those are among them, else with them.
fn toggled(chosen: &[Spot], spots: Vec<Spot>) -> Vec<Spot> {
    if !spots.iter().all(|spot| chosen.contains(spot)) {
        return added(chosen, spots);
    }
    let left = chosen.iter().filter(|spot| !spots.contains(spot));
    left.copied().collect()
}

/// `spots` added to the chosen ones.
fn added(chosen: &[Spot], spots: Vec<Spot>) -> Vec<Spot> {
    let new = spots.into_iter().filter(|spot| !chosen.contains(spot));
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
#[derive(Clone, Copy)]
enum Then {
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

/// A held drag of a tip or a foot.
pub(super) struct SupportDrag {
    model: ObjectId,
    /// A tip of the support.
    spot: Spot,
    /// Whether the foot is dragged rather than the tip.
    foot: bool,
}

impl SupportDrag {
    fn ask(&self, sight: &Sight, pos: Pos2) -> GhostAsk {
        let spot = self.spot;
        if self.foot {
            let to = plate_point(&sight.camera, sight.point(pos), sight.viewport());
            GhostAsk::MoveFoot { spot, to }
        } else {
            let Ray { from, direction } = sight.ray(pos);
            GhostAsk::MoveTip {
                spot,
                from,
                direction,
                cut: sight.cut_away(),
            }
        }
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
            shape: self.shape,
            lean,
            cut: sight.cut_away(),
        }
    }
}

/// Some trees of a support mesh as a mesh of their own, made again when the trees change.
#[derive(Default)]
struct Highlight {
    source: Option<Arc<Mesh>>,
    trees: Arc<BTreeSet<usize>>,
    made: Option<Arc<Mesh>>,
}

impl Highlight {
    fn follow(
        &mut self,
        held: Held<'_>,
        trees: Arc<BTreeSet<usize>>,
        colour: [f32; 3],
    ) -> Option<Extra> {
        let same = self
            .source
            .as_ref()
            .is_some_and(|source| Arc::ptr_eq(source, held.mesh));
        if !same || self.trees != trees {
            let ends = &held.supports.set.tree_ends;
            let faces = trees.iter().flat_map(|&tree| {
                let start = tree.checked_sub(1).map_or(0, |before| ends[before]);
                &held.mesh.faces[start as usize..ends[tree] as usize]
            });
            self.made = copied(held.mesh, faces);
            self.source = Some(Arc::clone(held.mesh));
            self.trees = trees;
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
    ui.label(label);
    egui::ComboBox::from_id_salt(label)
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
    picked
}

/// What the view holds for the Support workspace between frames.
#[derive(Default)]
pub(super) struct SupportView {
    /// The ghost ask sent last, its model, whether the model had a result, and the supports it
    /// was sent for.
    asked: Option<(ObjectId, GhostAsk, bool, usize)>,
    pending: Option<Pending>,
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
        let spots: &[Spot] = if chosen.model == Some(model) {
            &chosen.spots
        } else {
            &[]
        };
        let frame = cx.evaluator().frames().end(model);
        self.kept.chosen(&held.supports.set, frame, spots)
    }

    /// Why the edit asked for at the pointer was not made, until the pointer moves away.
    pub(super) fn refusal(&mut self, pointer: Option<Pos2>) -> Option<&Message> {
        let near = |at: Pos2| pointer.is_some_and(|pos| pos.distance(at) <= SLACK_PT as f32);
        self.refused = self.refused.take().filter(|&(_, at)| near(at));
        self.refused.as_ref().map(|(why, _)| why)
    }

    /// The bar of the Support workspace: the type and shape of the supports the Add tool puts, or the
    /// type of the chosen ones. Returns what the Add tool puts from now on.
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
            return next;
        }
        let chosen = cx.session().supports().model;
        let model = models.iter().find(|model| Some(model.id) == chosen);
        if let Some(model) = model
            && let Some(held) = held(model)
            && let Some(current) = self.chosen(cx, model.id, held).type_name.clone()
        {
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
        let met = under(&sight, models, sight.ray(pos), front);
        self.refused = None;
        let shown = shown_model(cx.session());
        // The model the click is on, when it is not the one the tools work on.
        let other = front
            .map(|hit| hit.model)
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
                (None, Some(model)) => {
                    let ask = tooling.add_ask(&sight, pos);
                    self.wait(model, ask, Then::Place, pos);
                }
                (None, None) => {}
            }
            return;
        }
        let chosen = cx.session().supports().clone();
        let Some(met) = met else {
            if let Some(model) = chosen.model
                && !chosen.spots.is_empty()
                && !toggle
            {
                choose(cx, model, &[]);
            }
            match front {
                Some(hit) => select_model(cx, hit.model),
                None if chosen.spots.is_empty() && !toggle => select(cx, None),
                None => {}
            }
            return;
        };
        let mut spots = met.spots();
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
            choose(cx, met.model, &[]);
            return;
        }
        if toggle && kept {
            spots = toggled(&chosen.spots, spots);
        }
        select_model(cx, met.model);
        choose(cx, met.model, &spots);
    }

    /// Takes a box over `area`, which chooses every support in it that the cross-section leaves,
    /// hidden or not.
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
            pick::in_view(&held.supports.set, |at| {
                let at = placement.transform_point3(at.as_dvec3());
                let shown = sight.beyond(at) <= 0.0;
                let on_screen = sight.camera.project(at, sight.viewport());
                shown
                    && on_screen
                        .is_some_and(|at| at.cmpge(area.min).all() && at.cmple(area.max).all())
            })
        };
        // With a model to work on, the box is over its supports; else over the first it meets.
        let shown = shown_model(cx.session());
        let found = models
            .iter()
            .filter(|model| shown.is_none_or(|shown| model.id == shown))
            .find_map(|model| {
                let held = held(model)?;
                let tips = inside(held);
                (!tips.is_empty() || shown.is_some()).then_some((model.id, held, tips))
            });
        let Some((model, held, tips)) = found else {
            return;
        };
        let set = &held.supports.set;
        let mut spots: Vec<Spot> = tips.into_iter().map(|tip| set.tips[tip].spot).collect();
        let chosen = cx.session().supports();
        if add && chosen.model == Some(model) {
            spots = added(&chosen.spots, spots);
        }
        select_model(cx, model);
        choose(cx, model, &spots);
    }

    /// The drag a press at `pos` starts: of a tip or the foot of a chosen support.
    pub(super) fn press(
        &mut self,
        cx: &PanelContext<'_>,
        sight: Sight,
        models: &[Model],
        pos: Pos2,
        front: Option<&Hit>,
    ) -> Option<SupportDrag> {
        let met = under(&sight, models, sight.ray(pos), front)?;
        let set = &met.held.supports.set;
        let foot = match met.grab.part {
            Part::Tip(_) => false,
            Part::Foot => true,
            Part::Branch(_) | Part::Trunk => return None,
        };
        let chosen = &self.chosen(cx, met.model, met.held).tips;
        let tip = pick::tips_of(set, met.grab)
            .into_iter()
            .find(|tip| chosen.contains(tip))?;
        Some(SupportDrag {
            model: met.model,
            spot: set.tips[tip].spot,
            foot,
        })
    }

    /// Makes the edit of a drag that ends at `pos`, once its ghost is there.
    pub(super) fn release(&mut self, sight: Sight, drag: &SupportDrag, pos: Pos2) {
        self.wait(drag.model, drag.ask(&sight, pos), Then::Move, pos);
    }

    /// Chooses the support at `pos` for the menu of a right click, and says whether there is
    /// one.
    pub(super) fn menu_at(
        &mut self,
        cx: &mut PanelContext<'_>,
        sight: Sight,
        models: &[Model],
        pos: Pos2,
        front: Option<&Hit>,
    ) -> bool {
        let Some(met) = under(&sight, models, sight.ray(pos), front) else {
            return false;
        };
        let tips = pick::tips_of(&met.held.supports.set, met.grab);
        let chosen = &self.chosen(cx, met.model, met.held).tips;
        if !tips.iter().any(|tip| chosen.contains(tip)) {
            select_model(cx, met.model);
            choose(cx, met.model, &met.spots());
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

    /// Forgets an edit that waits for its ghost and why the last one was not made.
    pub(super) fn cancel(&mut self) {
        self.pending = None;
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
        let wanted = tooling.and_then(|tooling| {
            if let Some(pending) = &self.pending {
                return Some((pending.model, pending.ask.clone()));
            }
            let pos = pointer?;
            if let Some(drag) = drag {
                return Some((drag.model, drag.ask(&sight, pos)));
            }
            let adds = tooling.tool == SupportTool::Add && sight.rect.contains(pos);
            let model = shown_model(cx.session()).filter(|_| adds)?;
            Some((model, tooling.add_ask(&sight, pos)))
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
                Then::Place if fits => {
                    run_on(cx, "support.place", model, edit.values.clone());
                }
                Then::Move if fits => {
                    let command = match ask {
                        GhostAsk::MoveFoot { .. } => "support.move_foot",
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

    /// Takes Esc: it ends the wait for a new place, then the Add or Brace tool.
    pub(super) fn leave(&mut self, ui: &Ui, cx: &mut PanelContext<'_>, tool: SupportTool) {
        let waiting = asked_re_place(ui.ctx()).is_some();
        if (waiting || tool != SupportTool::Select)
            && !cx.keys_blocked()
            && !ui.ctx().text_edit_focused()
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.cancel();
            if waiting {
                ask_re_place(ui.ctx(), None);
            } else {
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
            let trees = Arc::clone(&self.chosen(cx, model.id, held).trees);
            if !trees.is_empty() {
                extras.extend(self.chosen.follow(held, trees, CHOSEN_COLOUR));
            }
        }
        let pointed = pointer
            .filter(|pos| sight.rect.contains(*pos))
            .and_then(|pos| under(&sight, models, sight.ray(pos), front))
            .map(|met| (met.held, Arc::new(BTreeSet::from([met.grab.tree]))))
            .or_else(|| {
                let (held, maker) = pointed_maker(ui, cx, models)?;
                Some((held, self.kept.made_by(&held.supports.set, maker)))
            });
        if let Some((held, trees)) = pointed {
            extras.extend(self.pointed.follow(held, trees, POINTED_COLOUR));
        }
        let ball = |at| Extra {
            mesh: Arc::clone(&BALL),
            placement: DAffine3::from_translation(at) * DAffine3::from_scale(DVec3::splat(BALL_MM)),
            colour: LOST_COLOUR,
            kind: ItemKind::Marking,
        };
        extras.extend(lost_places(cx, models).into_iter().map(ball));
        if let Some((mesh, placement)) = ghost.and_then(|ghost| ghost.made.as_ref().ok()) {
            extras.push(Extra {
                mesh: Arc::clone(mesh),
                placement: *placement,
                colour: GHOST_COLOUR,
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

/// Marks the islands of the shown model, the one gone to larger. A mark faces the viewer and
/// keeps its size.
pub(super) fn mark_islands(painter: &Painter, cx: &PanelContext<'_>, sight: Sight) {
    let Some(model) = shown_model(cx.session()) else {
        return;
    };
    let Some(checks) = cx.checks(model) else {
        return;
    };
    let current = cx.session().island();
    for (index, island) in checks.islands.iter().enumerate() {
        let Some(at) = sight.camera.project(island.at, sight.viewport()) else {
            continue;
        };
        let at = sight.rect.min + egui::vec2(at.x as f32, at.y as f32);
        let radius = if current == Some((model, index)) {
            CURRENT_ISLAND_PT
        } else {
            ISLAND_PT
        };
        let line = Stroke::new(2.0, Color32::from_rgb(255, 80, 60));
        painter.circle(at, radius, Color32::from_black_alpha(90), line);
    }
}
