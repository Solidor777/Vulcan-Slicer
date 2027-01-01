// SPDX-License-Identifier: AGPL-3.0-only
//! The Paint tool: the ring under the pointer, the strokes of a drag, fills, the tint of the
//! painted places and the tool's bar.
//!
//! A drag's rays are cast on a worker along the whole way of the pointer, so that a fast drag
//! leaves no gap. The tint is worked out on a worker too: the faces near the paint are split as
//! those of a skin are, and the pieces inside the paint are copied a little above the surface.

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Id, Key, Modifiers, Pos2, Ui};
use glam::{DAffine3, DVec3, Vec3};
use vulcan_cmd::{CommandDef, ParamValues, Registrar, RegistryError, Session, Value, paint_marks};
use vulcan_geom::anchor::Surface;
use vulcan_geom::paint::{FoundMark, PaintMark, find_paint};
use vulcan_geom::skin::{Pattern, Skin, SkinSettings, skinned};
use vulcan_geom::surface::SurfaceCache;
use vulcan_geom::{FaceSet, Mesh, Spot};
use vulcan_graph::{GestureId, Item, KindId, ObjectId, ParamDef, ParamType, built_in_name, scene};
use vulcan_render::{GizmoDrawing, ItemKind};
use vulcan_task::{Cancelled, Queue, Task, TaskContext, TaskEnd};

use super::bars::{View3dText, named};
use super::holes::{Caster, Met, Target, cast, ring, select_model, targets_before};
use super::picture::Extra;
use super::scene::Model;
use super::section::{options, param, schema};
use super::supports::Sight;
use super::{Shared, chosen, command_id, lock, name};
use crate::TextKey;
use crate::control::input_unanswered;
use crate::editors::{show_field, taken_back, with_help};
use crate::graph::name_of;
use crate::theme::{self, Role};
use crate::{EditorEnv, FieldValue, PanelContext, ParamEdit};

/// The widths of the brush, mm.
const LEAST_MM: f64 = 0.2;
const MOST_MM: f64 = 100.0;

/// How much `[` and `]` change the width of the brush.
const KEY_STEP: f64 = 1.25;

/// The most faces of a mesh that is split for the tint.
const MOST_FACES: usize = 2_000_000;

/// How far above the surface the tint and the band stand, mm, so that the surface does not show
/// through them.
const ABOVE_MM: f64 = 0.02;

/// The corners of one round end of the band.
const DISC_CORNERS: usize = 16;

/// What the brush paints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaintTarget {
    Skin,
    Supports,
}

impl PaintTarget {
    /// Every target with its choice id, name, hover text and the kind of its step.
    pub(super) const ALL: [(PaintTarget, &str, View3dText, View3dText, &str); 2] = [
        (
            PaintTarget::Skin,
            "skin",
            View3dText::PaintSkin,
            View3dText::PaintSkinHelp,
            scene::SKIN,
        ),
        (
            PaintTarget::Supports,
            "supports",
            View3dText::PaintSupports,
            View3dText::PaintSupportsHelp,
            scene::SUPPORTS,
        ),
    ];

    /// The kind of the step this target is painted on.
    fn kind(self) -> &'static str {
        match self {
            PaintTarget::Skin => scene::SKIN,
            PaintTarget::Supports => scene::SUPPORTS,
        }
    }
}

/// Registers `view.paint_target`, which chooses what the brush paints and selects the step of it
/// on the selected model.
pub(super) fn register(
    registrar: &mut Registrar<'_>,
    shared: &Arc<Mutex<Shared>>,
) -> Result<(), RegistryError> {
    let held = Arc::clone(shared);
    let id = command_id("view.paint_target");
    let command = CommandDef::new(id, "Paint target", move |context, params| {
        let id = chosen(params, "target");
        let Some((target, ..)) = PaintTarget::ALL
            .into_iter()
            .find(|(_, known, ..)| *known == id)
        else {
            return Ok(());
        };
        {
            let mut shared = lock(&held);
            shared.paint_target = Some(target);
            shared.paint_for = None;
        }
        let session = context.session();
        if let Some(model) = session.selection().primary() {
            let step = step_for(session, model, target);
            context.select_step(step);
        }
        Ok(())
    });
    let ids = PaintTarget::ALL.map(|(_, id, label, ..)| (id, label.english()));
    let def = param(
        "target",
        "Target",
        options(&ids),
        Value::Choice(ids[0].0.to_owned()),
    );
    registrar.command(command.with_params(schema(vec![def])).internal())
}

