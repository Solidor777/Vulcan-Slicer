// SPDX-License-Identifier: AGPL-3.0-only
//! What the pointer does in the graph: clicks, switches, menus and drags, and the commands they
//! queue.

use std::collections::BTreeSet;

use egui::{Color32, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, WidgetInfo};
use glam::DVec2;
use vulcan_cmd::steps::GraphMod;
use vulcan_graph::scene;
use vulcan_graph::{GestureId, Message, ObjectId, ParamName, Value};

use super::canvas::{Drag, Frame};
use super::level::{Level, Node, Shape, Wire, stored_position};
use super::{COLOURS, GraphText, GraphView, draw, param, run, set_fold_open};
use crate::PanelContext;
use crate::panel_context::right_clicked;
use crate::shell_mod::command_id;
use crate::theme::{self, Role};

/// The space between the rows that the members of a fold get when they are moved, in graph units.
const ROW: f64 = 58.0;

/// The body, switches and ports of one node.
pub(super) fn node(
    view: &mut GraphView,
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    frame: &Frame<'_>,
    node: &Node,
    rect: Rect,
    selected: bool,
) {
    let zoom = frame.camera.zoom;
    let id = egui::Id::unique(("graph.node", node.id));
    let body = ui.interact(rect, id, Sense::click_and_drag());
    body.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, selected, &node.name));
    // A plate, and a model shown on it, stay where the layout puts them.
    let movable = !matches!(node.shape, Shape::Plate | Shape::OnPlate);
    if movable
        && body.drag_started_by(PointerButton::Primary)
        && let Some(start) = ui.input(|input| input.pointer.press_origin())
    {
        let ids = if selected {
            selected_nodes(view, cx, frame.level)
        } else {
            vec![node.id]
        };
        view.canvas.drag = Some(Drag::Nodes { ids, start });
    }
    if body.clicked() {
        click(view, ui, cx, node);
    }
    if body.double_clicked() {
        open(view, cx, node);
    }
    if body.secondary_clicked() {
        if selected {
            aim(view, cx, node);
        } else {
            click(view, ui, cx, node);
        }
    }
    body.context_menu(|ui| menu(view, ui, cx, frame.level, node));
    let lines = std::iter::once(&node.facts).chain(&node.notes);
    let hover: Vec<&str> = lines
        .map(String::as_str)
        .filter(|line| !line.is_empty())
        .collect();
    if !hover.is_empty() && view.canvas.drag.is_none() {
        body.on_hover_text(hover.join("\n"));
    }

    switches(view, ui, cx, node, rect, zoom);

    let painter = ui.painter().with_clip_rect(ui.max_rect());
    for index in 0..node.inputs.len() {
        let at = draw::input_port(rect, index, node.inputs.len());
        draw::port(&painter, at, zoom);
    }
    if node.output {
        let at = rect.center_bottom();
        draw::port(&painter, at, zoom);
        let area = Rect::from_center_size(at, egui::Vec2::splat((12.0 * zoom).max(10.0)));
        let port = ui.interact(area, id.with("output"), Sense::drag());
        let name = cx
            .strings()
            .format(GraphText::Output, &[("name", &node.name)]);
        port.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &name));
        let port = port.on_hover_text(cx.strings().text(GraphText::OutputHelp));
        if port.drag_started_by(PointerButton::Primary) {
            view.canvas.drag = Some(Drag::Wire { from: node.id });
        }
    }
}

