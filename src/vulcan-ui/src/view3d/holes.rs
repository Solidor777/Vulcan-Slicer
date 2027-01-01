// SPDX-License-Identifier: AGPL-3.0-only
//! The Drain hole tool: the hole under the pointer, adding one by a click, choosing, dragging and
//! deleting holes, and the bar with their settings.
//!
//! The place under the pointer is found on a worker; the view uses the newest answer and never
//! waits for one.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{self, Id, Pos2, Ui};
use glam::{DAffine3, DVec3};
use vulcan_cmd::ghosts::HoleAsk;
use vulcan_cmd::{ParamValues, Session, Value};
use vulcan_geom::surface::SurfaceCache;
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::eval::MeshSource;
use vulcan_graph::{
    BodyRole, GestureId, Item, KindId, Message, ObjectId, ParamDef, ParamType, built_in_name, scene,
};
use vulcan_render::{Camera, CutPlane, GizmoDrawing, GizmoLine, ItemKind, Rgba};
use vulcan_task::{Queue, Task, TaskContext, TaskEnd};

use super::bars::{View3dText, named};
use super::picture::Extra;
use super::scene::Model;
use super::supports::{Sight, cut_away};
use super::{command_id, name};
use crate::control::input_unanswered;
use crate::editors::{show_field, take_cancelled_gestures, taken_back, with_help};
use crate::theme::{self, Role};
use crate::{EditorEnv, FieldValue, PanelContext, ParamEdit};

/// The key of the warning of a hole that meets no cavity.
const MEETS_NONE: &str = "ops.hole_meets_no_cavity";

/// How far beside a hole's rim the pointer still takes it, in points.
const RIM_PT: f64 = 6.0;

/// The width the bar keeps for its note, in points.
const NOTE_WIDTH: f32 = 170.0;

/// The straight pieces of the ring that shows a hole.
const RING_PIECES: usize = 48;

/// One hole of a Drain holes step, on one of the models that have the step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HoleRef {
    pub(crate) model: ObjectId,
    pub(crate) step: ObjectId,
    pub(crate) item: u32,
}

/// The picked hole, which the view marks, the list of a step marks and Delete takes out. It holds
/// while the project, the model selected last and the selected step stay as they were.
#[derive(Clone, Copy)]
struct Picked {
    project: u64,
    model_selected: Option<ObjectId>,
    step_selected: Option<ObjectId>,
    hole: HoleRef,
}

fn picked_id() -> egui::Id {
    egui::Id::unique("view3d.picked_hole")
}

/// Picks `hole`. When its model is not the one selected, the pick holds once the caller has
/// selected it.
pub(crate) fn pick_hole(ctx: &egui::Context, session: &Session, hole: HoleRef) {
    let selected = session.selection().primary();
    // Selecting another model leaves no step selected.
    let (model_selected, step_selected) = if selected == Some(hole.model) {
        (selected, session.selected_step())
    } else {
        (Some(hole.model), None)
    };
    let picked = Picked {
        project: session.project(),
        model_selected,
        step_selected,
        hole,
    };
    ctx.data_mut(|data| data.insert_temp(picked_id(), picked));
}

/// Picks no hole.
fn unpick(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove::<Picked>(picked_id()));
}

/// The picked hole, while what it was picked among is still selected and it is still there.
pub(crate) fn picked_hole(ctx: &egui::Context, session: &Session) -> Option<HoleRef> {
    let picked = ctx.data(|data| data.get_temp::<Picked>(picked_id()))?;
    let hole = picked.hole;
    let held = session.editor().document().object(hole.step);
    let there = match held.and_then(|step| step.value(&name("holes"))) {
        Some(Value::Items(items)) => items.iter().any(|item| item.number == hole.item),
        _ => false,
    };
    let same = picked.project == session.project()
        && picked.model_selected == session.selection().primary()
        && picked.step_selected == session.selected_step()
        && there;
    same.then_some(hole)
}

/// [`picked_hole`], forgetting one that no longer holds, so that it does not come back.
pub(crate) fn keep_picked_hole(ctx: &egui::Context, session: &Session) -> Option<HoleRef> {
    let picked = picked_hole(ctx, session);
    if picked.is_none() {
        unpick(ctx);
    }
    picked
}

/// One mesh a ray is cast on.
pub(super) struct Target {
    pub(super) model: ObjectId,
    pub(super) mesh: Arc<Mesh>,
    pub(super) placement: DAffine3,
}

