// SPDX-License-Identifier: AGPL-3.0-only
//! The area the graph is drawn in: the layout, panning and zooming, and what the pointer does.

use std::collections::{BTreeMap, BTreeSet};

use egui::{Color32, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, WidgetInfo};
use glam::DVec2;
use vulcan_graph::ObjectId;
use vulcan_graph::layout::{self, LayoutNode};
use vulcan_task::{Queue, Task, TaskEnd};

use super::level::{Level, Node, Shape, Status, Wire};
use super::{GraphText, GraphView, draw, input, set_fold_open};
use crate::control::input_unanswered;
use crate::theme::{self, Role};
use crate::{PanelContext, Text};

/// The closest and farthest the graph is zoomed.
const ZOOM: (f32, f32) = (0.25, 2.5);
/// The farthest that framing zooms out, at which the names of the nodes are still read.
const READABLE: f32 = 0.8;
/// How long a node runs before it says so, in seconds.
const BUSY_AFTER: f64 = 0.3;
/// How close to a wire a dropped node lands on it, in screen points.
const ON_WIRE: f32 = 10.0;

/// Where the graph point zero is on the screen, and how large a graph unit is.
#[derive(Clone, Copy)]
pub(super) struct Camera {
    pan: Vec2,
    pub(super) zoom: f32,
    /// The size of the area the camera looks into.
    room: Vec2,
}

/// What the primary button is dragging.
pub(super) enum Drag {
    /// Nodes, from where the drag began on the screen.
    Nodes { ids: Vec<ObjectId>, start: Pos2 },
    /// A new wire from the output of a node.
    Wire { from: ObjectId },
    /// A box around the nodes to select.
    Box { start: Pos2 },
}

/// The state of the drawing area of one level.
#[derive(Default)]
pub(super) struct Canvas {
    /// What the newest layout was asked for.
    asked: (Vec<LayoutNode>, Vec<(ObjectId, ObjectId)>),
    /// The layout being worked out.
    task: Option<Task<BTreeMap<ObjectId, DVec2>>>,
    /// The newest worked-out position of each node.
    placed: BTreeMap<ObjectId, DVec2>,
    /// `None` until the graph has been framed.
    pub(super) camera: Option<Camera>,
    /// Set while the graph waits to be framed again: whether the frame that asked is over.
    reframe: Option<bool>,
    pub(super) drag: Option<Drag>,
    /// The steps selected along with the selected one.
    pub(super) marked: BTreeSet<ObjectId>,
    /// The steps of the paste seen last.
    pasted: Vec<ObjectId>,
    /// When each running node was first seen running.
    running_since: BTreeMap<ObjectId, f64>,
}