/// The switch at the left edge, on or visible, and those at the right edge, template and shown.
fn switches(
    view: &GraphView,
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    node: &Node,
    rect: Rect,
    zoom: f32,
) {
    let side = egui::vec2(draw::SWITCH * zoom, rect.height());
    let id = egui::Id::unique(("graph.node", node.id));
    let strings = cx.strings();
    let step = node.shape == Shape::Step;
    if let Some(on) = node.on {
        let area = Rect::from_min_size(rect.min, side);
        let response = ui.interact(area, id.with("on"), Sense::click());
        let text = if step {
            GraphText::SwitchOn
        } else {
            GraphText::SwitchVisible
        };
        let name = strings.format(text, &[("name", &node.name)]);
        response
            .widget_info(|| WidgetInfo::selected(egui::Role::CheckBox, !node.import, on, &name));
        if node.import {
            response.on_hover_text(strings.text(GraphText::ImportAlwaysOn));
        } else if response
            .on_hover_text(strings.text(if step {
                GraphText::HintOn
            } else {
                GraphText::HintVisible
            }))
            .clicked()
        {
            if step {
                let settings = [
                    ("step", Value::Ref(Some(node.id))),
                    ("on", Value::Bool(!on)),
                ];
                run(cx, "step.set_on", settings, None);
            } else {
                let settings = [
                    ("objects", Value::RefList(vec![node.id])),
                    ("visible", Value::Bool(!on)),
                ];
                run(cx, "object.set_visible", settings, None);
            }
        }
    }
    if step {
        let min = egui::pos2(rect.right() - 2.0 * side.x, rect.top());
        let response = ui.interact(
            Rect::from_min_size(min, side),
            id.with("template"),
            Sense::click(),
        );
        let name = strings.format(GraphText::SwitchTemplate, &[("name", &node.name)]);
        let template = node.template;
        response.widget_info(|| WidgetInfo::selected(egui::Role::CheckBox, true, template, &name));
        let hint = strings.text(GraphText::HintTemplate);
        if response.on_hover_text(hint).clicked() {
            set_template(cx, node.id, !template);
        }
    }
    let model = match node.shape {
        Shape::Step => view.model,
        Shape::Model if node.shown => Some(node.id),
        _ => None,
    };
    let Some(model) = model else {
        return;
    };
    let min = egui::pos2(rect.right() - side.x, rect.top());
    let response = ui.interact(
        Rect::from_min_size(min, side),
        id.with("shown"),
        Sense::click(),
    );
    let text = if node.shown {
        GraphText::ShowFinal
    } else {
        GraphText::SwitchShown
    };
    let name = strings.format(text, &[("name", &node.name)]);
    let shown = node.shown;
    response.widget_info(|| WidgetInfo::selected(egui::Role::CheckBox, true, shown, &name));
    let hint = if shown {
        GraphText::HintFinal
    } else {
        GraphText::HintShown
    };
    if response.on_hover_text(strings.text(hint)).clicked() {
        show(cx, model, (!shown).then_some(node.id));
    }
}

/// Draws the result of `step` faintly beside the shown one, or no longer does.
fn set_template(cx: &mut PanelContext<'_>, step: ObjectId, on: bool) {
    let settings = [("step", Value::Ref(Some(step))), ("on", Value::Bool(on))];
    run(cx, "step.template", settings, None);
}

/// Makes `model` show `step`, or its final result.
fn show(cx: &mut PanelContext<'_>, model: ObjectId, step: Option<ObjectId>) {
    let settings = [
        ("model", Value::Ref(Some(model))),
        ("step", Value::Ref(step)),
    ];
    run(cx, "step.show", settings, None);
}

/// The nodes of the level that are selected.
fn selected_nodes(view: &GraphView, cx: &PanelContext<'_>, level: &Level) -> Vec<ObjectId> {
    let session = cx.session();
    let step = session.selected_step();
    level
        .nodes
        .iter()
        .filter(|node| !matches!(node.shape, Shape::Plate | Shape::OnPlate))
        .filter(|node| match view.model {
            Some(_) => node
                .members
                .iter()
                .any(|&id| step == Some(id) || view.canvas.marked.contains(&id)),
            None => session.selection().contains(node.id),
        })
        .map(|node| node.id)
        .collect()
}

/// Queues selecting `objects` and `step`.
fn select(cx: &mut PanelContext<'_>, objects: Vec<ObjectId>, step: Option<ObjectId>) {
    let settings = [
        ("objects", Value::RefList(objects)),
        ("step", Value::Ref(step)),
    ];
    run(cx, "select.set", settings, None);
}