/// The last step of `model` that `target` is painted on.
pub(super) fn step_for(
    session: &Session,
    model: ObjectId,
    target: PaintTarget,
) -> Option<ObjectId> {
    let document = session.editor().document();
    scene::steps_of(document, model).into_iter().rfind(|&step| {
        let step = document.object(step);
        step.is_some_and(|step| step.kind().to_string() == target.kind())
    })
}

/// Where a choice of what to paint was made. The choice holds there only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ChosenFor {
    project: u64,
    /// Whether the Support and whether the Preview workspace shows the view.
    workspace: (bool, bool),
    /// The model chosen for; none while none has been selected since the choice.
    model: Option<ObjectId>,
}

impl ChosenFor {
    /// The place of the project of `session` in `workspace` with `model` selected.
    pub(super) fn new(session: &Session, workspace: (bool, bool), model: Option<ObjectId>) -> Self {
        ChosenFor {
            project: session.project(),
            workspace,
            model,
        }
    }

    /// Whether `now` is another project, workspace or model than this one.
    pub(super) fn left(self, now: ChosenFor) -> bool {
        let another_model = self
            .model
            .zip(now.model)
            .is_some_and(|(before, now)| before != now);
        self.project != now.project || self.workspace != now.workspace || another_model
    }

    /// This place, with the model of `before` while no model is selected.
    pub(super) fn keeping(self, before: Option<ChosenFor>) -> ChosenFor {
        ChosenFor {
            model: self.model.or_else(|| before?.model),
            ..self
        }
    }

    /// The model chosen for.
    pub(super) fn model(self) -> Option<ObjectId> {
        self.model
    }
}

/// What a selected Skin or Supports step makes the brush paint.
pub(super) fn selected_target(session: &Session) -> Option<PaintTarget> {
    let step = session
        .editor()
        .document()
        .object(session.selected_step()?)?;
    let kind = step.kind().to_string();
    let mut all = PaintTarget::ALL.into_iter();
    all.find(|(.., known)| *known == kind)
        .map(|(target, ..)| target)
}

/// The model a stroke paints and the step it was found for.
#[derive(Clone, Copy)]
struct Painting {
    model: ObjectId,
    step: Option<ObjectId>,
}

/// The stroke of the drag under way.
struct Stroke {
    erase: bool,
    size_mm: f64,
    gesture: GestureId,
    /// Where the pointer has been that no ray was cast for yet.
    way: Vec<Pos2>,
    /// Where the last ray went.
    cast_to: Option<Pos2>,
    casting: Option<Task<Vec<Met>>>,
    on: Option<Painting>,
    spots: Vec<Spot>,
    /// The button has been let go.
    released: bool,
}

/// The band that shows a stroke until the tint does.
struct Band {
    radius_mm: f64,
    erase: bool,
    /// Each place and the way the surface faces there, in the world.
    balls: Vec<(DVec3, DVec3)>,
    mesh: Option<Arc<Mesh>>,
}

/// What a tint is made from.
struct TintOf {
    project: u64,
    model: ObjectId,
    step: ObjectId,
    items: Vec<Item>,
    parts: Vec<(Arc<Mesh>, DAffine3)>,
    above_mm: f64,
}

impl TintOf {
    fn same(&self, other: &TintOf) -> bool {
        self.project == other.project
            && self.model == other.model
            && self.step == other.step
            && self.above_mm == other.above_mm
            && self.items == other.items
            && self.parts.len() == other.parts.len()
            && self
                .parts
                .iter()
                .zip(&other.parts)
                .all(|(a, b)| Arc::ptr_eq(&a.0, &b.0) && a.1 == b.1)
    }
}

type Tinted = Vec<(Arc<Mesh>, DAffine3)>;

/// The Paint tool of one view, and the tint of painted places.
pub(super) struct PaintTool {
    /// What the brush was last told to paint.
    pub(super) target: Option<PaintTarget>,
    /// The model `target` was chosen for; none while it holds for the next one painted.
    pub(super) chosen_on: Option<ObjectId>,
    size_mm: f64,
    /// The angle of a fill, radians.
    angle: f64,
    fill: bool,
    erase: bool,
    caster: Caster,
    stroke: Option<Stroke>,
    band: Option<Band>,
    /// A click of the fill that waits for its ray, and whether it erases.
    clicked: Option<(Pos2, bool)>,
    tinting: Option<(TintOf, Task<Option<Tinted>>)>,
    tint: Option<(TintOf, Tinted)>,
    surfaces: Arc<SurfaceCache>,
}

