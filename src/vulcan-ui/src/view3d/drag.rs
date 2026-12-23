// SPDX-License-Identifier: AGPL-3.0-only
//! A drag of one handle: one gesture of `object.move`, `object.turn` or `object.scale`, sent as
//! the steps from what has been sent to where the pointer is.

use glam::{DMat3, DVec2, DVec3};
use vulcan_cmd::{ParamValues, Value};
use vulcan_graph::{GestureId, ObjectId, Unit};
use vulcan_render::{Camera, Gizmo, GizmoChange, GizmoPointer, Handle};

use super::scene::{Target, angles};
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
        centre.to_array().map(Value::number).to_vec()
    } else {
        Vec::new()
    };
    Value::List(numbers)
}

pub(super) fn scale_settings(nodes: &[ObjectId], factors: DVec3, centre: DVec3) -> ParamValues {
    settings(
        nodes,
        vec![
            ("x", Value::number(factors.x)),
            ("y", Value::number(factors.y)),
            ("z", Value::number(factors.z)),
            ("centre", centre_value(nodes, centre)),
        ],
    )
}

impl HandleDrag {
    pub(super) fn new(
        gizmo: Gizmo,
        handle: Handle,
        from: DVec2,
        target: &Target,
        cx: &PanelContext<'_>,
    ) -> HandleDrag {
        let shown = cx.session().shown();
        HandleDrag {
            gizmo,
            handle,
            from,
            gesture: GestureId::fresh(),
            nodes: target.nodes.clone(),
            linked: target.linked,
            moved: DVec3::ZERO,
            turned: DMat3::IDENTITY,
            scaled: DVec3::ONE,
            shown: target
                .nodes
                .iter()
                .filter_map(|node| Some((*node, *shown.get(node)?)))
                .collect(),
            readout: String::new(),
        }
    }

    /// The handles where the drag has taken them.
    pub(super) fn gizmo(&self) -> Gizmo {
        Gizmo {
            centre: self.gizmo.centre + self.moved,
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
                self.readout = format!("{} mm", numbers(Unit::Millimetre, total));
                let by = total - self.moved;
                if by.length() > LEAST {
                    self.moved = total;
                    let values = vec![("by", Value::Point3(by))];
                    let command = command_id("object.move");
                    cx.run_command(command, settings(&self.nodes, values), Some(self.gesture));
                }
            }
            GizmoChange::Turn { axis, angle } => {
                let shown = crate::units::display_number(Unit::Radian, angle);
                self.readout = format!("{shown}{}", crate::units::suffix(Unit::Radian));
                let total = DMat3::from_axis_angle(axis, angle);
                let by = angles(total * self.turned.transpose());
                if by.length() > LEAST {
                    self.turned = total;
                    let values = vec![
                        ("by", Value::Rotation(by)),
                        ("centre", centre_value(&self.nodes, centre)),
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
                self.readout = match self.handle {
                    Handle::ScaleBox(axis) => format!("\u{d7} {:.3}", total[axis as usize]),
                    _ => format!("\u{d7} {:.3}", total.x),
                };
                let by = total / self.scaled;
                if (by - DVec3::ONE).length() > LEAST {
                    self.scaled = total;
                    let command = command_id("object.scale");
                    let values = scale_settings(&self.nodes, by, centre);
                    cx.run_command(command, values, Some(self.gesture));
                }
            }
        }
    }

    /// Takes back everything the drag has done.
    pub(super) fn cancel(self, cx: &mut PanelContext<'_>) {
        cx.cancel_gesture(self.gesture);
        for (model, step) in self.shown {
            let settings = ParamValues::from([
                (name("model"), Value::Ref(Some(model))),
                (name("step"), Value::Ref(Some(step))),
            ]);
            cx.run_command(command_id("step.show"), settings, None);
        }
    }
}
