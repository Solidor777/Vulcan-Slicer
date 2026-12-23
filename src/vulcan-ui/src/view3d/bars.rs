// SPDX-License-Identifier: AGPL-3.0-only
//! What stands around the picture: the tool rail, the number bar, the "Showing step" bar and the
//! empty view.

use eframe::egui::{self, Color32, DragValue, Rect, Ui};
use glam::DVec3;
use vulcan_cmd::{ParamValues, Value};
use vulcan_graph::{GestureId, Unit, scene};

use super::drag::{centre_value, scale_settings, settings};
use super::scene::{Target, angles, rotation};
use super::{Tool, command_id, name};
use crate::PanelContext;
use crate::strings::{Text, define_texts};
use crate::units::{from_display, suffix, to_display};

define_texts! {
    pub enum View3dText {
        ShowingStep => "view3d.showing_step"
            = "Showing step {step} of {count}. New steps go here.",
        ShowFinal => "view3d.show_final" = "Show final",
        DropFiles => "view3d.drop_files" = "Drop STL files here",
        Import => "view3d.import" = "Import",
        OpenProject => "view3d.open_project" = "Open project",
        Updating => "view3d.updating" = "Updating",
        NoGraphics => "view3d.no_graphics" = "The 3D view needs a graphics card.",
        ToolHint => "view3d.tool_hint" = "{tool} ({key})",
        Hide => "view3d.hide" = "Hide",
        FrameAll => "view3d.frame_all" = "Frame all",
        LookFrom => "view3d.look_from" = "Look from",
    }
}

/// The colour of the "Showing step" bar.
const STEP_BAR: Color32 = Color32::from_rgb(30, 80, 160);

/// The column of tool buttons.
pub(super) fn tool_rail(ui: &mut Ui, cx: &mut PanelContext<'_>, active: Tool) {
    let keys = ["V", "W", "E", "R"];
    ui.vertical(|ui| {
        for ((tool, id, label), key) in Tool::ALL.into_iter().zip(keys) {
            let hint = cx
                .strings()
                .format(View3dText::ToolHint, &[("tool", label), ("key", key)]);
            if ui
                .selectable_label(tool == active, label)
                .on_hover_text(hint)
                .clicked()
            {
                let settings = ParamValues::from([(name("tool"), Value::Choice(id.to_owned()))]);
                cx.run_command(command_id("view.tool"), settings, None);
            }
        }
    });
}

/// The blue bar naming the shown step, while the selected model, else any, shows one.
pub(super) fn step_bar(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    let session = cx.session();
    let shown = session.shown();
    let selected = session.selection().primary();
    let Some((model, step)) = selected
        .and_then(|model| shown.get_key_value(&model))
        .or_else(|| shown.iter().next())
    else {
        return;
    };
    let steps = scene::steps_of(session.editor().document(), *model);
    let Some(index) = steps.iter().position(|known| known == step) else {
        return;
    };
    let text = cx.strings().format(
        View3dText::ShowingStep,
        &[
            ("step", &(index + 1).to_string()),
            ("count", &steps.len().to_string()),
        ],
    );
    egui::Frame::new()
        .fill(STEP_BAR)
        .inner_margin(4)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(Color32::WHITE, text);
                if ui
                    .button(cx.strings().text(View3dText::ShowFinal))
                    .clicked()
                {
                    let settings = ParamValues::from([
                        (name("model"), Value::Ref(Some(*model))),
                        (name("step"), Value::Ref(None)),
                    ]);
                    cx.run_command(command_id("step.show"), settings, None);
                }
                ui.allocate_space(egui::vec2(ui.available_width(), 0.0));
            });
        });
}

/// The three numbers of the active tool. A typed or dragged number changes the selection; one
/// drag of a number is one history entry.
pub(super) fn number_bar(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    tool: Tool,
    target: &Target,
    gesture: &mut GestureId,
) {
    let (label, unit, now) = match tool {
        Tool::Select => return,
        Tool::Move => ("Move", Unit::Millimetre, target.moved),
        Tool::Turn => ("Turn", Unit::Radian, target.turn),
        Tool::Scale => ("Scale", Unit::Dimensionless, target.scale),
    };
    let mut wanted = now;
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        for (axis, axis_name) in ["X", "Y", "Z"].into_iter().enumerate() {
            let caption = ui.label(axis_name);
            // A factor is shown as a plain number, not as a percentage.
            let mut shown = if tool == Tool::Scale {
                now[axis]
            } else {
                to_display(unit, now[axis])
            };
            let mut field = DragValue::new(&mut shown)
                .fixed_decimals(if tool == Tool::Scale { 3 } else { 2 })
                .update_while_editing(false);
            field = if tool == Tool::Scale {
                field.range(0.0001..=10000.0).speed(0.01)
            } else {
                field.speed(0.5)
            };
            let response = ui.add(field).labelled_by(caption.id);
            if response.drag_started() || response.gained_focus() {
                *gesture = GestureId::fresh();
            }
            if response.changed() {
                wanted[axis] = if tool == Tool::Scale {
                    shown
                } else {
                    from_display(unit, shown)
                };
                if tool == Tool::Scale && target.linked {
                    wanted = now * (wanted[axis] / now[axis]);
                }
                changed = true;
            }
        }
        if tool != Tool::Scale {
            ui.label(suffix(unit).trim());
        }
    });
    if !changed || wanted == now {
        return;
    }
    let nodes = &target.nodes;
    let (command, values) = match tool {
        Tool::Select => return,
        Tool::Move => (
            "object.move",
            settings(nodes, vec![("by", Value::Point3(wanted - now))]),
        ),
        Tool::Turn => {
            let by: DVec3 = angles(rotation(wanted) * rotation(now).transpose());
            let values = vec![
                ("by", Value::Rotation(by)),
                ("centre", centre_value(nodes, target.centre)),
            ];
            ("object.turn", settings(nodes, values))
        }
        Tool::Scale => (
            "object.scale",
            scale_settings(nodes, wanted / now, target.centre),
        ),
    };
    cx.run_command(command_id(command), values, Some(*gesture));
}

/// What a view with no model says and offers, in the middle of `rect`.
pub(super) fn empty_view(ui: &mut Ui, cx: &mut PanelContext<'_>, rect: Rect) {
    let recent = cx.recent();
    let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
    let size = egui::vec2(400.0, 70.0 + row * recent.len() as f32);
    let middle = Rect::from_center_size(rect.center(), size);
    let builder = egui::UiBuilder::new()
        .max_rect(middle)
        .layout(egui::Layout::top_down(egui::Align::Center));
    ui.scope_builder(builder, |ui| {
        ui.colored_label(Color32::WHITE, cx.strings().text(View3dText::DropFiles));
        if ui.button(cx.strings().text(View3dText::Import)).clicked() {
            cx.invoke(command_id("file.import_stl"));
        }
        if ui
            .button(cx.strings().text(View3dText::OpenProject))
            .clicked()
        {
            cx.invoke(command_id("file.open"));
        }
        for path in recent {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let folder = path.parent().unwrap_or(path).display().to_string();
            let args = [("name", file.as_ref()), ("folder", folder.as_str())];
            let text = cx.strings().format(Text::MenuRecentEntry, &args);
            if ui.add(egui::Button::new(text).truncate()).clicked() {
                let settings = ParamValues::from([(name("path"), Value::Path(path.clone()))]);
                cx.run_command(command_id("file.open"), settings, None);
            }
        }
    });
}