/// A click selects the node; with Shift it is added, with Ctrl it is added or taken away.
fn click(view: &mut GraphView, ui: &egui::Ui, cx: &mut PanelContext<'_>, node: &Node) {
    let (add, toggle) = ui.input(|input| (input.modifiers.shift, input.modifiers.command));
    // The plate in the scene is selected with its Slice step, whose settings are its own.
    if node.shape == Shape::Plate {
        select(cx, vec![node.id], node.members.first().copied());
    } else if let Some(model) = view.model
        && node.shape != Shape::OnPlate
    {
        let marked = &mut view.canvas.marked;
        let current = cx.session().selected_step();
        let mut step = node.members.first().copied();
        if add || toggle {
            marked.extend(current);
            if toggle && node.members.iter().all(|id| marked.contains(id)) {
                marked.retain(|id| !node.members.contains(id));
                step = marked.first().copied();
            } else {
                marked.extend(&node.members);
            }
        } else {
            marked.clear();
            marked.extend(&node.members);
        }
        select(cx, vec![model], step);
    } else {
        let mut ids = cx.session().selection().ids().to_vec();
        if toggle && ids.contains(&node.id) {
            ids.retain(|&id| id != node.id);
        } else if add || toggle {
            ids.retain(|&id| id != node.id);
            ids.push(node.id);
        } else {
            ids = vec![node.id];
        }
        select(cx, ids, None);
    }
}

/// Makes a selected node the one its menu acts on: the selected step, with the marks kept, or
/// the model or group selected last.
fn aim(view: &mut GraphView, cx: &mut PanelContext<'_>, node: &Node) {
    if node.shape == Shape::Plate {
        select(cx, vec![node.id], node.members.first().copied());
        return;
    }
    match view.model.filter(|_| node.shape != Shape::OnPlate) {
        Some(model) => {
            view.canvas.marked.extend(&node.members);
            select(cx, vec![model], node.members.first().copied());
        }
        None => {
            let ids = right_clicked(cx.session().selection().ids(), node.id);
            select(cx, ids, None);
        }
    }
}

/// A double click opens the steps of a model, folds or unfolds a group, or opens a fold.
fn open(view: &mut GraphView, cx: &mut PanelContext<'_>, node: &Node) {
    match node.shape {
        Shape::Model | Shape::OnPlate | Shape::Plate => view.open(Some(node.id)),
        Shape::Group => {
            if !view.closed_groups.remove(&node.id) {
                view.closed_groups.insert(node.id);
            }
        }
        Shape::Fold => {
            if let Some(fold) = node.fold {
                set_fold_open(cx, fold, true);
            }
        }
        Shape::Step | Shape::Slice => {}
    }
}

