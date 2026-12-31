// SPDX-License-Identifier: AGPL-3.0-only
//! The Attach tool: the mark under the pointer, the two clicks that attach one model to another,
//! the ghost between them, dragging the mark of an attached model and the tool's bar.

use std::sync::Arc;

use eframe::egui::{self, Pos2, Ui};
use vulcan_cmd::{ParamValues, Value};
use vulcan_geom::Spot;
use vulcan_graph::{GestureId, ObjectId, built_in_name, scene};
use vulcan_render::{GizmoDrawing, GizmoLine, ItemKind, Rgba};

use super::bars::View3dText;
use super::holes::{Caster, Met, ring, select_model, targets_before, world_normal};
use super::picture::Extra;
use super::scene::Model;
use super::supports::Sight;
use super::{command_id, name};
use crate::PanelContext;
use crate::control::input_unanswered;
use crate::editors::take_cancelled_gestures;
use crate::theme::{self, Role};

/// The radius of the mark and half the length of its stalk, in points.
const MARK_PT: f64 = 8.0;

/// How near to the middle of the mark a press takes it, in points.
const GRAB_PT: f32 = 10.0;

/// Where a model is held: its parent and the place on it.
struct Attached {
    parent: ObjectId,
    there: Spot,
}

/// A drag of the mark over the parent.
struct MarkDrag {
    model: ObjectId,
    gesture: GestureId,
    /// Where the button was let go, once it has been.
    released: Option<Pos2>,
}

/// The Attach tool of one view.
#[derive(Default)]
pub(super) struct AttachTool {
    caster: Caster,
    /// The model that moves and its place, between the two clicks.
    first: Option<(ObjectId, Spot)>,
    /// A click that waits for its ray.
    clicked: Option<Pos2>,
    drag: Option<MarkDrag>,
}

/// The attachment of `model`, when it has one.
fn attached(cx: &PanelContext<'_>, model: ObjectId) -> Option<Attached> {
    let object = cx.session().editor().document().object(model)?;
    let Some(Value::Items(items)) = object.value(&name("attach")) else {
        return None;
    };
    let Some(&Value::Ref(Some(parent))) = object.value(&name("parent")) else {
        return None;
    };
    match items.first()?.values.get(&built_in_name("there")) {
        Some(&Value::Spot { at, facing, origin }) => Some(Attached {
            parent,
            there: Spot { at, facing, origin },
        }),
        _ => None,
    }
}

fn spot_value(spot: Spot) -> Value {
    let Spot { at, facing, origin } = spot;
    Value::Spot { at, facing, origin }
}

/// A ring on the surface at `spot` with a stalk that stands on it, of one size on the screen.
fn mark(drawing: &mut GizmoDrawing, sight: &Sight, model: &Model, spot: Spot, colour: Rgba) {
    let Some((_, placement)) = model.parts.first() else {
        return;
    };
    let at = placement.transform_point3(spot.at);
    let size = MARK_PT * sight.camera.pixel_size_at(at, sight.viewport());
    ring(drawing, placement, spot, 2.0 * size, colour);
    drawing.lines.push(GizmoLine {
        from: at,
        to: at + world_normal(placement, spot) * (2.0 * size),
        colour,
    });
}

impl AttachTool {
    /// Forgets the first click, as when another tool is on.
    pub(super) fn leave(&mut self) {
        self.first = None;
        self.clicked = None;
        self.drag = None;
        self.caster.clear();
    }

    /// Whether there is a click to forget: the first one, or one whose ray is still being cast.
    pub(super) fn waiting(&self) -> bool {
        self.first.is_some() || self.clicked.is_some()
    }

    /// A click of the picture at `pos`, acted on once its ray is cast.
    pub(super) fn click(&mut self, pos: Pos2) {
        // Models move when one is attached, so a click casts its own ray.
        self.caster.clear();
        self.clicked = Some(pos);
    }

    /// Starts dragging the mark of the selected model when `press` is on it.
    pub(super) fn start_drag(
        &mut self,
        cx: &PanelContext<'_>,
        sight: Sight,
        models: &[Model],
        press: Pos2,
    ) -> bool {
        let taken = cx.session().selection().primary().filter(|&model| {
            let Some(held) = attached(cx, model) else {
                return false;
            };
            let parent = models.iter().find(|model| model.id == held.parent);
            let at = parent
                .and_then(|parent| parent.parts.first())
                .map(|(_, placement)| placement.transform_point3(held.there.at));
            let on_screen = at.and_then(|at| sight.camera.project(at, sight.viewport()));
            on_screen.is_some_and(|at| {
                let at = sight.rect.min + egui::vec2(at.x as f32, at.y as f32);
                at.distance(press) <= GRAB_PT
            })
        });
        let Some(model) = taken else {
            return false;
        };
        // The answer at hand may be of the dragged model, which the drag passes over.
        self.caster.clear();
        self.drag = Some(MarkDrag {
            model,
            gesture: GestureId::fresh(),
            released: None,
        });
        true
    }

    /// The button of a drag was let go at `pos`.
    pub(super) fn release(&mut self, pos: Pos2) {
        if let Some(drag) = &mut self.drag {
            drag.released = Some(pos);
        }
    }

    /// Takes the dragged mark back to where the drag found it.
    pub(super) fn cancel(&mut self, cx: &mut PanelContext<'_>) {
        if let Some(drag) = self.drag.take() {
            cx.cancel_gesture(drag.gesture);
        }
    }