/// What a ray was cast for.
#[derive(Clone, Copy, PartialEq)]
struct Aim {
    pos: Pos2,
    camera: Camera,
    cut: Option<CutPlane>,
}

/// The first surface a ray meets.
#[derive(Clone, Copy)]
pub(super) struct Met {
    pub(super) model: ObjectId,
    /// The place, in the model's imported coordinates.
    pub(super) spot: Spot,
    /// The same point in the world, and what takes imported coordinates there.
    pub(super) at: DVec3,
    pub(super) placement: DAffine3,
}

impl Met {
    /// The way the surface faces in the world, of length 1.
    pub(super) fn normal(&self) -> DVec3 {
        world_normal(&self.placement, self.spot)
    }
}

/// The way the surface faces at `spot` of a mesh that stands at `placement`, of length 1.
pub(super) fn world_normal(placement: &DAffine3, spot: Spot) -> DVec3 {
    (placement.matrix3.inverse().transpose() * spot.facing).normalize()
}

/// The rays of the pointer, cast on a worker one at a time.
#[derive(Default)]
pub(super) struct Caster {
    surfaces: Arc<SurfaceCache>,
    casting: Option<(Aim, Task<Option<Met>>)>,
    /// The newest answer and what it was cast for.
    answer: Option<(Aim, Option<Met>)>,
}

impl Caster {
    /// What the ray through `pos` meets on `targets`, once it is cast; until then none, and the
    /// ray is cast when no other one is.
    pub(super) fn ask(
        &mut self,
        cx: &PanelContext<'_>,
        sight: Sight,
        pos: Option<Pos2>,
        targets: impl FnOnce(&PanelContext<'_>) -> Vec<Target>,
    ) -> Option<Option<Met>> {
        if let Some((aim, task)) = &mut self.casting
            && let Some(end) = task.try_take()
        {
            if let TaskEnd::Done(met) = end {
                self.answer = Some((*aim, met));
            }
            self.casting = None;
        }
        let wanted = pos.map(|pos| Aim {
            pos,
            camera: sight.camera,
            cut: sight.cut,
        });
        let current = self
            .answer
            .filter(|(aim, _)| Some(*aim) == wanted)
            .map(|(_, met)| met);
        if current.is_none()
            && self.casting.is_none()
            && let Some(aim) = wanted
        {
            let targets = targets(cx);
            let ray = sight.camera.ray(sight.point(aim.pos), sight.viewport());
            let surfaces = Arc::clone(&self.surfaces);
            let task = cx
                .pool()
                .submit(Queue::Interface, "view.pointer_cast", move |task| {
                    cast(&targets, (ray.origin, ray.dir), aim.cut, &surfaces, task)
                });
            self.casting = Some((aim, task));
        }
        current
    }

    /// The newest answer, which may be of an earlier place of the pointer.
    pub(super) fn newest(&self) -> Option<Met> {
        self.answer.and_then(|(_, met)| met)
    }

    pub(super) fn busy(&self) -> bool {
        self.casting.is_some()
    }

    pub(super) fn surfaces(&self) -> Arc<SurfaceCache> {
        Arc::clone(&self.surfaces)
    }

    pub(super) fn clear(&mut self) {
        self.casting = None;
        self.answer = None;
    }
}

/// A drag of a hole over the surface.
struct HoleDrag {
    hole: HoleRef,
    gesture: GestureId,
    /// Where the button was let go, once it has been.
    released: Option<Pos2>,
}

/// The settings of the hole the next click adds.
#[derive(Clone, Copy)]
struct Shape {
    width_mm: f64,
    round: bool,
    sides: i64,
    plug: bool,
}

impl Default for Shape {
    fn default() -> Shape {
        Shape {
            width_mm: 3.0,
            round: true,
            sides: 6,
            plug: false,
        }
    }
}

/// The Drain hole tool of one view.
#[derive(Default)]
pub(super) struct HoleTool {
    shape: Shape,
    caster: Caster,
    /// A click that waits for its ray.
    clicked: Option<Pos2>,
    drag: Option<HoleDrag>,
    chosen: Option<HoleRef>,
    /// Whether `chosen` changed here and is not yet the picked hole.
    unsaid: bool,
    /// Whether the tool was on in the last frame.
    on: bool,
    /// The hole under the pointer while no button is down, which a drag takes.
    pressed: Option<HoleRef>,
    /// What the engine was last asked for.
    asked: Option<(ObjectId, HoleAsk)>,
}

/// The Drain holes steps of `model`, each with its holes.
fn holes_of<'a>(
    cx: &PanelContext<'a>,
    model: ObjectId,
) -> impl Iterator<Item = (ObjectId, &'a Item)> {
    let document = cx.session().editor().document();
    scene::steps_of(document, model)
        .into_iter()
        .filter_map(move |step| {
            let object = document.object(step)?;
            match object.value(&name("holes")) {
                Some(Value::Items(items)) if object.kind().to_string() == scene::HOLES => {
                    Some(items.iter().map(move |item| (step, item)))
                }
                _ => None,
            }
        })
        .flatten()
}