impl Default for PaintTool {
    fn default() -> PaintTool {
        PaintTool {
            target: None,
            chosen_on: None,
            size_mm: 5.0,
            angle: 30.0_f64.to_radians(),
            fill: false,
            erase: false,
            caster: Caster::default(),
            stroke: None,
            band: None,
            clicked: None,
            tinting: None,
            tint: None,
            surfaces: Arc::default(),
        }
    }
}

/// What the brush paints on `model`: the `target`, but nothing on another model than the one it
/// was chosen for.
fn target_on(
    target: Option<PaintTarget>,
    chosen_on: Option<ObjectId>,
    model: ObjectId,
) -> Option<PaintTarget> {
    target.filter(|_| chosen_on.is_none_or(|chosen| chosen == model))
}

fn holds_paint(cx: &PanelContext<'_>, step: ObjectId) -> bool {
    let step = cx.session().editor().document().object(step);
    step.is_some_and(|step| {
        let kind = step.kind().to_string();
        kind == scene::SKIN || kind == scene::SUPPORTS
    })
}

/// The selected Skin or Supports step, when it is one of `model`.
fn selected_painted(cx: &PanelContext<'_>, model: ObjectId) -> Option<ObjectId> {
    let chain = scene::steps_of(cx.session().editor().document(), model);
    let selected = cx.session().selected_step();
    selected.filter(|&step| chain.contains(&step) && holds_paint(cx, step))
}

/// What painting `model` writes to: the selected Skin or Supports step, else the last step of
/// `target`, where a Skin step is added without one. None while nothing can be painted.
fn painting(
    cx: &PanelContext<'_>,
    model: ObjectId,
    target: Option<PaintTarget>,
) -> Option<Painting> {
    let step = match selected_painted(cx, model) {
        Some(step) => Some(step),
        None => match target? {
            PaintTarget::Skin => step_for(cx.session(), model, PaintTarget::Skin),
            PaintTarget::Supports => Some(step_for(cx.session(), model, PaintTarget::Supports)?),
        },
    };
    Some(Painting { model, step })
}

/// The step of `model` that is painted; none while nothing is, or where painting adds one.
fn painted_step(
    cx: &PanelContext<'_>,
    model: ObjectId,
    target: Option<PaintTarget>,
) -> Option<ObjectId> {
    painting(cx, model, target).and_then(|painting| painting.step)
}

fn items<'a>(cx: &PanelContext<'a>, step: ObjectId) -> &'a [Item] {
    let object = cx.session().editor().document().object(step);
    match object.and_then(|object| object.value(&name("paint"))) {
        Some(Value::Items(items)) => items,
        _ => &[],
    }
}

/// The meshes a ray for painting is cast on: of `only`, or of every model that can be painted.
fn targets(
    cx: &PanelContext<'_>,
    models: &[Model],
    only: Option<ObjectId>,
    target: Option<PaintTarget>,
) -> Vec<Target> {
    models
        .iter()
        .filter(|model| !model.faint && only.is_none_or(|only| only == model.id))
        .flat_map(|model| targets_before(cx, model, painted_step(cx, model.id, target)))
        .collect()
}

fn run(
    cx: &mut PanelContext<'_>,
    command: &str,
    painting: Painting,
    mut settings: ParamValues,
    gesture: Option<GestureId>,
) {
    settings.insert(name("model"), Value::Ref(Some(painting.model)));
    if let Some(step) = painting.step {
        settings.insert(name("step"), Value::Ref(Some(step)));
    }
    cx.run_command(command_id(command), settings, gesture);
}

impl PaintTool {
    /// Takes the ring away, as when another tool is on.
    pub(super) fn leave(&mut self) {
        self.stroke = None;
        self.clicked = None;
        self.caster.clear();
    }

    /// A press that drags: paints, or with `shift` erases. A fill is made by a click only.
    pub(super) fn start_drag(&mut self, press: Pos2, shift: bool) -> bool {
        if self.fill {
            return false;
        }
        self.band = None;
        self.stroke = Some(Stroke {
            erase: self.erase || shift,
            size_mm: self.size_mm,
            gesture: GestureId::fresh(),
            way: vec![press],
            cast_to: None,
            casting: None,
            on: None,
            spots: Vec::new(),
            released: false,
        });
        true
    }

