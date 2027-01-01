// SPDX-License-Identifier: AGPL-3.0-only
//! The Cut tool: a plane over the selected model with an arrow along its direction and two
//! rings that tilt it, and the bar that cuts there. While a Cut step is selected the same
//! handles change that step. A cut that is not made yet has no plane until one is set.

#[cfg(test)]
mod tests;

use eframe::egui::{self, Pos2, Rect, Ui, vec2};
use glam::{DAffine3, DMat3, DVec2, DVec3};
use vulcan_cmd::{ParamValues, Value};
use vulcan_graph::eval::MeshSource;
use vulcan_graph::{BodyRole, GestureId, ObjectId, Unit, scene};
use vulcan_render::{
    Camera, CutPlane, Gizmo, GizmoChange, GizmoMode, GizmoPointer, GizmoSnap, Handle,
};

use super::bars::View3dText;
use super::scene::{Model, Parts};
use super::{Tool, command_id, name};
use crate::PanelContext;

/// Every choice of what is kept, with its id, its name and its hover text. The side kept by
/// `this` is marked A, that of `other` B.
const KEEPS: [(&str, View3dText, View3dText); 3] = [
    ("this", View3dText::KeepThis, View3dText::KeepThisHelp),
    ("other", View3dText::KeepOther, View3dText::KeepOtherHelp),
    ("both", View3dText::KeepBoth, View3dText::KeepBothHelp),
];

/// Every button that sets the plane across an axis of the world.
const AXES: [(DVec3, View3dText, View3dText); 3] = [
    (DVec3::X, View3dText::AxisX, View3dText::PlaneXHelp),
    (DVec3::Y, View3dText::AxisY, View3dText::PlaneYHelp),
    (DVec3::Z, View3dText::AxisZ, View3dText::PlaneZHelp),
];

/// How far from the plane the letters of its sides stand, and beside its arrow, in points.
const LETTER_PT: f32 = 40.0;
const BESIDE_PT: f32 = 22.0;

/// The plane of a cut that is not made yet, in the model's imported coordinates, so that it
/// stays on the model while that moves.
#[derive(Clone, Copy)]
struct Held {
    model: ObjectId,
    at: DVec3,
    normal: DVec3,
}

/// The Cut tool of one view.
pub(super) struct CutTool {
    held: Option<Held>,
    keep: &'static str,
}

impl Default for CutTool {
    fn default() -> CutTool {
        CutTool {
            held: None,
            keep: "both",
        }
    }
}

/// The plane shown in the frame being drawn.
#[derive(Clone, Copy)]
pub(super) struct CutView {
    model: ObjectId,
    /// The Cut step the handles change; none for a cut that is not made yet.
    step: Option<ObjectId>,
    /// Takes the model's imported coordinates to the world.
    frame: DAffine3,
    /// A point of the plane and its unit direction, in world coordinates.
    at: DVec3,
    normal: DVec3,
    /// Whether there is a plane: without one, `at` and `normal` are only where the buttons of
    /// the axes start.
    set: bool,
    /// The middle of the box around the model, in world coordinates.
    middle: DVec3,
    keep: &'static str,
}

/// The direction in the world of a plane whose direction in the coordinates `frame` takes to the
/// world is `normal`.
fn to_world(frame: &DAffine3, normal: DVec3) -> DVec3 {
    (frame.matrix3.inverse().transpose() * normal).normalize()
}

/// The inverse of [`to_world`].
fn to_imported(frame: &DAffine3, normal: DVec3) -> DVec3 {
    (frame.matrix3.transpose() * normal).normalize()
}

fn point_value(value: DVec3) -> Value {
    Value::Point3(value)
}

