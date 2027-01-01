// SPDX-License-Identifier: AGPL-3.0-only
//! A drag of one handle: one gesture of `object.move`, `object.turn` or `object.scale`, sent as
//! the steps from what has been sent to where the pointer is.

#[cfg(test)]
mod tests;

use glam::{DMat3, DVec2, DVec3};
use vulcan_cmd::{ParamValues, Value};
use vulcan_graph::frames::turn_angles;
use vulcan_graph::{GestureId, ObjectId, Unit};
use vulcan_render::{Camera, Gizmo, GizmoChange, GizmoPointer, Handle};

use super::scene::Target;
use super::{command_id, name};
use crate::PanelContext;

/// The least change of a length, angle or factor that is sent.
const LEAST: f64 = 1e-9;

/// A drag in progress.
pub(super) struct HandleDrag {
    /// The handles as they stood at the press.
    gizmo: Gizmo,
    pub(super) handle: Handle,
    from: DVec2,
    gesture: GestureId,
    nodes: Vec<ObjectId>,
    linked: bool,
    /// Whether a turned or scaled model that stood on the plate is to stand on it again.
    keep_on_plate: bool,
    moved: DVec3,
    turned: DMat3,
    scaled: DVec3,
    /// The shown step of each model at the press, which a cancel puts back.
    shown: Vec<(ObjectId, ObjectId)>,
    /// The amount under the pointer, as the person reads it.
    pub(super) readout: String,
}

fn numbers(unit: Unit, value: DVec3) -> String {
    let [x, y, z] = value
        .to_array()
        .map(|part| crate::units::display_number(unit, part));
    format!("{x}, {y}, {z}")
}

/// The settings of a command on `nodes`.
pub(super) fn settings(nodes: &[ObjectId], values: Vec<(&str, Value)>) -> ParamValues {
    let objects = nodes.to_vec();
    let mut settings = ParamValues::from([(name("objects"), Value::RefList(objects))]);
    settings.extend(values.into_iter().map(|(id, value)| (name(id), value)));
    settings
}

/// The point a turn or a scale of several objects keeps still; empty for one object, which keeps
/// its own pivot.
pub(super) fn centre_value(nodes: &[ObjectId], centre: DVec3) -> Value {
    let numbers = if nodes.len() > 1 {
        let millimetres = |value| Value::Number {
            value,
            unit: Unit::Millimetre,
        };
        centre.to_array().map(millimetres).to_vec()
    } else {
        Vec::new()
    };
    Value::List(numbers)
}

pub(super) fn scale_settings(
    nodes: &[ObjectId],
    factors: DVec3,
    centre: DVec3,
    keep_on_plate: bool,
) -> ParamValues {
    settings(
        nodes,
        vec![
            ("x", Value::number(factors.x)),
            ("y", Value::number(factors.y)),
            ("z", Value::number(factors.z)),
            ("centre", centre_value(nodes, centre)),
            ("keep_on_plate", Value::Bool(keep_on_plate)),
        ],
    )
}

impl HandleDrag {
    pub(super) fn new(
        gizmo: Gizmo,
        handle: Handle,
        from: DVec2,
        (target, keep_on_plate): (&Target, bool),
        cx: &PanelContext<'_>,
    ) -> HandleDrag {
        HandleDrag {
            shown: shown_steps(cx, &target.nodes),
            gizmo,
            handle,
            from,
            gesture: GestureId::fresh(),
            nodes: target.nodes.clone(),
            linked: target.linked,
            keep_on_plate,
            moved: DVec3::ZERO,
            turned: DMat3::IDENTITY,
            scaled: DVec3::ONE,
            readout: String::new(),
        }
    }

    /// The handles where the drag has taken them.
    pub(super) fn gizmo(&self, target: Option<&Target>) -> Gizmo {
        // A turned or scaled model that drops back to the plate takes its handles along.
        let centre = match self.handle {
            Handle::Ring(_) | Handle::ScaleBox(_) | Handle::ScaleCentre => {
                target.map(|target| target.centre)
            }
            _ => None,
        };
        Gizmo {
            centre: centre.unwrap_or(self.gizmo.centre + self.moved),
            ..self.gizmo
        }
    }