    /// A click of the picture at `pos`: one dab of the brush, or a fill.
    pub(super) fn click(&mut self, pos: Pos2, shift: bool) {
        if self.fill {
            self.clicked = Some((pos, self.erase || shift));
        } else if self.start_drag(pos, shift) {
            self.release();
        }
    }

    pub(super) fn release(&mut self) {
        if let Some(stroke) = &mut self.stroke {
            stroke.released = true;
        }
    }

    /// Takes back everything the drag has painted.
    pub(super) fn cancel(&mut self, cx: &mut PanelContext<'_>) {
        if let Some(stroke) = self.stroke.take() {
            cx.cancel_gesture(stroke.gesture);
            self.band = None;
        }
    }

    /// Follows the pointer for one frame: paints along its way, acts on a fill and draws the ring
    /// into `drawing`. With `only` the brush paints that model alone.
    pub(super) fn follow(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        (models, only): (&[Model], Option<ObjectId>),
        sight: Sight,
        pointer: Option<Pos2>,
        drawing: &mut GizmoDrawing,
    ) {
        self.keys(ui, cx);
        self.paint(ui, cx, (models, only), sight);
        let wanted = self.clicked.map(|(pos, _)| pos).or(pointer);
        let target = self.target;
        let current = self
            .caster
            .ask(cx, sight, wanted, |cx| targets(cx, models, only, target));
        if let Some(met) = current
            && let Some((_, erase)) = self.clicked.take()
            && let Some(met) = met
        {
            self.filled(cx, met, erase);
        }
        if self.caster.busy() || self.clicked.is_some() || self.stroke.is_some() {
            ui.ctx().request_repaint();
        }
        if self.clicked.is_some() || self.stroke.as_ref().is_some_and(|stroke| stroke.released) {
            input_unanswered(ui.ctx());
        }
        if let Some(met) = self.caster.newest().filter(|_| pointer.is_some()) {
            let colour = theme::line_colour(ui.ctx(), Role::Paint);
            ring(drawing, &met.placement, met.spot, self.size_mm, colour);
        }
    }

    /// Changes the width of the brush by `[` and `]`.
    fn keys(&mut self, ui: &Ui, cx: &PanelContext<'_>) {
        if cx.keys_blocked() || ui.ctx().text_edit_focused() {
            return;
        }
        for (key, factor) in [
            (Key::OpenBracket, 1.0 / KEY_STEP),
            (Key::CloseBracket, KEY_STEP),
        ] {
            if ui.input_mut(|input| input.consume_key(Modifiers::NONE, key)) {
                let size = (self.size_mm * factor * 10.0).round() / 10.0;
                self.size_mm = size.clamp(LEAST_MM, MOST_MM);
            }
        }
    }

    fn filled(&self, cx: &mut PanelContext<'_>, met: Met, erase: bool) {
        let target = target_on(self.target, self.chosen_on, met.model);
        let painting = painting(cx, met.model, target);
        // A model that takes no paint is selected too, so that the bar says so.
        if painting.is_some() || self.target.is_some() {
            select_model(cx, met.model);
        }
        let Some(painting) = painting else {
            return;
        };
        let Spot { at, facing, origin } = met.spot;
        let angle = Value::Number {
            value: self.angle,
            unit: vulcan_graph::Unit::Radian,
        };
        let settings = ParamValues::from([
            (name("spot"), Value::Spot { at, facing, origin }),
            (name("angle"), angle),
            (name("erase"), Value::Bool(erase)),
        ]);
        run(cx, "shape.fill", painting, settings, None);
    }