/// The menu of a node.
fn menu(
    view: &mut GraphView,
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    level: &Level,
    node: &Node,
) {
    let strings = cx.strings();
    let item = |ui: &mut egui::Ui, text| ui.button(strings.text(text)).clicked();
    let commands: &[&str] = match node.shape {
        Shape::Model | Shape::OnPlate => &[
            "object.rename",
            "clipboard.copy",
            "clipboard.cut",
            "clipboard.paste",
            "object.copy",
            "object.separate",
            "object.drop",
            "object.delete",
            "step.add",
        ],
        Shape::Step => &[
            "object.rename",
            "clipboard.copy",
            "clipboard.cut",
            "clipboard.paste",
            "object.delete",
            "step.add",
        ],
        Shape::Group => &[
            "object.rename",
            "clipboard.copy",
            "clipboard.cut",
            "clipboard.paste",
            "object.copy",
            "object.separate",
            "object.drop",
            "object.delete",
        ],
        Shape::Slice => &["object.rename"],
        Shape::Fold => &["clipboard.copy", "clipboard.cut", "clipboard.paste"],
        Shape::Plate => &[],
    };
    for command in commands {
        cx.command_menu_item(ui, &command_id(command));
    }
    match node.shape {
        Shape::Slice => {}
        Shape::Model | Shape::OnPlate | Shape::Plate => {
            if item(ui, GraphText::MenuOpen) {
                open(view, cx, node);
            }
        }
        Shape::Group => {
            let text = if view.closed_groups.contains(&node.id) {
                GraphText::MenuUnfoldGroup
            } else {
                GraphText::MenuFoldGroup
            };
            if item(ui, text) {
                open(view, cx, node);
            }
        }
        Shape::Step => {
            if let Some(model) = view.model {
                let (text, step) = if node.shown {
                    (GraphText::MenuFinal, None)
                } else {
                    (GraphText::MenuShow, Some(node.id))
                };
                if item(ui, text) {
                    show(cx, model, step);
                }
            }
            let (text, command) = if node.frozen {
                (GraphText::MenuUnfreeze, "step.unfreeze")
            } else {
                (GraphText::MenuFreeze, "step.freeze")
            };
            if item(ui, text) {
                run(cx, command, [("step", Value::Ref(Some(node.id)))], None);
            }
            let template =
                egui::Button::selectable(node.template, strings.text(GraphText::MenuTemplate));
            if ui.add(template).clicked() {
                set_template(cx, node.id, !node.template);
            }
            match node.fold {
                Some(fold) => {
                    if item(ui, GraphText::MenuCloseFold) {
                        set_fold_open(cx, fold, false);
                    }
                    if item(ui, GraphText::MenuUnfold) {
                        let steps = Value::RefList(vec![node.id]);
                        run(cx, "graph.unfold", [("steps", steps)], None);
                    }
                }
                None => {
                    if item(ui, GraphText::MenuFold) {
                        if !view.canvas.marked.contains(&node.id) {
                            view.canvas.marked = BTreeSet::from([node.id]);
                        }
                        if let Some(model) = view.model {
                            select(cx, vec![model], Some(node.id));
                        }
                        cx.invoke(command_id("graph.fold"));
                    }
                }
            }
        }
        Shape::Fold => {
            if item(ui, GraphText::MenuOpenFold) {
                open(view, cx, node);
            }
            if item(ui, GraphText::MenuUnfold) {
                let steps = Value::RefList(node.members.clone());
                run(cx, "graph.unfold", [("steps", steps)], None);
            }
        }
    }
    // A plate has no colour.
    if node.shape == Shape::Plate {
        return;
    }
    ui.menu_button(strings.text(GraphText::MenuColour), |ui| {
        for (text, colour) in std::iter::once((GraphText::NoColour, "")).chain(COLOURS) {
            let mut label = egui::text::LayoutJob::default();
            let swatch = egui::TextFormat {
                color: Color32::from_hex(colour).unwrap_or(Color32::TRANSPARENT),
                ..Default::default()
            };
            label.append("■ ", 0.0, swatch);
            let plain = egui::TextFormat {
                color: ui.visuals().text_color(),
                ..Default::default()
            };
            label.append(strings.text(text), 0.0, plain);
            if ui.button(label).clicked() {
                set_colour(view, cx, level, node, colour);
            }
        }
    });
}

/// Colours the node, and with it the other selected nodes of the level.
fn set_colour(
    view: &GraphView,
    cx: &mut PanelContext<'_>,
    level: &Level,
    node: &Node,
    colour: &str,
) {
    let value = Value::Text(colour.to_owned());
    let mut ids = selected_nodes(view, cx, level);
    if !ids.contains(&node.id) {
        ids = vec![node.id];
    }
    if node.shape == Shape::OnPlate {
        ids = vec![node.id];
    }
    if view.model.is_none() || node.shape == Shape::OnPlate {
        let settings = [("objects", Value::RefList(ids)), ("colour", value)];
        run(cx, "object.set_colour", settings, None);
        return;
    }
    let gesture = GestureId::fresh();
    for node in ids.iter().filter_map(|&id| level.node(id)) {
        match (node.shape, node.fold) {
            (Shape::Fold, Some(fold)) => {
                let settings = [
                    ("objects", Value::RefList(vec![fold])),
                    ("name", Value::Text("colour".to_owned())),
                    ("value", value.clone()),
                ];
                run(cx, "object.set", settings, Some(gesture));
            }
            _ => {
                let settings = [
                    ("step", Value::Ref(Some(node.id))),
                    ("colour", value.clone()),
                ];
                run(cx, "step.set_colour", settings, Some(gesture));
            }
        }
    }
}