    /// Follows the pointer for one frame: casts its ray, acts on a click and a drag, draws the
    /// marks into `drawing` and gives the ghost.
    pub(super) fn follow(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        models: &[Model],
        sight: Sight,
        pointer: Option<Pos2>,
        drawing: &mut GizmoDrawing,
    ) -> Vec<Extra> {
        self.first = self
            .first
            .filter(|(model, _)| models.iter().any(|known| known.id == *model));
        let released = self.drag.as_ref().and_then(|drag| drag.released);
        let dragged = self.drag.as_ref().map(|drag| drag.model);
        let onto = dragged.and_then(|model| attached(cx, model).map(|held| held.parent));
        let wanted = self.clicked.or(released).or(pointer);
        let current = self.caster.ask(cx, sight, wanted, |cx| {
            models
                .iter()
                .filter(|model| !model.faint && onto.is_none_or(|onto| onto == model.id))
                .flat_map(|model| targets_before(cx, model, None))
                .collect()
        });
        // A drag follows the pointer by the newest answer; a click and the end of a drag wait for
        // the answer of their own place.
        let acted = if dragged.is_some() && released.is_none() {
            self.caster.newest().map(Some)
        } else {
            current
        };
        if let Some(met) = acted {
            self.act(cx, met);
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

        let shown = self
            .first
            .or_else(|| {
                let model = cx.session().selection().primary()?;
                attached(cx, model).map(|held| (held.parent, held.there))
            })
            .and_then(|(id, spot)| Some((models.iter().find(|model| model.id == id)?, spot)));
        let colour = theme::line_colour(ui.ctx(), Role::New);
        if let Some((model, spot)) = shown {
            mark(drawing, &sight, model, spot, colour);
        }
        let under = self
            .caster
            .newest()
            .filter(|_| pointer.is_some() && self.drag.is_none());
        let Some(met) = under else {
            return Vec::new();
        };
        let Some(model) = models.iter().find(|model| model.id == met.model) else {
            return Vec::new();
        };
        mark(drawing, &sight, model, met.spot, colour);
        self.ghost(ui.ctx(), cx, models, met)
    }

    /// The first model where the next click would put it, when `met` is on a model that it can be
    /// attached to.
    fn ghost(
        &self,
        ctx: &egui::Context,
        cx: &PanelContext<'_>,
        models: &[Model],
        met: Met,
    ) -> Vec<Extra> {
        let Some((model, here)) = self.first else {
            return Vec::new();
        };
        let document = cx.session().editor().document();
        if model == met.model || scene::check_parent(document, model, Some(met.model)).is_err() {
            return Vec::new();
        }
        let Some(moving) = models.iter().find(|known| known.id == model) else {
            return Vec::new();
        };
        let placement = cx.attach_ghost(model, &here, met.model, &met.spot);
        let colour = theme::mesh_colour(ctx, Role::New);
        moving.parts[..moving.own]
            .iter()
            .map(|(mesh, _)| Extra {
                mesh: Arc::clone(mesh),
                placement,
                colour,
                kind: ItemKind::Ghost,
            })
            .collect()
    }

    /// Does what the answer of a ray is for.
    fn act(&mut self, cx: &mut PanelContext<'_>, met: Option<Met>) {
        if let Some(drag) = &self.drag {
            let (model, gesture, released) = (drag.model, drag.gesture, drag.released.is_some());
            if let (Some(met), Some(held)) = (met, attached(cx, model))
                && held.there != met.spot
            {
                let there = Value::List(vec![spot_value(met.spot)]);
                let settings = ParamValues::from([
                    (name("model"), Value::Ref(Some(model))),
                    (name("there"), there),
                ]);
                cx.run_command(command_id("object.set_attach"), settings, Some(gesture));
            }
            if released {
                self.drag = None;
            }
            return;
        }
        if self.clicked.take().is_none() {
            return;
        }
        let Some(met) = met else {
            return;
        };
        match self.first {
            Some((model, here)) if model != met.model => {
                let settings = ParamValues::from([
                    (name("model"), Value::Ref(Some(model))),
                    (name("here"), spot_value(here)),
                    (name("to"), Value::Ref(Some(met.model))),
                    (name("there"), spot_value(met.spot)),
                ]);
                cx.run_command(command_id("object.attach"), settings, None);
                self.first = None;
                self.caster.clear();
            }
            _ => {
                select_model(cx, met.model);
                self.first = Some((met.model, met.spot));
            }
        }
    }

    /// The bar of the selected model, when it is attached: the other model, turn, distance,
    /// and the buttons Detach and Join.
    pub(super) fn bar(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let Some(model) = cx.session().selection().primary() else {
            return;
        };
        let Some(held) = attached(cx, model) else {
            return;
        };
        crate::shape::model_notes(ui, cx, model);
        for gesture in take_cancelled_gestures(ui.ctx()) {
            cx.cancel_gesture(gesture);
        }
        ui.label(cx.strings().text(View3dText::SupportsApart))
            .on_hover_text(cx.strings().text(View3dText::SupportsApartHelp));
        if ui.button(cx.strings().text(View3dText::Join)).clicked() {
            let settings = ParamValues::from([
                (name("model"), Value::Ref(Some(held.parent))),
                (name("with"), Value::Ref(Some(model))),
            ]);
            cx.run_command(command_id("shape.join"), settings, None);
        }
    }
}