    /// Takes in the places the rays of the stroke have met, paints them and casts the next rays.
    fn paint(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        (models, only): (&[Model], Option<ObjectId>),
        sight: Sight,
    ) {
        let Some(stroke) = &mut self.stroke else {
            return;
        };
        if !stroke.released {
            ui.input(|input| {
                let moved = input.events.iter().filter_map(|event| match event {
                    egui::Event::PointerMoved(pos) => Some(*pos),
                    _ => None,
                });
                stroke
                    .way
                    .extend(moved.filter(|&pos| sight.rect.contains(pos)));
            });
        }
        let met = match stroke.casting.as_mut().and_then(Task::try_take) {
            Some(end) => {
                stroke.casting = None;
                match end {
                    TaskEnd::Done(met) => met,
                    TaskEnd::Cancelled | TaskEnd::Panicked(_) => Vec::new(),
                }
            }
            None => Vec::new(),
        };
        let apart = stroke.size_mm / 4.0;
        let painted = stroke.spots.len();
        for met in met {
            if stroke.on.is_none() {
                let target = target_on(self.target, self.chosen_on, met.model);
                stroke.on = painting(cx, met.model, target);
                // A model that takes no paint is selected too, so that the bar says so.
                if stroke.on.is_some() || self.target.is_some() {
                    select_model(cx, met.model);
                }
            }
            if stroke.on.is_none_or(|painting| painting.model != met.model) {
                continue;
            }
            let band = self.band.get_or_insert_with(|| Band {
                radius_mm: stroke.size_mm / 2.0,
                erase: stroke.erase,
                balls: Vec::new(),
                mesh: None,
            });
            if band
                .balls
                .last()
                .is_none_or(|(last, _)| last.distance(met.at) >= apart)
            {
                band.balls.push((met.at, met.normal()));
                band.mesh = None;
                stroke.spots.push(met.spot);
            }
        }
        if stroke.spots.len() > painted
            && let Some(painting) = stroke.on
        {
            let spots = stroke.spots.iter().map(|&spot| {
                let Spot { at, facing, origin } = spot;
                Value::Spot { at, facing, origin }
            });
            let settings = ParamValues::from([
                (name("spots"), Value::List(spots.collect())),
                (name("size"), Value::mm(stroke.size_mm)),
                (name("erase"), Value::Bool(stroke.erase)),
            ]);
            run(cx, "shape.paint", painting, settings, Some(stroke.gesture));
        }
        if stroke.casting.is_none() && !stroke.way.is_empty() {
            let way: Vec<Pos2> = stroke
                .cast_to
                .into_iter()
                .chain(stroke.way.drain(..))
                .collect();
            let first = stroke.cast_to.is_none();
            stroke.cast_to = way.last().copied();
            let on = stroke.on.map(|painting| painting.model);
            let targets = targets(cx, models, on.or(only), self.target);
            // Rays stand closer on the screen than the places of the stroke do on the surface.
            let near = self
                .band
                .as_ref()
                .and_then(|band| band.balls.last())
                .map_or(sight.camera.target, |(at, _)| *at);
            let pixel_mm = sight.camera.pixel_size_at(near, sight.viewport());
            let step = (apart / 2.0 / pixel_mm).max(1.0) as f32;
            let mut places: Vec<Pos2> =
                way.first().copied().filter(|_| first).into_iter().collect();
            for pair in way.windows(2) {
                let count = (pair[0].distance(pair[1]) / step).ceil().max(1.0) as u32;
                places
                    .extend((1..=count).map(|at| pair[0].lerp(pair[1], at as f32 / count as f32)));
            }
            let rays: Vec<_> = places
                .into_iter()
                .map(|pos| sight.camera.ray(sight.point(pos), sight.viewport()))
                .collect();
            let surfaces = self.caster.surfaces();
            let cut = sight.cut;
            let task = cx
                .pool()
                .submit(Queue::Interface, "view.stroke_cast", move |task| {
                    rays.iter()
                        .take_while(|_| task.check().is_ok())
                        .filter_map(|ray| {
                            cast(&targets, (ray.origin, ray.dir), cut, &surfaces, task)
                        })
                        .collect()
                });
            stroke.casting = Some(task);
        }
        if stroke.released && stroke.casting.is_none() && stroke.way.is_empty() {
            self.stroke = None;
        }
    }

    /// The tint of the painted places and the band of the stroke under way. `on` is whether the
    /// tool is on; without it only the selected step's paint shows.
    pub(super) fn shown(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        models: &[Model],
        on: bool,
    ) -> Vec<Extra> {
        let wanted = self.wanted(cx, models, on);
        if let Some((_, task)) = &mut self.tinting
            && let Some(end) = task.try_take()
            && let Some((of, _)) = self.tinting.take()
            && let TaskEnd::Done(Some(tinted)) = end
        {
            self.tint = Some((of, tinted));
        }
        let Some(wanted) = wanted else {
            self.tinting = None;
            self.tint = None;
            if self.stroke.is_none() {
                self.band = None;
            }
            return self.band_extra(ui.ctx()).into_iter().collect();
        };
        self.tint = self.tint.take().filter(|(of, _)| {
            of.project == wanted.project && of.model == wanted.model && of.step == wanted.step
        });
        let current = self.tint.as_ref().is_some_and(|(of, _)| of.same(&wanted));
        if current && self.stroke.is_none() {
            self.band = None;
        }
        if !current && self.tinting.is_none() {
            let parts = wanted.parts.clone();
            let settings =
                ParamValues::from([(built_in_name("paint"), Value::Items(wanted.items.clone()))]);
            let above_mm = wanted.above_mm;
            let surfaces = Arc::clone(&self.surfaces);
            let task = cx
                .pool()
                .submit(Queue::LivePreview, "view.paint_tint", move |task| {
                    let marks = paint_marks(&settings);
                    tinted(&parts, &marks, above_mm, &surfaces, task).ok()
                });
            self.tinting = Some((wanted, task));
        }
        if self.tinting.is_some() {
            ui.ctx().request_repaint();
        }
        let paint = theme::mesh_colour(ui.ctx(), Role::Paint);
        let tint = self.tint.iter().flat_map(|(_, tinted)| tinted);
        let mut extras: Vec<Extra> = tint
            .map(|(mesh, placement)| Extra {
                mesh: Arc::clone(mesh),
                placement: *placement,
                colour: paint,
                kind: ItemKind::Marking,
            })
            .collect();
        extras.extend(self.band_extra(ui.ctx()));
        extras
    }