/// The Cut step that is selected, when it is one of `model`'s or of the model it was split from,
/// with the model it cuts.
fn selected_cut(cx: &PanelContext<'_>, model: ObjectId) -> Option<(ObjectId, ObjectId)> {
    let session = cx.session();
    let document = session.editor().document();
    let step = session.selected_step()?;
    if document.object(step)?.kind().to_string() != scene::CUT {
        return None;
    }
    if !scene::steps_of(document, model).contains(&step) {
        return None;
    }
    let others = scene::other_models(document, step);
    if !others.contains(&model) {
        return Some((model, step));
    }
    let first = document
        .objects()
        .map(|object| object.id())
        .find(|id| !others.contains(id) && scene::steps_of(document, *id).contains(&step))?;
    Some((first, step))
}

/// What comes into `step` of `model`, where it is in memory: each mesh and where it stands, and
/// how many of them are not supports.
fn input_of(cx: &PanelContext<'_>, model: ObjectId, step: ObjectId) -> Option<(Parts, usize)> {
    let steps = scene::steps_of(cx.session().editor().document(), model);
    let at = steps.iter().position(|&known| known == step)?;
    let from = *steps.get(at.checked_sub(1)?)?;
    let mut parts = cx.evaluator().parts(model, Some(from)).ok()?;
    parts.sort_by_key(|part| part.role == BodyRole::Support);
    let own = parts.partition_point(|part| part.role != BodyRole::Support);
    let parts = parts
        .into_iter()
        .map(|part| match part.mesh {
            MeshSource::Held(mesh) => Some((mesh, part.placement)),
            MeshSource::Stored(_) => None,
        })
        .collect::<Option<Parts>>()?;
    Some((parts, own))
}

impl CutTool {
    /// Forgets the plane, so that the next one starts anew.
    pub(super) fn leave(&mut self) {
        self.held = None;
    }

    /// Whether a plane is set over `model` for a cut that is not made yet.
    pub(super) fn holds(&self, model: ObjectId) -> bool {
        self.held.is_some_and(|held| held.model == model)
    }

    /// The plane to show for the selected model. A selected Cut step also makes `models` show what
    /// comes into it. `middle` gives the middle of the box around a model's parts.
    pub(super) fn follow(
        &mut self,
        cx: &PanelContext<'_>,
        models: &mut Vec<Model>,
        mut middle: impl FnMut(&Parts) -> Option<DVec3>,
    ) -> Option<CutView> {
        let selected = cx.session().selection().primary()?;
        if let Some((first, step)) = selected_cut(cx, selected) {
            let document = cx.session().editor().document();
            let object = document.object(step)?;
            let point = |id: &str, default: DVec3| match object.value(&name(id)) {
                Some(&Value::Point3(value)) => value,
                _ => default,
            };
            let keep = match object.value(&name("keep")) {
                Some(Value::Choice(keep)) => KEEPS.iter().find(|(id, ..)| id == keep),
                _ => None,
            };
            let (at, normal) = (point("at", DVec3::ZERO), point("normal", DVec3::Z));
            // The other halves stand where the input is shown.
            let others = scene::other_models(document, step);
            models.retain(|model| !others.contains(&model.id));
            let model = models.iter_mut().find(|model| model.id == first)?;
            if let Some((parts, own)) = input_of(cx, first, step) {
                model.look.clone_from(&parts);
                model.bodies.clear();
                model.parts = parts;
                model.own = own;
                model.supports = None;
            }
            let frame = model.parts.first()?.1;
            self.held = None;
            return Some(CutView {
                model: first,
                step: Some(step),
                frame,
                at: frame.transform_point3(at),
                normal: to_world(&frame, normal),
                set: true,
                middle: middle(&model.parts)?,
                keep: keep.map_or("both", |(id, ..)| id),
            });
        }
        let model = models.iter().find(|model| model.id == selected)?;
        let frame = model.parts.first()?.1;
        let middle = middle(&model.parts)?;
        let held = self.held.filter(|held| held.model == selected);
        let (at, normal) = held.map_or((middle, DVec3::Z), |held| {
            let at = frame.transform_point3(held.at);
            (at, to_world(&frame, held.normal))
        });
        Some(CutView {
            model: selected,
            step: None,
            frame,
            at,
            normal,
            set: held.is_some(),
            middle,
            keep: self.keep,
        })
    }