fn item_of<'a>(cx: &PanelContext<'a>, hole: HoleRef) -> Option<&'a Item> {
    holes_of(cx, hole.model)
        .find(|(step, item)| *step == hole.step && item.number == hole.item)
        .map(|(_, item)| item)
}

fn shape_of(item: &Item) -> Shape {
    let value = |id: &str| item.values.get(&built_in_name(id));
    let default = Shape::default();
    Shape {
        width_mm: match value("width") {
            Some(&Value::Number { value, .. }) => value,
            _ => default.width_mm,
        },
        round: value("round") != Some(&Value::Bool(false)),
        sides: match value("sides") {
            Some(&Value::Int(sides)) => sides,
            _ => default.sides,
        },
        plug: value("plug") == Some(&Value::Bool(true)),
    }
}

/// The holes of `model` that meet no cavity, as their steps warn.
fn holes_meeting_none<'a>(cx: &PanelContext<'a>, model: ObjectId) -> Vec<(ObjectId, &'a Item)> {
    let mut warned = HashMap::new();
    holes_of(cx, model)
        .filter(|(step, item)| {
            let number = Value::Int(item.number.into());
            warned
                .entry(*step)
                .or_insert_with(|| cx.evaluator().state(model, *step).warnings)
                .iter()
                .any(|warning: &Message| {
                    warning.key().to_string() == MEETS_NONE
                        && warning.args().get(&name("hole")) == Some(&number)
                })
        })
        .collect()
}

/// The meshes a hole of `model` is put on: the parts that come into its last Drain holes step,
/// which have no holes yet.
fn targets_of(cx: &PanelContext<'_>, model: &Model) -> Vec<Target> {
    let document = cx.session().editor().document();
    let drilling = scene::steps_of(document, model.id)
        .into_iter()
        .rfind(|&step| {
            let step = document.object(step);
            step.is_some_and(|step| step.kind().to_string() == scene::HOLES)
        });
    targets_before(cx, model, drilling)
}

/// The meshes that come into the step `step` of `model` while those are in memory, else and without
/// a step the parts as drawn.
pub(super) fn targets_before(
    cx: &PanelContext<'_>,
    model: &Model,
    step: Option<ObjectId>,
) -> Vec<Target> {
    let document = cx.session().editor().document();
    let drawn = &model.parts[..model.own];
    let Some(&(_, placement)) = drawn.first() else {
        return Vec::new();
    };
    let steps = scene::steps_of(document, model.id);
    let input = step
        .and_then(|step| steps.iter().position(|&known| known == step))
        .and_then(|at| steps.get(at.checked_sub(1)?))
        .and_then(|&from| cx.evaluator().parts(model.id, Some(from)).ok())
        .and_then(|parts| {
            parts
                .into_iter()
                .filter(|part| part.role == BodyRole::Part)
                .map(|part| match part.mesh {
                    MeshSource::Held(mesh) => Some(mesh),
                    MeshSource::Stored(_) => None,
                })
                .collect::<Option<Vec<_>>>()
        });
    let meshes = input.unwrap_or_else(|| drawn.iter().map(|(mesh, _)| Arc::clone(mesh)).collect());
    meshes
        .into_iter()
        .map(|mesh| Target {
            model: model.id,
            mesh,
            placement,
        })
        .collect()
}