    /// What the tint is to be made from now; none while nothing painted is to show.
    fn wanted(&self, cx: &PanelContext<'_>, models: &[Model], on: bool) -> Option<TintOf> {
        let id = cx.session().selection().primary()?;
        let model = models.iter().find(|model| model.id == id)?;
        let step = if on {
            painted_step(cx, id, self.target)
        } else {
            selected_painted(cx, id)
        }?;
        let items = items(cx, step);
        if items.is_empty() {
            return None;
        }
        // A skin that is drawn pushes the surface out by up to its depth.
        let dressed = model
            .look
            .iter()
            .zip(&model.parts)
            .any(|(a, b)| !Arc::ptr_eq(&a.0, &b.0));
        let depth_mm = cx
            .evaluator()
            .drawn(id)
            .filter(|_| dressed)
            .into_iter()
            .flat_map(|drawn| drawn.bodies.bodies.clone())
            .filter_map(|body| body.skin.map(|skin| f64::from(skin.settings.depth_mm)))
            .fold(0.0, f64::max);
        Some(TintOf {
            project: cx.session().project(),
            model: id,
            step,
            items: items.to_vec(),
            parts: targets_before(cx, model, Some(step))
                .into_iter()
                .map(|target| (target.mesh, target.placement))
                .collect(),
            above_mm: ABOVE_MM + depth_mm,
        })
    }

    fn band_extra(&mut self, ctx: &egui::Context) -> Option<Extra> {
        let band = self.band.as_mut()?;
        if band.mesh.is_none() && !band.balls.is_empty() {
            band.mesh = Some(Arc::new(ribbon(&band.balls, band.radius_mm)));
        }
        Some(Extra {
            mesh: Arc::clone(band.mesh.as_ref()?),
            placement: DAffine3::IDENTITY,
            colour: theme::mesh_colour(ctx, if band.erase { Role::Erase } else { Role::Paint }),
            kind: ItemKind::Marking,
        })
    }