    /// Puts the plane of `view` through `at` square to `normal`, both in world coordinates.
    pub(super) fn set(
        &mut self,
        cx: &mut PanelContext<'_>,
        view: &CutView,
        at: DVec3,
        normal: DVec3,
        gesture: Option<GestureId>,
    ) {
        let imported_at = view.frame.inverse().transform_point3(at);
        let imported_normal = to_imported(&view.frame, normal);
        let Some(step) = view.step else {
            self.held = Some(Held {
                model: view.model,
                at: imported_at,
                normal: imported_normal,
            });
            return;
        };
        let list = |value| Value::List(vec![point_value(value)]);
        let mut values = ParamValues::new();
        if !at.abs_diff_eq(view.at, 1e-9) {
            values.insert(name("at"), list(imported_at));
        }
        if !normal.abs_diff_eq(view.normal, 1e-9) {
            values.insert(name("normal"), list(imported_normal));
        }
        if !values.is_empty() {
            set_step(cx, view.model, step, values, gesture);
        }
    }

    /// The bar: the planes across the axes, which side is kept and, for a cut not made yet, the
    /// button that makes it.
    pub(super) fn bar(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, view: &CutView) {
        for (axis, label, help) in AXES {
            let button = ui.button(cx.strings().text(label));
            if button.on_hover_text(cx.strings().text(help)).clicked() {
                self.set(cx, view, view.middle, axis, None);
            }
        }
        ui.separator();
        for (id, label, help) in KEEPS {
            let choice = ui.selectable_label(view.keep == id, cx.strings().text(label));
            if choice.on_hover_text(cx.strings().text(help)).clicked() {
                match view.step {
                    Some(step) => {
                        let keep = Value::List(vec![Value::Choice(id.to_owned())]);
                        let values = ParamValues::from([(name("keep"), keep)]);
                        set_step(cx, view.model, step, values, None);
                    }
                    None => self.keep = id,
                }
            }
        }
        if view.step.is_some() {
            return;
        }
        let button = egui::Button::new(cx.strings().text(View3dText::CutNow));
        let button = ui.add_enabled(view.set, button);
        let help = cx.strings().text(View3dText::CutNowHelp);
        if button
            .on_hover_text(help)
            .on_disabled_hover_text(help)
            .clicked()
        {
            let inverse = view.frame.inverse();
            let values = ParamValues::from([
                (name("model"), Value::Ref(Some(view.model))),
                (name("at"), point_value(inverse.transform_point3(view.at))),
                (
                    name("normal"),
                    point_value(to_imported(&view.frame, view.normal)),
                ),
                (name("keep"), Value::Choice(view.keep.to_owned())),
            ]);
            cx.run_command(command_id("shape.cut"), values, None);
            // Without the tool both halves show.
            let select = Value::Choice(Tool::Select.id().to_owned());
            let settings = ParamValues::from([(name("tool"), select)]);
            cx.run_command(command_id("view.tool"), settings, None);
        }
    }
}

fn set_step(
    cx: &mut PanelContext<'_>,
    model: ObjectId,
    step: ObjectId,
    mut values: ParamValues,
    gesture: Option<GestureId>,
) {
    values.insert(name("model"), Value::Ref(Some(model)));
    values.insert(name("step"), Value::Ref(Some(step)));
    cx.run_command(command_id("shape.set_cut"), values, gesture);
}

impl CutView {
    /// The model the plane is over.
    pub(super) fn model(&self) -> ObjectId {
        self.model
    }

    /// Whether there is a plane.
    pub(super) fn is_set(&self) -> bool {
        self.set
    }

    /// The plane as it cuts the picture.
    pub(super) fn plane(&self) -> Option<CutPlane> {
        self.set.then_some(CutPlane {
            normal: self.normal,
            at: self.at,
            slab_mm: None,
            ghost: false,
            of: None,
        })
    }