/// The first surface of `targets` on the ray from `from` along `direction`, leaving out what
/// `cut` takes away.
pub(super) fn cast(
    targets: &[Target],
    (from, direction): (DVec3, DVec3),
    cut: Option<CutPlane>,
    surfaces: &SurfaceCache,
    task: &TaskContext,
) -> Option<Met> {
    let cut = cut.map(cut_away);
    let mut nearest: Option<(f64, Met)> = None;
    for target in targets {
        let tree = surfaces.of(&target.mesh, task).ok()?;
        let back = target.placement.inverse();
        let toward = back.transform_vector3(direction).normalize();
        let mut start = back.transform_point3(from);
        while let Some(hit) = tree.first_hit(&target.mesh, start, toward, f64::from(f32::MAX)) {
            let at = target.placement.transform_point3(hit.at);
            if cut.is_some_and(|cut| cut.beyond(at).iter().any(|&past| past > 0.0)) {
                // Past this face by more than the rounding of the mesh's numbers.
                start = hit.at + toward * 1e-3;
                continue;
            }
            let along = (at - from).dot(direction);
            if nearest.is_none_or(|(best, _)| along < best) {
                let spot = Spot {
                    at: hit.at,
                    facing: hit.normal,
                    origin: hit.origin,
                };
                let met = Met {
                    model: target.model,
                    spot,
                    at,
                    placement: target.placement,
                };
                nearest = Some((along, met));
            }
            break;
        }
    }
    nearest.map(|(_, met)| met)
}

/// The hole whose mouth or rim is at the place `met`.
fn hole_at(cx: &PanelContext<'_>, sight: &Sight, met: &Met) -> Option<HoleRef> {
    let slack = RIM_PT * sight.camera.pixel_size_at(met.at, sight.viewport());
    holes_of(cx, met.model)
        .filter_map(|(step, item)| {
            let spot = item
                .values
                .get(&built_in_name("spot"))
                .and_then(Value::as_spot)?;
            let middle = met.placement.transform_point3(spot.at);
            let off = middle.distance(met.at);
            let hole = HoleRef {
                model: met.model,
                step,
                item: item.number,
            };
            (off <= shape_of(item).width_mm / 2.0 + slack).then_some((off, hole))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, hole)| hole)
}

/// The ring of a hole of width `width_mm` at `spot`.
pub(super) fn ring(
    drawing: &mut GizmoDrawing,
    placement: &DAffine3,
    spot: Spot,
    width_mm: f64,
    colour: Rgba,
) {
    let middle = placement.transform_point3(spot.at);
    let normal = world_normal(placement, spot);
    let u = normal.any_orthonormal_vector() * (width_mm / 2.0);
    let v = normal.cross(u);
    let point = |piece: usize| {
        let angle = std::f64::consts::TAU * piece as f64 / RING_PIECES as f64;
        middle + u * angle.cos() + v * angle.sin()
    };
    drawing
        .lines
        .extend((0..RING_PIECES).map(|piece| GizmoLine {
            from: point(piece),
            to: point(piece + 1),
            colour,
        }));
}

fn run(
    cx: &mut PanelContext<'_>,
    command: &str,
    settings: ParamValues,
    gesture: Option<GestureId>,
) {
    cx.run_command(command_id(command), settings, gesture);
}

/// The settings that name `hole`'s item.
fn item_settings(hole: HoleRef) -> ParamValues {
    ParamValues::from([
        (name("step"), Value::Ref(Some(hole.step))),
        (name("setting"), Value::Text("holes".to_owned())),
        (name("item"), Value::Int(hole.item.into())),
    ])
}

fn set_item(
    cx: &mut PanelContext<'_>,
    hole: HoleRef,
    id: &str,
    value: Value,
    gesture: Option<GestureId>,
) {
    let mut settings = item_settings(hole);
    settings.insert(name("name"), Value::Text(id.to_owned()));
    settings.insert(name("value"), value);
    run(cx, "step.set_item", settings, gesture);
}

fn set_plug(cx: &mut PanelContext<'_>, hole: HoleRef, on: bool, gesture: Option<GestureId>) {
    let settings = ParamValues::from([
        (name("model"), Value::Ref(Some(hole.model))),
        (name("step"), Value::Ref(Some(hole.step))),
        (name("item"), Value::Int(hole.item.into())),
        (name("on"), Value::Bool(on)),
    ]);
    run(cx, "shape.set_plug", settings, gesture);
}

pub(super) fn select_model(cx: &mut PanelContext<'_>, model: ObjectId) {
    if cx.session().selection().primary() != Some(model) {
        let objects = Value::RefList(vec![model]);
        let settings = ParamValues::from([(name("objects"), objects)]);
        run(cx, "select.set", settings, None);
    }
}