    /// The bar: what to paint, where `choose` lets that be changed, the brush, how it paints and
    /// which step it paints.
    pub(super) fn bar(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        models: &[Model],
        choose: bool,
    ) {
        let model = cx.session().selection().primary();
        // Supports are painted on a model that has a step of them: the selected one, else any.
        let supports = models
            .iter()
            .filter(|known| model.is_none_or(|model| model == known.id))
            .any(|known| step_for(cx.session(), known.id, PaintTarget::Supports).is_some());
        let lit = self
            .target
            .filter(|&target| target == PaintTarget::Skin || supports);
        if choose {
            for (target, id, label, help, _) in PaintTarget::ALL {
                let enabled = target == PaintTarget::Skin || supports;
                let button =
                    egui::Button::selectable(lit == Some(target), cx.strings().text(label));
                let response = ui
                    .add_enabled(enabled, button)
                    .on_hover_text(cx.strings().text(help))
                    .on_disabled_hover_text(cx.strings().text(View3dText::AddSupportsFirst));
                if response.clicked() {
                    let values =
                        ParamValues::from([(name("target"), Value::Choice(id.to_owned()))]);
                    cx.run_command(command_id("view.paint_target"), values, None);
                }
            }
            ui.separator();
        }
        if let Some(def) = paint_def(cx, "stroke", "size") {
            let value = number(ui, cx, &def, Value::mm(self.size_mm));
            self.size_mm = value.unwrap_or(self.size_mm);
        }
        let strings = cx.strings();
        ui.toggle_value(&mut self.fill, strings.text(View3dText::Fill))
            .on_hover_text(strings.text(View3dText::FillHelp));
        if self.fill
            && let Some(def) = paint_def(cx, "fill", "angle")
        {
            let angle = Value::Number {
                value: self.angle,
                unit: vulcan_graph::Unit::Radian,
            };
            self.angle = number(ui, cx, &def, angle).unwrap_or(self.angle);
        }
        ui.toggle_value(&mut self.erase, strings.text(View3dText::Erase))
            .on_hover_text(strings.text(View3dText::EraseHelp));
        let painting = model.and_then(|model| painting(cx, model, lit));
        let step = painting.and_then(|painting| painting.step);
        let painted = step.filter(|&step| !items(cx, step).is_empty());
        let clear = egui::Button::new(strings.text(View3dText::Clear));
        let help = strings.text(View3dText::ClearHelp);
        if ui
            .add_enabled(painted.is_some(), clear)
            .on_hover_text(help)
            .on_disabled_hover_text(help)
            .clicked()
            && let Some(painting) = painting
        {
            run(cx, "shape.clear_paint", painting, ParamValues::new(), None);
        }
        let chosen = lit.is_some() || painting.is_some();
        if !chosen {
            ui.label(strings.text(View3dText::ChooseToPaint));
        } else if painting.is_some() {
            ui.label(match step {
                Some(step) => strings.format(
                    View3dText::PaintingStep,
                    &[("step", &name_of(cx.session(), step))],
                ),
                None => strings.text(View3dText::PaintingNewSkin).to_owned(),
            });
        }
    }
}

/// The setting `id` of the items of the kind `kind` of a painted area.
fn paint_def(cx: &PanelContext<'_>, kind: &str, id: &str) -> Option<ParamDef> {
    let skin = KindId::parse(scene::SKIN).expect("a built-in kind id is valid");
    let catalog = cx.session().editor().catalog();
    let paint = catalog.kind(&skin)?.params.get(&name("paint"))?;
    let ParamType::Items { kinds, .. } = &paint.ty else {
        return None;
    };
    let kind = kinds.iter().find(|known| known.id.as_str() == kind)?;
    kind.params.get(&name(id)).cloned()
}

/// A number field of the bar; the number typed or dragged, when there is one.
fn number(ui: &mut Ui, cx: &mut PanelContext<'_>, def: &ParamDef, value: Value) -> Option<f64> {
    let env = EditorEnv {
        strings: cx.strings(),
        enabled: true,
    };
    let Value::Number { value: shown, .. } = value else {
        return None;
    };
    let typed = named(ui, &[&def.label], |ui| {
        ui.push_id(("paint", def.name.as_str()), |ui| {
            let (typed, field) = show_field(ui, def, &FieldValue::Single(value), &env);
            with_help(field, &def.help);
            typed
        })
    });
    let gesture = typed.as_ref().and_then(|typed| typed.gesture);
    let field = Id::unique(("paint", def.name.as_str()));
    // The brush is no part of the project, so the field itself takes a drag back.
    if let Some(before) = taken_back(ui.ctx(), field, shown, gesture) {
        return Some(before);
    }
    match typed?.edit {
        ParamEdit::Set(Value::Number { value, .. }) => Some(value),
        _ => None,
    }
}

/// A band of the width twice `radius_mm` along `balls`, each a place and the way the surface
/// faces there, with round ends.
fn ribbon(balls: &[(DVec3, DVec3)], radius_mm: f64) -> Mesh {
    let mut vertices: Vec<Vec3> = Vec::new();
    let mut faces: Vec<[u32; 3]> = Vec::new();
    let mut fan = |corners: &[DVec3]| {
        let first = vertices.len() as u32;
        vertices.extend(corners.iter().map(|corner| corner.as_vec3()));
        faces.extend((2..corners.len() as u32).map(|at| [first, first + at - 1, first + at]));
    };
    for (at, &(middle, normal)) in balls.iter().enumerate() {
        let middle = middle + normal * ABOVE_MM;
        let u = normal.any_orthonormal_vector() * radius_mm;
        let v = normal.cross(u);
        let disc: Vec<DVec3> = (0..DISC_CORNERS)
            .map(|corner| {
                let angle = std::f64::consts::TAU * corner as f64 / DISC_CORNERS as f64;
                middle + u * angle.cos() + v * angle.sin()
            })
            .collect();
        fan(&disc);
        let Some(&(next, facing)) = balls.get(at + 1) else {
            continue;
        };
        let next = next + facing * ABOVE_MM;
        let side = |normal: DVec3| normal.cross(next - middle).normalize_or_zero() * radius_mm;
        let (here, there) = (side(normal), side(facing));
        fan(&[middle - here, next - there, next + there, middle + here]);
    }
    Mesh::new(vertices, faces)
}