/// The empty area: a click selects nothing, a double click frames the graph, a drag selects with
/// a box.
pub(super) fn background(
    view: &mut GraphView,
    ui: &egui::Ui,
    cx: &mut PanelContext<'_>,
    response: &egui::Response,
) {
    if response.drag_started_by(PointerButton::Primary)
        && let Some(start) = ui.input(|input| input.pointer.press_origin())
    {
        view.canvas.drag = Some(Drag::Box { start });
    }
    if response.clicked() {
        view.canvas.marked.clear();
        run(cx, "select.none", [], None);
    }
    if response.double_clicked() {
        view.canvas.camera = None;
        ui.ctx().request_repaint();
    }
    if response.secondary_clicked()
        && let Some(model) = view.model
    {
        select(cx, vec![model], None);
    }
    response.context_menu(|ui| {
        cx.command_menu_item(ui, &command_id("step.add"));
        if ui.button(cx.strings().text(GraphText::Tidy)).clicked() {
            view.tidy(cx);
        }
    });
}

/// A wire that a drop would make.
struct Link {
    from: ObjectId,
    to: ObjectId,
    /// The input of a step; `None` for a model or group that is to move with another.
    input: Option<ParamName>,
}

impl Link {
    /// Why the wire may not be made.
    fn check(&self, cx: &PanelContext<'_>) -> Result<(), Message> {
        let editor = cx.session().editor();
        match &self.input {
            Some(input) => GraphMod::check_connect(editor.document(), self.from, self.to, input),
            None => scene::check_parent(editor.document(), self.to, Some(self.from)),
        }
    }

    fn run(&self, cx: &mut PanelContext<'_>, gesture: GestureId) {
        match &self.input {
            Some(input) => {
                let settings = [
                    ("from", Value::Ref(Some(self.from))),
                    ("to", Value::Ref(Some(self.to))),
                    ("input", Value::Text(input.as_str().to_owned())),
                ];
                run(cx, "graph.connect", settings, Some(gesture));
            }
            None => {
                let settings = [
                    ("objects", Value::RefList(vec![self.to])),
                    ("parent", Value::Ref(Some(self.from))),
                ];
                run(cx, "object.set_parent", settings, Some(gesture));
            }
        }
    }
}

/// The wire that dropping the wire of `from` on `target` at `at` would make. A step without
/// inputs is offered its first setting of that name, which the check refuses with the reason.
fn link_to(frame: &Frame<'_>, from: &Node, target: &Node, at: Pos2) -> Option<Link> {
    let rect = *frame.rects.get(&target.id)?;
    let count = target.inputs.len();
    let nearest = (0..count).min_by(|&a, &b| {
        let near = |index| draw::input_port(rect, index, count).distance(at);
        near(a).total_cmp(&near(b))
    });
    // Nothing moves with a plate, and a model on it does not feed another.
    if target.shape == Shape::Plate
        || (from.shape == Shape::OnPlate && target.shape == Shape::OnPlate)
    {
        return None;
    }
    let step = matches!(
        from.shape,
        Shape::Step | Shape::Fold | Shape::Slice | Shape::OnPlate
    );
    let input = || nearest.map_or_else(|| param("input"), |index| target.inputs[index].clone());
    Some(Link {
        // Folded steps hand on the result of their last and take it in at their first.
        from: *from.members.last()?,
        to: *target.members.first()?,
        input: step.then(input),
    })
}

/// What dropping a node on a wire does.
enum Insert {
    /// Moves a step of the model to the place `number`.
    Move { step: ObjectId, number: usize },
    /// Wires the node in between.
    Wire([Link; 2]),
}