/// What the bar and the picture show of the tool in one frame.
pub(super) struct Shown {
    /// The drill of the hole the next click makes, where there is a cavity behind it.
    pub(super) extras: Vec<Extra>,
    /// What to say beside the pointer about the hole under it.
    pub(super) note: Option<View3dText>,
}

impl HoleTool {
    /// Takes the ghost away, as when another tool is on. Turning the tool off also picks no hole.
    pub(super) fn leave(&mut self, ui: &Ui, cx: &mut PanelContext<'_>) {
        if std::mem::take(&mut self.on) {
            unpick(ui.ctx());
        }
        self.chosen = None;
        self.unsaid = false;
        self.pressed = None;
        self.clicked = None;
        self.drag = None;
        self.caster.clear();
        if let Some((model, _)) = self.asked.take() {
            cx.ask_hole(model, None);
        }
    }

    /// Whether a hole is chosen.
    pub(super) fn has_chosen(&self) -> bool {
        self.chosen.is_some()
    }

    /// Chooses no hole.
    pub(super) fn unchoose(&mut self) {
        self.chosen = None;
        self.unsaid = true;
    }

    /// A click of the picture at `pos`, acted on once its ray is cast.
    pub(super) fn click(&mut self, pos: Pos2) {
        self.clicked = Some(pos);
    }

    /// Starts dragging the hole that was pressed, if one was.
    pub(super) fn start_drag(&mut self) -> bool {
        self.drag = self.pressed.map(|hole| HoleDrag {
            hole,
            gesture: GestureId::fresh(),
            released: None,
        });
        if self.pressed.is_some() {
            // The answer at hand was cast on every model; a drag stays on the hole's own.
            self.caster.clear();
            self.chosen = self.pressed;
            self.unsaid = true;
        }
        self.drag.is_some()
    }

    /// The button of a drag was let go at `pos`.
    pub(super) fn release(&mut self, pos: Pos2) {
        if let Some(drag) = &mut self.drag {
            drag.released = Some(pos);
        }
    }

    /// Takes the dragged hole back to where the drag found it.
    pub(super) fn cancel(&mut self, cx: &mut PanelContext<'_>) {
        if let Some(drag) = self.drag.take() {
            cx.cancel_gesture(drag.gesture);
        }
    }

    /// Follows the pointer for one frame: casts its ray, acts on a click and a drag, asks for the
    /// ghost and draws the rings into `drawing`.
    pub(super) fn follow(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        models: &[Model],
        sight: Sight,
        pointer: Option<Pos2>,
        drawing: &mut GizmoDrawing,
    ) -> Shown {
        // A click or the end of a drag is looked at before the pointer.
        let released = self.drag.as_ref().and_then(|drag| drag.released);
        let held = self.drag.as_ref().map(|drag| drag.hole.model);
        let wanted = self.clicked.or(released).or(pointer);
        let current = self.caster.ask(cx, sight, wanted, |cx| {
            models
                .iter()
                .filter(|model| !model.faint && held.is_none_or(|held| held == model.id))
                .flat_map(|model| targets_of(cx, model))
                .collect()
        });
        self.on = true;
        if !self.unsaid {
            self.chosen = picked_hole(ui.ctx(), cx.session());
        }
        // A drag follows the pointer by the newest answer; a click and the end of a drag wait for
        // the answer of their own place.
        let acted = if self.drag.is_some() && released.is_none() {
            self.caster.newest().map(Some)
        } else {
            current
        };
        if let Some(met) = acted {
            let down = ui.input(|input| input.pointer.primary_down());
            self.act(cx, &sight, met, down);
        }
        if self.caster.busy() || self.clicked.is_some() || released.is_some() {
            ui.ctx().request_repaint();
        }
        if self.clicked.is_some()
            || self
                .drag
                .as_ref()
                .is_some_and(|drag| drag.released.is_some())
        {
            input_unanswered(ui.ctx());
        }
        if std::mem::take(&mut self.unsaid) {
            match self.chosen {
                Some(hole) => pick_hole(ui.ctx(), cx.session(), hole),
                None => unpick(ui.ctx()),
            }
        }
        self.drawn(ui.ctx(), cx, sight, models, pointer, drawing)
    }