/// For each of `parts`, the pieces of its surface inside the paint of `marks`, `above_mm` above it.
fn tinted(
    parts: &[(Arc<Mesh>, DAffine3)],
    marks: &[(u32, PaintMark)],
    above_mm: f64,
    surfaces: &SurfaceCache,
    task: &TaskContext,
) -> Result<Tinted, Cancelled> {
    let mut made = Vec::new();
    for (mesh, placement) in parts {
        let size = DVec3::new(
            placement.matrix3.x_axis.length(),
            placement.matrix3.y_axis.length(),
            placement.matrix3.z_axis.length(),
        );
        let tree = surfaces.of(mesh, task)?;
        let surface = Surface { mesh, tree: &tree };
        let (painted, _) = find_paint(marks, &surface, size, task)?;
        // The faces the strokes come near, which are split, and those the fills took.
        let mut near = BTreeSet::new();
        let mut filled = BTreeSet::new();
        let mut narrowest = f32::MAX;
        let mut found = Vec::new();
        for mark in &painted.marks {
            task.check()?;
            match mark {
                FoundMark::Balls {
                    balls, radius_mm, ..
                } => {
                    narrowest = narrowest.min(*radius_mm);
                    let radius = f64::from(*radius_mm);
                    let reach = 2.0 * radius / size.min_element();
                    for (at, &(ball, _)) in balls.iter().enumerate() {
                        let next = balls.get(at + 1).map_or(ball, |&(next, _)| next);
                        let pieces = (f64::from(ball.distance(next)) / radius).ceil().max(1.0);
                        for piece in 0..pieces as u32 {
                            let along = ball.lerp(next, piece as f32 / pieces as f32);
                            let at = along.as_dvec3() / size;
                            tree.faces_within(mesh, at, reach, &mut found);
                            near.extend(found.iter().copied());
                        }
                    }
                }
                FoundMark::Faces { faces, .. } => {
                    let all = 0..mesh.faces.len() as u32;
                    filled.extend(all.filter(|&face| faces.contains(face)));
                }
            }
        }
        let numbered = Mesh::clone(mesh).with_origins((0..mesh.faces.len() as u32).collect());
        // Depth 0 splits the faces as a skin does and pushes nothing. A classic skin's edges are
        // half its point distance long.
        let split = Skin {
            settings: SkinSettings {
                pattern: Pattern::Classic,
                depth_mm: 0.0,
                point_mm: narrowest.min(100.0) / 2.0,
                feature_mm: 1.0,
                detail: 1,
                roughness: 0.0,
                wave_mm: 1.0,
                shift: 0.0,
                every_mm: 1.0,
                first_layer: true,
                seed: 0,
            },
            size,
            middle: Vec3::ZERO,
            half_width_mm: 1.0,
            faces: FaceSet::of(near.iter().copied()),
            paint: None,
            calm: Vec::new(),
        };
        let shape = DAffine3::from_scale(size);
        let (fine, _) = skinned(&numbered, &split, shape, 0.0, MOST_FACES, task)?;
        let mut vertices = Vec::new();
        let mut faces = Vec::new();
        for face in 0..fine.faces.len() {
            if face % 1024 == 0 {
                task.check()?;
            }
            let source = fine.origin(face);
            if !near.contains(&source) && !filled.contains(&source) {
                continue;
            }
            let corners = fine.corners(face).map(|corner| corner.as_dvec3());
            let [a, b, c] = corners.map(|corner| corner * size);
            let normal = (b - a).cross(c - a).normalize_or_zero();
            let middle = (a + b + c) / 3.0;
            if painted.covers(source, middle.as_vec3(), normal.as_vec3()) {
                let first = vertices.len() as u32;
                let above = normal * above_mm / size;
                vertices.extend(corners.map(|corner| (corner + above).as_vec3()));
                faces.push([first, first + 1, first + 2]);
            }
        }
        if !faces.is_empty() {
            made.push((Arc::new(Mesh::new(vertices, faces)), *placement));
        }
    }
    Ok(made)
}