    /// Sends what the pointer at `to` adds to the drag.
    pub(super) fn step(
        &mut self,
        to: DVec2,
        ctrl: bool,
        camera: &Camera,
        viewport: DVec2,
        cx: &mut PanelContext<'_>,
    ) {
        let pointer = GizmoPointer {
            from: self.from,
            to,
            ctrl,
        };
        let centre = self.gizmo.centre;
        match self.gizmo.drag(self.handle, pointer, camera, viewport) {
            GizmoChange::Move(total) => {
                self.readout = numbers(Unit::Millimetre, total);
                let by = total - self.moved;
                if by.length() > LEAST {
                    self.moved = total;
                    let values = vec![("by", Value::Point3(by))];
                    let command = command_id("object.move");
                    cx.run_command(command, settings(&self.nodes, values), Some(self.gesture));
                }
            }
            GizmoChange::Turn { axis, angle } => {
                self.readout = crate::units::display_number(Unit::Radian, angle);
                let total = DMat3::from_axis_angle(axis, angle);
                let step = turn_angles(total * self.turned.transpose(), DVec3::ZERO);
                if step.length() > LEAST {
                    self.turned = total;
                    // Several models that drop back to the plate move sideways by the way they
                    // were turned, so each step turns them anew from where the press found them.
                    let anew = self.keep_on_plate && self.nodes.len() > 1;
                    let by = if anew {
                        cx.cancel_gesture(self.gesture);
                        turn_angles(total, DVec3::ZERO)
                    } else {
                        step
                    };
                    let values = vec![
                        ("by", Value::Rotation(by)),
                        ("centre", centre_value(&self.nodes, centre)),
                        ("keep_on_plate", Value::Bool(self.keep_on_plate)),
                    ];
                    let command = command_id("object.turn");
                    cx.run_command(command, settings(&self.nodes, values), Some(self.gesture));
                }
            }
            GizmoChange::Scale(factors) => {
                let total = match self.handle {
                    Handle::ScaleBox(axis) if self.linked => DVec3::splat(factors[axis as usize]),
                    _ => factors,
                };
                let factor = match self.handle {
                    Handle::ScaleBox(axis) => total[axis as usize],
                    _ => total.x,
                };
                self.readout = crate::units::display_number(Unit::Dimensionless, factor);
                let by = total / self.scaled;
                if (by - DVec3::ONE).length() > LEAST {
                    self.scaled = total;
                    let command = command_id("object.scale");
                    let values = scale_settings(&self.nodes, by, centre, self.keep_on_plate);
                    cx.run_command(command, values, Some(self.gesture));
                }
            }
        }
    }

    /// Takes back everything the drag has done.
    pub(super) fn cancel(self, cx: &mut PanelContext<'_>) {
        cancel_drag(cx, self.gesture, self.shown);
    }
}

/// The shown step of each of `nodes` that shows one.
pub(super) fn shown_steps(cx: &PanelContext<'_>, nodes: &[ObjectId]) -> Vec<(ObjectId, ObjectId)> {
    let shown = cx.session().shown();
    nodes
        .iter()
        .filter_map(|node| Some((*node, *shown.get(node)?)))
        .collect()
}

/// Takes back the drag `gesture` and shows the steps `shown` again.
pub(super) fn cancel_drag(
    cx: &mut PanelContext<'_>,
    gesture: GestureId,
    shown: Vec<(ObjectId, ObjectId)>,
) {
    cx.cancel_gesture(gesture);
    for (model, step) in shown {
        let settings = ParamValues::from([
            (name("model"), Value::Ref(Some(model))),
            (name("step"), Value::Ref(Some(step))),
        ]);
        cx.run_command(command_id("step.show"), settings, None);
    }
}