    /// Does what the answer of a ray is for.
    fn act(&mut self, cx: &mut PanelContext<'_>, sight: &Sight, met: Option<Met>, down: bool) {
        let over = met.and_then(|met| hole_at(cx, sight, &met));
        if let Some(drag) = &self.drag {
            let (hole, gesture, released) = (drag.hole, drag.gesture, drag.released.is_some());
            if let Some(met) = met {
                let held = item_of(cx, hole)
                    .and_then(|item| item.values.get(&built_in_name("spot")))
                    .and_then(Value::as_spot);
                if held != Some(met.spot) {
                    let Spot { at, facing, origin } = met.spot;
                    let value = Value::Spot { at, facing, origin };
                    set_item(cx, hole, "spot", value, Some(gesture));
                }
            }
            if released {
                self.drag = None;
            }
            return;
        }
        if self.clicked.take().is_none() {
            if !down {
                self.pressed = over;
            }
            return;
        }
        self.chosen = over;
        self.unsaid = true;
        let Some(met) = met else {
            return;
        };
        select_model(cx, met.model);
        if over.is_some() {
            return;
        }
        let Spot { at, facing, origin } = met.spot;
        let Shape {
            width_mm,
            round,
            sides,
            plug,
        } = self.shape;
        let settings = ParamValues::from([
            (name("model"), Value::Ref(Some(met.model))),
            (name("spot"), Value::Spot { at, facing, origin }),
            (name("width"), Value::mm(width_mm)),
            (name("round"), Value::Bool(round)),
            (name("sides"), Value::Int(sides)),
            (name("plug"), Value::Bool(plug)),
        ]);
        run(cx, "shape.add_hole", settings, None);
    }

    /// Asks for the ghost of the hole under the pointer and draws it and the chosen hole.
    fn drawn(
        &mut self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        sight: Sight,
        models: &[Model],
        pointer: Option<Pos2>,
        drawing: &mut GizmoDrawing,
    ) -> Shown {
        if let Some(hole) = self.chosen
            && let Some(item) = item_of(cx, hole)
            && let Some(spot) = item
                .values
                .get(&built_in_name("spot"))
                .and_then(Value::as_spot)
            && let Some(model) = models.iter().find(|model| model.id == hole.model)
            && let Some((_, placement)) = model.parts.first()
        {
            ring(
                drawing,
                placement,
                spot,
                shape_of(item).width_mm,
                theme::line_colour(ctx, Role::ChosenMark),
            );
        }
        // A hole that meets no cavity changes nothing of the picture, so its ring marks it.
        let pointed = self
            .caster
            .newest()
            .filter(|_| pointer.is_some() && self.drag.is_none())
            .and_then(|met| hole_at(cx, &sight, &met));
        let mut note = None;
        for model in models.iter().filter(|model| !model.faint) {
            let Some((_, placement)) = model.parts.first() else {
                continue;
            };
            for (step, item) in holes_meeting_none(cx, model.id) {
                let hole = HoleRef {
                    model: model.id,
                    step,
                    item: item.number,
                };
                if pointed == Some(hole) {
                    note = Some(View3dText::NothingHollow);
                }
                let spot = item.values.get(&built_in_name("spot"));
                if self.chosen != Some(hole)
                    && let Some(spot) = spot.and_then(Value::as_spot)
                {
                    let colour = theme::line_colour(ctx, Role::New);
                    ring(drawing, placement, spot, shape_of(item).width_mm, colour);
                }
            }
        }
        // Over a hole there is nothing to add: a click chooses it.
        let under = self
            .caster
            .newest()
            .filter(|_| pointer.is_some() && self.drag.is_none())
            .filter(|met| hole_at(cx, &sight, met).is_none());
        let Some(met) = under else {
            if let Some((model, _)) = self.asked.take() {
                cx.ask_hole(model, None);
            }
            return Shown {
                extras: Vec::new(),
                note,
            };
        };
        let ask = HoleAsk {
            spot: met.spot,
            width_mm: self.shape.width_mm,
            sides: (!self.shape.round).then_some(self.shape.sides as u32),
        };
        if self.asked != Some((met.model, ask)) {
            cx.ask_hole(met.model, Some(ask));
            self.asked = Some((met.model, ask));
        }
        let new = theme::line_colour(ctx, Role::New);
        ring(drawing, &met.placement, met.spot, ask.width_mm, new);
        let ghost = cx.hole_ghost().filter(|ghost| ghost.model == met.model);
        let extras = ghost
            .and_then(|ghost| {
                Some(Extra {
                    mesh: Arc::clone(ghost.drill.as_ref()?),
                    placement: ghost.to_plate,
                    colour: theme::mesh_colour(ctx, Role::New),
                    kind: ItemKind::Ghost,
                })
            })
            .into_iter()
            .collect();
        Shown { extras, note }
    }