/// How to insert `dragged` into `wire`, or why it may not be. `None` when there is nothing to
/// do.
fn insertion(
    cx: &PanelContext<'_>,
    model: Option<ObjectId>,
    dragged: &Node,
    wire: &Wire,
) -> Option<Result<Insert, Message>> {
    if dragged.shape == Shape::Fold {
        return None;
    }
    let editor = cx.session().editor();
    let chain = model.map_or_else(Vec::new, |model| scene::steps_of(editor.document(), model));
    let id = dragged.id;
    if chain.contains(&id) && chain.contains(&wire.from) && chain.contains(&wire.to) {
        let others: Vec<ObjectId> = chain.iter().copied().filter(|&step| step != id).collect();
        let index = others.iter().position(|&step| step == wire.from)?;
        let check =
            scene::check_move_step(editor.document(), editor.catalog(), id, Some(wire.from));
        return Some(check.map(|()| Insert::Move {
            step: id,
            number: index + 2,
        }));
    }
    let own = wire.input.as_ref().map(|_| {
        dragged
            .inputs
            .first()
            .cloned()
            .unwrap_or_else(|| param("input"))
    });
    let first = Link {
        from: wire.from,
        to: id,
        input: own,
    };
    let second = Link {
        from: id,
        to: wire.to,
        input: wire.input.clone(),
    };
    // A model or group first moves under the upper one, which leaves the second link no loop of
    // its own to make.
    let check = first.check(cx).and_then(|()| match second.input {
        Some(_) => second.check(cx),
        None => Ok(()),
    });
    Some(check.map(|()| Insert::Wire([first, second])))
}

/// Shows where the drag under way would end, and ends it when the button is let go.
pub(super) fn drag_under_way(
    view: &mut GraphView,
    ui: &egui::Ui,
    cx: &mut PanelContext<'_>,
    painter: &egui::Painter,
    frame: &Frame<'_>,
) {
    if view.canvas.drag.is_none() {
        return;
    }
    let (pointer, down, escaped) = ui.input(|input| {
        let escaped = input.key_pressed(egui::Key::Escape);
        (
            input.pointer.latest_pos(),
            input.pointer.primary_down(),
            escaped,
        )
    });
    let Some(pointer) = pointer.filter(|_| !escaped) else {
        view.canvas.drag = None;
        ui.ctx().request_repaint();
        return;
    };
    let released = !down;
    let zoom = frame.camera.zoom;
    let mut refused = None;
    match &view.canvas.drag {
        Some(Drag::Nodes { ids, start }) => {
            let dragged = match ids.as_slice() {
                &[id] => frame.level.node(id),
                _ => None,
            };
            let target = dragged.and_then(|node| {
                let wire = frame.wire_at(pointer, ids)?;
                Some((wire, insertion(cx, view.model, node, wire)?))
            });
            let mut insert = None;
            match target {
                Some((wire, Ok(found))) => {
                    if let Some((from, to)) = frame.ends(wire) {
                        let allowed = theme::colour(ui.ctx(), Role::Allowed);
                        draw::wire(painter, from, to, zoom, Stroke::new(3.0, allowed));
                    }
                    insert = Some(found);
                }
                Some((_, Err(why))) => refused = Some(why),
                None => {}
            }
            let by = (pointer - *start) / zoom;
            if released && refused.is_none() && by != egui::Vec2::ZERO {
                let by = DVec2::new(f64::from(by.x), f64::from(by.y));
                drop_nodes(view, cx, frame.level, ids, by, insert);
            }
        }
        Some(Drag::Wire { from }) => {
            if let Some(from) = frame.level.node(*from)
                && let Some(rect) = frame.rects.get(&from.id)
            {
                let stroke = Stroke::new(1.5, theme::colour(ui.ctx(), Role::Shown));
                draw::wire(painter, rect.center_bottom(), pointer, zoom, stroke);
                let under = frame.node_at(pointer).map(|node| node.id);
                let mut chosen = None;
                for target in frame.level.nodes.iter().filter(|node| node.id != from.id) {
                    let Some(link) = link_to(frame, from, target, pointer) else {
                        continue;
                    };
                    let check = link.check(cx);
                    let Some(&rect) = frame.rects.get(&target.id) else {
                        continue;
                    };
                    let around = rect.expand(4.0 * zoom);
                    let hovered = under == Some(target.id);
                    match check {
                        Ok(()) => {
                            let width = if hovered { 3.0 } else { 1.5 };
                            let allowed = theme::colour(ui.ctx(), Role::Allowed);
                            let stroke = Stroke::new(width, allowed);
                            painter.rect_stroke(around, 4.0, stroke, StrokeKind::Outside);
                            if hovered {
                                chosen = Some(link);
                            }
                        }
                        Err(why) => {
                            let dim = theme::colour(ui.ctx(), Role::Canvas).gamma_multiply(0.6);
                            painter.rect_filled(around, 4.0, dim);
                            if hovered {
                                refused = Some(why);
                            }
                        }
                    }
                }
                if released && let Some(link) = chosen {
                    link.run(cx, GestureId::fresh());
                }
            }
        }
        Some(Drag::Box { start }) => {
            let area = Rect::from_two_pos(*start, pointer);
            let visuals = ui.visuals();
            painter.rect_filled(area, 0.0, visuals.selection.bg_fill.gamma_multiply(0.25));
            painter.rect_stroke(area, 0.0, visuals.selection.stroke, StrokeKind::Inside);
            if released {
                select_box(view, ui, cx, frame, area);
            }
        }
        None => {}
    }
    if let Some(why) = refused {
        let text = cx.strings().message(&why);
        egui::Area::new(egui::Id::unique("graph.refusal"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pointer + egui::vec2(16.0, 16.0))
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(text));
            });
    }
    if released {
        view.canvas.drag = None;
        ui.ctx().request_repaint();
    }
}

