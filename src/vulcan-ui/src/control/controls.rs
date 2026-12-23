// SPDX-License-Identifier: GPL-3.0-only
//! The named controls of the interface: the list built from the accessibility tree, and the
//! checks that decide whether a person could click one.

use egui::accesskit::{NodeId, Role, Toggled, TreeUpdate};
use vulcan_cmd::control::ControlInfo;

/// The kind a panel is listed with.
const KIND_PANEL: &str = "panel";

/// The roles a person can act on, the role of a status text and the role of a panel. A node of
/// another role is not listed as a control.
const CONTROL_ROLES: [Role; 16] = [
    Role::Pane,
    Role::Button,
    Role::CheckBox,
    Role::RadioButton,
    Role::TextInput,
    Role::MultilineTextInput,
    Role::SpinButton,
    Role::Slider,
    Role::ColorWell,
    Role::ComboBox,
    Role::MenuItem,
    Role::Tab,
    Role::Link,
    Role::Switch,
    Role::Splitter,
    Role::Status,
];

/// A control found in the accessibility tree.
pub(crate) struct Control {
    /// The node that stands for the control; its number is the id of the control's widget.
    pub(crate) node: NodeId,
    /// What a caller sees of the control.
    pub(crate) info: ControlInfo,
}

/// Why a named control cannot be clicked.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// No control has the name.
    None,
    /// This many controls have the name.
    Several(usize),
    /// The control is switched off.
    Disabled,
    /// The control's centre lies outside the part of its widget that takes input, such as a
    /// control scrolled out of view.
    Outside,
    /// Another window is drawn over the control's centre.
    Covered,
}

/// The role as lower-case words joined by underscores, such as `menu_item`; a pane is a
/// `panel`.
fn role_name(role: Role) -> String {
    if role == Role::Pane {
        return KIND_PANEL.to_owned();
    }
    let debug = format!("{role:?}");
    let mut name = String::with_capacity(debug.len() + 4);
    for (at, letter) in debug.chars().enumerate() {
        if letter.is_uppercase() && at > 0 {
            name.push('_');
        }
        name.extend(letter.to_lowercase());
    }
    name
}

/// Gives the pane of a panel, the part `rect` of the window, a node named `name` in the
/// accessibility tree, so that the list of controls names the panel and says where it is.
pub(crate) fn name_panel(ctx: &egui::Context, id: egui::Id, rect: egui::Rect, name: &str) {
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(Role::Pane);
        node.set_label(name);
        node.set_bounds(egui::accesskit::Rect {
            x0: f64::from(rect.min.x),
            y0: f64::from(rect.min.y),
            x1: f64::from(rect.max.x),
            y1: f64::from(rect.max.y),
        });
    });
}

/// Marks the node of `response`, a label that shows a short status text, as a status and names it
/// by that text, so that the list of controls shows it. A plain label is not listed.
pub(crate) fn mark_status(response: &egui::Response) {
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Status);
        if let Some(text) = node.value().map(str::to_owned) {
            node.set_label(text);
        }
    });
}

/// Every named control and panel of `update`, from the top of the window to the bottom and, on one level,
/// from left to right.
///
/// The bounds of a node are in egui points from the content's top left; the root node's scale is
/// the pixel density and is not applied.
pub(crate) fn list(update: &TreeUpdate) -> Vec<Control> {
    let mut controls: Vec<Control> = update
        .nodes
        .iter()
        .filter(|(_, node)| CONTROL_ROLES.contains(&node.role()))
        .filter_map(|(id, node)| {
            let name = node.label()?.to_owned();
            let bounds = node.bounds()?;
            let checked = match node.toggled() {
                Some(Toggled::True) => Some(true),
                Some(Toggled::False) => Some(false),
                Some(Toggled::Mixed) | None => None,
            };
            Some(Control {
                node: *id,
                info: ControlInfo {
                    name,
                    kind: role_name(node.role()),
                    rect: [
                        bounds.x0,
                        bounds.y0,
                        bounds.x1 - bounds.x0,
                        bounds.y1 - bounds.y0,
                    ],
                    enabled: !node.is_disabled(),
                    checked,
                },
            })
        })
        .collect();
    controls.sort_by(|a, b| {
        let key = |control: &Control| (control.info.rect[1], control.info.rect[0]);
        key(a)
            .partial_cmp(&key(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    controls
}

/// The centre of the one control named `name`, in egui points, when a person could click it
/// there.
///
/// The widget is the one of the last drawn pass whose accessibility id is the control's node. Its
/// centre must lie inside the widget's input rectangle, and the window layer at the centre must
/// be the widget's own layer, so a control under a dialog is refused.
pub(crate) fn locate(
    ctx: &egui::Context,
    controls: &[Control],
    name: &str,
) -> Result<egui::Pos2, Refusal> {
    let mut named = controls
        .iter()
        .filter(|control| control.info.kind != KIND_PANEL && control.info.name == name);
    let Some(control) = named.next() else {
        return Err(Refusal::None);
    };
    let others = named.count();
    if others > 0 {
        return Err(Refusal::Several(others + 1));
    }
    if !control.info.enabled {
        return Err(Refusal::Disabled);
    }
    let [left, top, width, height] = control.info.rect;
    let centre = egui::pos2((left + width / 2.0) as f32, (top + height / 2.0) as f32);
    let widget = ctx.viewport(|viewport| {
        viewport
            .prev_pass
            .widgets
            .layers()
            .flat_map(|(_, widgets)| widgets.iter())
            .find(|widget| widget.id.accesskit_id() == control.node)
            .cloned()
    });
    let Some(widget) = widget else {
        return Err(Refusal::Outside);
    };
    if !widget.interact_rect.contains(centre) {
        return Err(Refusal::Outside);
    }
    if ctx.layer_id_at(centre) != Some(widget.layer_id) {
        return Err(Refusal::Covered);
    }
    Ok(centre)
}