    /// What the bar says about the place under the pointer.
    fn note(&self, cx: &PanelContext<'_>) -> Option<View3dText> {
        let (model, ask) = self.asked?;
        let ghost = cx.hole_ghost()?;
        if ghost.model != model || ghost.ask != ask || ghost.drill.is_some() {
            return None;
        }
        Some(if ghost.closed {
            View3dText::NoCavity
        } else {
            View3dText::OpenModel
        })
    }

    /// The bar: the settings of the chosen hole, else of the one the next click adds.
    pub(super) fn bar(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let chosen = self
            .chosen
            .and_then(|hole| Some((hole, shape_of(item_of(cx, hole)?))));
        let mut shape = chosen.map_or(self.shape, |(_, shape)| shape);
        for def in hole_defs(cx) {
            let value = match def.name.as_str() {
                "width" => Value::mm(shape.width_mm),
                "round" => Value::Bool(shape.round),
                "sides" if !shape.round => Value::Int(shape.sides),
                "plug" => Value::Bool(shape.plug),
                _ => continue,
            };
            let env = EditorEnv {
                strings: cx.strings(),
                enabled: true,
            };
            let salt = ("hole", chosen.map(|(hole, _)| hole.item));
            let typed = named(ui, &[&def.label], |ui| {
                ui.push_id(salt, |ui| {
                    let value = FieldValue::Single(value.clone());
                    let (typed, field) = show_field(ui, &def, &value, &env);
                    with_help(field, &def.help);
                    typed
                })
            });
            if chosen.is_none() {
                // The shape of the next hole is no part of the project.
                let gesture = typed.as_ref().and_then(|typed| typed.gesture);
                let field = Id::unique(("hole", def.name.as_str()));
                if let Some(before) = taken_back(ui.ctx(), field, shape, gesture) {
                    shape = before;
                    self.shape = before;
                    continue;
                }
            }
            let Some(typed) = typed else {
                continue;
            };
            let ParamEdit::Set(new) = typed.edit else {
                continue;
            };
            if new == value {
                continue;
            }
            match new {
                Value::Number { value, .. } => shape.width_mm = value,
                Value::Bool(on) if def.name.as_str() == "round" => shape.round = on,
                Value::Bool(on) => shape.plug = on,
                Value::Int(sides) => shape.sides = sides,
                _ => continue,
            }
            match chosen {
                Some((hole, _)) if def.name.as_str() == "plug" => {
                    set_plug(cx, hole, shape.plug, typed.gesture);
                }
                Some((hole, _)) => {
                    set_item(
                        cx,
                        hole,
                        def.name.as_str(),
                        new_value(&def, shape),
                        typed.gesture,
                    );
                }
                None => self.shape = shape,
            }
        }
        for gesture in take_cancelled_gestures(ui.ctx()) {
            cx.cancel_gesture(gesture);
        }
        // The place for the note is always there: a bar that grew with it would move the picture
        // under the pointer, and with it the place the note is about.
        let note = self.note(cx).map_or("", |note| cx.strings().text(note));
        let room = [NOTE_WIDTH, ui.spacing().interact_size.y];
        ui.add_sized(room, egui::Label::new(note).truncate());
    }
}

/// The value `shape` holds for the setting of `def`.
fn new_value(def: &ParamDef, shape: Shape) -> Value {
    match def.name.as_str() {
        "width" => Value::mm(shape.width_mm),
        "round" => Value::Bool(shape.round),
        "sides" => Value::Int(shape.sides),
        _ => Value::Bool(shape.plug),
    }
}

/// The settings of a hole, as the Drain holes step has them.
fn hole_defs(cx: &PanelContext<'_>) -> Vec<ParamDef> {
    let kind = KindId::parse(scene::HOLES).expect("a built-in kind id is valid");
    let catalog = cx.session().editor().catalog();
    let holes = catalog
        .kind(&kind)
        .and_then(|kind| kind.params.get(&name("holes")));
    match holes.map(|def| &def.ty) {
        Some(ParamType::Items { kinds, .. }) => kinds
            .first()
            .map_or_else(Vec::new, |kind| kind.params.defs().to_vec()),
        _ => Vec::new(),
    }
}