/// Moves the dragged nodes, and inserts the dragged node into the wire it was dropped on.
fn drop_nodes(
    view: &GraphView,
    cx: &mut PanelContext<'_>,
    level: &Level,
    ids: &[ObjectId],
    by: DVec2,
    insert: Option<Insert>,
) {
    let document = cx.session().editor().document();
    let mut nodes = Vec::new();
    let mut from = Vec::new();
    for node in ids.iter().filter_map(|&id| level.node(id)) {
        let Some(at) = view.canvas.position(node) else {
            continue;
        };
        for (row, &member) in node.members.iter().enumerate() {
            let own = document.object(member).and_then(stored_position);
            let start = own.unwrap_or(at + DVec2::new(0.0, ROW * row as f64));
            nodes.push(member);
            from.extend([Value::number(start.x), Value::number(start.y)]);
        }
    }
    let gesture = GestureId::fresh();
    let by = vec![Value::number(by.x), Value::number(by.y)];
    let settings = [
        ("nodes", Value::RefList(nodes)),
        ("by", Value::List(by)),
        ("from", Value::List(from)),
    ];
    run(cx, "graph.move_nodes", settings, Some(gesture));
    match insert {
        Some(Insert::Move { step, number }) => {
            let number = i64::try_from(number).unwrap_or(i64::MAX);
            let settings = [("step", Value::Ref(Some(step))), ("to", Value::Int(number))];
            run(cx, "step.move", settings, Some(gesture));
        }
        Some(Insert::Wire(links)) => {
            for link in &links {
                link.run(cx, gesture);
            }
        }
        None => {}
    }
}

/// Selects the nodes the box touches; with Shift or Ctrl they join the selection.
fn select_box(
    view: &mut GraphView,
    ui: &egui::Ui,
    cx: &mut PanelContext<'_>,
    frame: &Frame<'_>,
    area: Rect,
) {
    let add = ui.input(|input| input.modifiers.shift || input.modifiers.command);
    let touched = frame.level.nodes.iter().filter(|node| {
        frame
            .rects
            .get(&node.id)
            .is_some_and(|rect| area.intersects(*rect))
    });
    if let Some(model) = view.model {
        if !add {
            view.canvas.marked.clear();
        } else {
            view.canvas.marked.extend(cx.session().selected_step());
        }
        view.canvas.marked.extend(
            touched
                .filter(|node| node.shape != Shape::OnPlate)
                .flat_map(|node| node.members.iter().copied()),
        );
        let step = view.canvas.marked.first().copied();
        select(cx, vec![model], step);
    } else {
        let mut ids = if add {
            cx.session().selection().ids().to_vec()
        } else {
            Vec::new()
        };
        for node in touched.filter(|node| node.shape != Shape::Plate) {
            if !ids.contains(&node.id) {
                ids.push(node.id);
            }
        }
        select(cx, ids, None);
    }
}