impl Canvas {
    /// Asks for a new layout when the nodes or wires have changed, and takes in an ended one.
    fn lay_out(&mut self, ui: &egui::Ui, cx: &PanelContext<'_>, level: &Level) {
        let nodes: Vec<LayoutNode> = level
            .nodes
            .iter()
            .map(|node| LayoutNode {
                id: node.id,
                size: DVec2::new(f64::from(draw::NODE.x), f64::from(draw::NODE.y)),
                label_width: draw::label_width(ui, node),
                fixed: node.fixed,
            })
            .collect();
        let wires: Vec<(ObjectId, ObjectId)> = level
            .wires
            .iter()
            .map(|wire| (wire.from_node, wire.to_node))
            .collect();
        if (&nodes, &wires) != (&self.asked.0, &self.asked.1) {
            self.asked = (nodes.clone(), wires.clone());
            self.task = Some(
                cx.pool()
                    .submit(Queue::Interface, "graph.layout", move |_| {
                        layout::tidy(&nodes, &wires)
                    }),
            );
        }
        if let Some(task) = &mut self.task {
            match task.try_take() {
                Some(TaskEnd::Done(placed)) => {
                    self.placed = placed;
                    self.task = None;
                }
                Some(_) => self.task = None,
                None => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(10));
                    input_unanswered(ui.ctx());
                }
            }
        }
    }

    /// Marks the steps of a paste, once, when they are all in `level` and the selected step is
    /// one of them.
    pub(super) fn mark_pasted(
        &mut self,
        level: &Level,
        pasted: &[ObjectId],
        selected: Option<ObjectId>,
    ) {
        if pasted == self.pasted {
            return;
        }
        self.pasted = pasted.to_vec();
        let here = |step| level.nodes.iter().any(|node| node.members.contains(step));
        if selected.is_some_and(|step| pasted.contains(&step)) && pasted.iter().all(here) {
            self.marked = pasted.iter().copied().collect();
        }
    }

    /// Frames the whole graph again once the layout that follows this frame is there.
    pub(super) fn frame_after_layout(&mut self) {
        self.reframe = Some(false);
    }

    /// The top left corner of a node, in graph units.
    pub(super) fn position(&self, node: &Node) -> Option<DVec2> {
        node.fixed.or_else(|| self.placed.get(&node.id).copied())
    }

    /// Places the camera so that the whole graph is in `area`, at its own size or smaller but
    /// no smaller than `READABLE`. A graph that is then wider or taller than `area` starts at
    /// its left or top edge.
    fn frame_all(&mut self, area: Rect, level: &Level) {
        let mut bounds = Rect::NOTHING;
        for node in &level.nodes {
            let Some(at) = self.position(node) else {
                return;
            };
            let min = egui::pos2(at.x as f32, at.y as f32);
            bounds = bounds.union(Rect::from_min_size(
                min,
                draw::NODE + egui::vec2(180.0, 0.0),
            ));
        }
        if level.nodes.is_empty() {
            return;
        }
        let margin = egui::vec2(16.0, 16.0);
        let room = area.size() - margin * 2.0;
        let zoom = (room / bounds.size()).min_elem().clamp(READABLE, 1.0);
        let centred = area.center() - area.min - bounds.center().to_vec2() * zoom;
        let from_start = margin - bounds.min.to_vec2() * zoom;
        let size = bounds.size() * zoom;
        let pan = egui::vec2(
            if size.x > room.x {
                from_start.x
            } else {
                centred.x
            },
            if size.y > room.y {
                from_start.y
            } else {
                centred.y
            },
        );
        self.camera = Some(Camera {
            pan,
            zoom,
            room: area.size(),
        });
    }

    /// Pans with the middle or right button and zooms at the pointer with the wheel.
    fn navigate(&mut self, ui: &egui::Ui, area: Rect, background: &egui::Response) {
        let Some(camera) = &mut self.camera else {
            return;
        };
        if background.dragged_by(PointerButton::Middle)
            || background.dragged_by(PointerButton::Secondary)
        {
            camera.pan += background.drag_delta();
        }
        let Some(pointer) = ui.input(|input| input.pointer.hover_pos()) else {
            return;
        };
        if !ui.rect_contains_pointer(area) {
            return;
        }
        let factor =
            ui.input(|input| input.zoom_delta() * (input.smooth_scroll_delta().y / 300.0).exp());
        let zoom = (camera.zoom * factor).clamp(ZOOM.0, ZOOM.1);
        let from_origin = pointer - area.min - camera.pan;
        camera.pan -= from_origin * (zoom / camera.zoom - 1.0);
        camera.zoom = zoom;
    }
}

/// Where everything of one frame is on the screen.
pub(super) struct Frame<'a> {
    pub(super) level: &'a Level,
    pub(super) camera: Camera,
    pub(super) rects: BTreeMap<ObjectId, Rect>,
}

impl Frame<'_> {
    /// The ends of a wire on the screen.
    pub(super) fn ends(&self, wire: &Wire) -> Option<(Pos2, Pos2)> {
        let from = self.rects.get(&wire.from_node)?;
        let to = self.rects.get(&wire.to_node)?;
        let node = self.level.node(wire.to_node)?;
        let index = node
            .inputs
            .iter()
            .position(|input| Some(input) == wire.input.as_ref());
        let port = draw::input_port(*to, index.unwrap_or(0), node.inputs.len().max(1));
        Some((from.center_bottom(), port))
    }

    pub(super) fn node_at(&self, at: Pos2) -> Option<&Node> {
        self.level.nodes.iter().rev().find(|node| {
            self.rects
                .get(&node.id)
                .is_some_and(|rect| rect.expand(6.0).contains(at))
        })
    }

    /// The wire under `at` that does not touch any of `apart`.
    pub(super) fn wire_at(&self, at: Pos2, apart: &[ObjectId]) -> Option<&Wire> {
        self.level.wires.iter().find(|wire| {
            !apart.contains(&wire.from_node)
                && !apart.contains(&wire.to_node)
                && self.ends(wire).is_some_and(|(from, to)| {
                    let curve = draw::curve(from, to, self.camera.zoom);
                    draw::distance(&curve, at) <= ON_WIRE
                })
        })
    }
}