    /// The handles: the arrow along the plane's direction and the rings that tilt it.
    pub(super) fn gizmo(&self) -> Option<Gizmo> {
        let across = self.normal.any_orthonormal_vector();
        self.set.then_some(Gizmo {
            mode: GizmoMode::Plane,
            centre: self.at,
            axes: DMat3::from_cols(across, self.normal.cross(across), self.normal),
            snap: GizmoSnap::default(),
        })
    }

    /// Where the letters of the two sides stand on the screen, for a plane seen by `camera` in
    /// `rect`: on each side of the plane along its direction, beside the arrow.
    pub(super) fn letters(&self, camera: &Camera, rect: Rect) -> Option<[(Pos2, View3dText); 2]> {
        if !self.set {
            return None;
        }
        let viewport = DVec2::new(rect.width().into(), rect.height().into());
        let step = camera.pixel_size_at(self.at, viewport) * f64::from(LETTER_PT);
        let from = camera.project(self.at, viewport)?;
        let to = camera.project(self.at + self.normal * step, viewport)?;
        let along = (to - from).normalize_or(DVec2::X);
        let at = rect.min + vec2(from.x as f32, from.y as f32);
        let along = vec2(along.x as f32, along.y as f32);
        let beside = along.rot90() * BESIDE_PT;
        // The side `this` keeps is the one the direction points away from.
        Some([
            (at - along * LETTER_PT + beside, View3dText::SideA),
            (at + along * LETTER_PT + beside, View3dText::SideB),
        ])
    }
}

/// A drag of one handle of the plane.
pub(super) struct CutDrag {
    /// The plane at the press.
    start: CutView,
    gizmo: Gizmo,
    pub(super) handle: Handle,
    from: DVec2,
    gesture: GestureId,
    /// The plane where the drag has taken it.
    now: CutView,
    /// The plane of a cut not made yet as it was.
    held: Option<Held>,
    /// The amount under the pointer, as the person reads it.
    pub(super) readout: String,
}

impl CutDrag {
    /// The handles where the drag has taken them.
    pub(super) fn shown(&self) -> Option<Gizmo> {
        self.now.gizmo()
    }

    pub(super) fn new(
        tool: &CutTool,
        view: CutView,
        (gizmo, handle): (Gizmo, Handle),
        from: DVec2,
    ) -> CutDrag {
        CutDrag {
            start: view,
            gizmo,
            handle,
            from,
            gesture: GestureId::fresh(),
            now: view,
            held: tool.held,
            readout: String::new(),
        }
    }

    /// Takes the plane to where the pointer at `to` has dragged it.
    pub(super) fn step(
        &mut self,
        to: DVec2,
        ctrl: bool,
        camera: &Camera,
        viewport: DVec2,
        tool: &mut CutTool,
        cx: &mut PanelContext<'_>,
    ) {
        let pointer = GizmoPointer {
            from: self.from,
            to,
            ctrl,
        };
        let (mut at, mut normal) = (self.start.at, self.start.normal);
        match self.gizmo.drag(self.handle, pointer, camera, viewport) {
            GizmoChange::Move(by) => {
                at += by;
                self.readout = crate::units::display_number(Unit::Millimetre, by.dot(normal));
            }
            GizmoChange::Turn { axis, angle } => {
                normal = DMat3::from_axis_angle(axis, angle) * normal;
                self.readout = crate::units::display_number(Unit::Radian, angle);
            }
            GizmoChange::Scale(_) => return,
        }
        if at != self.now.at || normal != self.now.normal {
            tool.set(cx, &self.now, at, normal, Some(self.gesture));
            (self.now.at, self.now.normal) = (at, normal);
        }
    }

    /// Takes back everything the drag has done.
    pub(super) fn cancel(self, tool: &mut CutTool, cx: &mut PanelContext<'_>) {
        match self.start.step {
            Some(_) => cx.cancel_gesture(self.gesture),
            None => tool.held = self.held,
        }
    }
}