pub(super) fn show(
    view: &mut GraphView,
    ui: &mut egui::Ui,
    cx: &mut PanelContext<'_>,
    level: &Level,
) {
    let area = ui.available_rect_before_wrap();
    let background = ui.allocate_rect(area, Sense::click_and_drag());
    let painter = ui.painter().with_clip_rect(area);
    painter.rect_filled(area, 0.0, theme::colour(ui.ctx(), Role::Canvas));
    if level.nodes.is_empty() {
        painter.text(
            area.center(),
            egui::Align2::CENTER_CENTER,
            cx.strings().text(GraphText::Empty),
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().weak_text_color(),
        );
        return;
    }
    view.canvas.lay_out(ui, cx, level);
    match view.canvas.reframe {
        // The command that moves the nodes runs after the frame that asked for it.
        Some(false) => {
            view.canvas.reframe = Some(true);
            ui.ctx().request_repaint();
        }
        Some(true) if view.canvas.task.is_none() => {
            view.canvas.reframe = None;
            view.canvas.camera = None;
        }
        _ => {}
    }
    if view.canvas.camera.is_none() {
        view.canvas.frame_all(area, level);
    }
    if let Some(camera) = view.canvas.camera.as_mut() {
        // What is in the middle stays there when the panel changes its size.
        camera.pan += (area.size() - camera.room) / 2.0;
        camera.room = area.size();
    }
    view.canvas.navigate(ui, area, &background);
    let Some(camera) = view.canvas.camera else {
        return;
    };

    let pointer = ui.input(|input| input.pointer.latest_pos());
    let zoom = camera.zoom;
    let to_screen = |at: DVec2| area.min + camera.pan + egui::vec2(at.x as f32, at.y as f32) * zoom;
    let rects = level
        .nodes
        .iter()
        .filter_map(|node| {
            let mut rect =
                Rect::from_min_size(to_screen(view.canvas.position(node)?), draw::NODE * zoom);
            if let (Some(Drag::Nodes { ids, start }), Some(at)) = (&view.canvas.drag, pointer)
                && ids.contains(&node.id)
            {
                rect = rect.translate(at - *start);
            }
            Some((node.id, rect))
        })
        .collect();
    let frame = Frame {
        level,
        camera,
        rects,
    };
    let selected_step = cx.session().selected_step();
    if selected_step.is_none_or(|step| !view.canvas.marked.contains(&step)) {
        view.canvas.marked.clear();
    }

    frames(cx, ui, &painter, &frame);
    let stroke = Stroke::new(
        1.3 * zoom.max(0.7),
        ui.visuals().widgets.noninteractive.fg_stroke.color,
    );
    for wire in &level.wires {
        if let Some((from, to)) = frame.ends(wire) {
            draw::wire(&painter, from, to, zoom, stroke);
        }
    }

    let time = ui.input(|input| input.time);
    let running = |node: &&Node| node.status == Status::Running;
    view.canvas
        .running_since
        .retain(|&id, _| level.node(id).is_some_and(|node| running(&node)));
    for node in level.nodes.iter().filter(running) {
        view.canvas.running_since.entry(node.id).or_insert(time);
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    for node in &level.nodes {
        let Some(&rect) = frame.rects.get(&node.id) else {
            continue;
        };
        // A node that stands for a model or plate is selected as that record.
        let steps = view.model.is_some() && node.shape != Shape::OnPlate;
        let selected = if steps {
            node.members
                .iter()
                .any(|&id| selected_step == Some(id) || view.canvas.marked.contains(&id))
        } else {
            cx.session().selection().contains(node.id)
        };
        let since = view.canvas.running_since.get(&node.id);
        let busy = since.is_some_and(|since| time - since >= BUSY_AFTER);
        let look = draw::Look {
            zoom,
            selected,
            busy,
            time,
        };
        if busy {
            let mut updating = cx.strings().text(Text::Updating).to_owned();
            updating.push('…');
            painter.text(
                rect.center_bottom() + egui::vec2(0.0, 6.0 * zoom),
                egui::Align2::CENTER_TOP,
                updating,
                egui::FontId::proportional(10.0 * zoom),
                ui.visuals().weak_text_color(),
            );
        }
        draw::node(ui, &painter, node, rect, &look);
        input::node(view, ui, cx, &frame, node, rect, selected);
    }

    input::background(view, ui, cx, &background);
    input::drag_under_way(view, ui, cx, &painter, &frame);
}

/// Draws the folds that are open around their steps, each with its name, which closes it.
fn frames(
    cx: &mut PanelContext<'_>,
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    frame: &Frame<'_>,
) {
    let zoom = frame.camera.zoom;
    for fold in &frame.level.frames {
        let bounds = fold
            .members
            .iter()
            .filter_map(|id| frame.rects.get(id))
            .fold(Rect::NOTHING, |all, &rect| all.union(rect));
        if !bounds.is_positive() {
            continue;
        }
        let bounds = bounds.expand2(egui::vec2(12.0, 14.0) * zoom);
        let colour =
            Color32::from_hex(&fold.colour).unwrap_or_else(|_| ui.visuals().weak_text_color());
        painter.rect_stroke(bounds, 6.0, Stroke::new(1.0, colour), StrokeKind::Inside);
        let font = egui::FontId::proportional(11.0 * zoom);
        let title = painter.text(
            bounds.left_top(),
            egui::Align2::LEFT_BOTTOM,
            &fold.name,
            font,
            colour,
        );
        let response = ui.interact(
            title,
            egui::Id::unique(("graph.frame", fold.fold)),
            Sense::click(),
        );
        response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &fold.name));
        if response.double_clicked() {
            set_fold_open(cx, fold.fold, false);
        }
    }
}
