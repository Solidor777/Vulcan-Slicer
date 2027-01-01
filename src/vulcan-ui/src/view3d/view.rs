// SPDX-License-Identifier: GPL-3.0-only
//! The view of the panel: the camera, the mouse in the picture and what is drawn over it.

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::f64::consts::FRAC_PI_4;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{
    self, Align2, Color32, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
};
use glam::{DMat3, DVec2, DVec3};
use vulcan_cmd::slice::{BodyState, SliceInfo, SliceState};
use vulcan_cmd::supports::ghost::GhostAsk;
use vulcan_cmd::{ParamValues, Value, plate};
use vulcan_geom::Box3;
use vulcan_geom::view::{CameraPose, Projection, ViewCamera};
use vulcan_graph::{ObjectId, Unit, scene};
use vulcan_render::gpu::Look;
use vulcan_render::navigate::{orbit, pan, side_camera, zoom};
use vulcan_render::screen::ScreenRect;
use vulcan_render::{Camera, CutPlane, Gizmo, GizmoDrawing, GizmoMode, GizmoSnap, ItemKind};

use super::attach::AttachTool;
use super::bars::{
    NumberDrag, View3dText, empty_view, how_many, number_bar, step_bar, step_marks, tool_rail,
};
use super::body;
use super::colours;
use super::cube;
use super::cut::{CutDrag, CutTool, CutView};
use super::drag::HandleDrag;
use super::facts::{Over, Said};
use super::holes::HoleTool;
use super::issues::{IssueMarks, box_lines, chosen_box, hollow_lines, issue_items, shown_issues};
use super::lay::{self, Areas};
use super::look::{self, ColourChoice};
use super::measure::Measure;
use super::menu::MenuFor;
use super::paint::{ChosenFor, PaintTool, selected_target};
use super::picture::{Extra, Hit, Picture, Surroundings};
use super::play::Motion;
use super::save::Saving;
use super::scene::{Bounds, Model, Target, models, plate_size, selected_nodes, target};
use super::section::{self, Cut, SectionDrag};
use super::slider::{self, Slider};
use super::supports::{Sight, SupportDrag, SupportView, Tooling};
use super::{
    Request, Shared, SupportTool, Tool, ViewTold, command_id, escape_free, lock, menu, name,
    paints_supports,
};
use crate::control::input_unanswered;
use crate::graph::name_of;
use crate::panel_context::{plate_of, right_clicked};
use crate::support::{asked_re_place, shown_model};
use crate::theme::{self, Role};
use crate::{NavAction, PanelContext, PanelView, Text, WheelAction};

/// The room above the bar for the focus frame of what stands in its first row, in points.
const FOCUS_ROOM: f32 = 2.0;

/// The height of the words written over the picture, in points.
pub(super) const TAG_FONT: f32 = 13.0;
/// The room round those words on their plate, in points.
pub(super) const TAG_ROOM: f32 = 3.0;
/// The room beside the letters of the Cut tool's sides that the issue's bar leaves, in points.
const LETTER_ROOM: f32 = 10.0;

/// The zoom factor per point of wheel travel, as its natural logarithm.
const WHEEL_ZOOM: f64 = 0.002;

/// The zoom factor per point of a zoom drag, as its natural logarithm.
const DRAG_ZOOM: f64 = 0.01;

/// A drag of the view's own camera.
struct NavDrag {
    action: NavAction,
    button: egui::PointerButton,
    start: Camera,
    /// The camera looked through when the drag began.
    side: ViewCamera,
    from: DVec2,
    /// The point an orbit turns about, once known.
    pivot: Option<DVec3>,
}

/// What the panel shows in the frame being drawn.
struct Content<'a> {
    tool: Tool,
    models: &'a [Model],
    target: Option<&'a Target>,
    cut: Option<Cut>,
    /// The plane of the Cut tool.
    cutting: Option<CutView>,
    /// The Drain hole tool is on.
    drilling: bool,
    /// The tool of the Support workspace, while the view is in it.
    support: Option<&'a Tooling>,
    /// The view is in the Preview workspace.
    preview: bool,
}

/// What lies over the picture and takes clicks: the handle of the cross-section and the areas of
/// the lay on face tool.
struct Overlay {
    handle: Option<section::Handle>,
    faces: Vec<lay::Seen>,
}

/// What the held mouse button is doing.
enum Drag {
    Handle(Box<HandleDrag>),
    /// A rectangle from the point of the press.
    Box(Pos2),
    Nav(NavDrag),
    /// The handle of the cross-section.
    Section(SectionDrag),
    /// A tip or a foot of a support.
    Support(SupportDrag),
    /// A handle of the Cut tool's plane.
    Cut(Box<CutDrag>),
    /// A drain hole over the surface.
    Hole,
    /// The mark of an attached model over its parent.
    Attach,
    /// A stroke of the brush.
    Paint,
    /// Cancelled with Esc; nothing more until the button is let go.
    Cancelled,
}

/// One step Escape takes back.
#[derive(Clone, Copy)]
enum Back {
    /// The wait for another model.
    Wait,
    /// The plane of the Cut tool.
    Plane,
    /// The first click of an attachment.
    Attach,
    /// The places measured between.
    Measure,
    /// The chosen drain hole.
    Hole,
    /// The tool itself.
    Tool,
}

/// What a pick was asked for.
#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Hover,
    Click {
        toggle: bool,
        at: Pos2,
        /// A click on a model goes to the layer at its height instead of choosing it.
        to_layer: bool,
    },
    Box {
        add: bool,
    },
    /// A place to measure from or to.
    Measure,
    Pivot,
    /// The menu to open at this point of the screen.
    Menu(Pos2),
}

pub(super) struct View3dView {
    shared: Arc<Mutex<Shared>>,
    /// The tool of the frame being drawn.
    tool: Tool,
    camera: Camera,
    side: ViewCamera,
    /// The free camera while a side camera is looked through.
    free: Camera,
    /// The cross-section of the picture.
    plane: Option<CutPlane>,
    /// The camera of a project that holds none: the plate filling most of the view.
    home: Camera,
    picture: Option<Picture>,
    /// Where the legend of the colours lies, while it shows.
    legend: Option<Rect>,
    bounds: Bounds,
    drag: Option<Drag>,
    wanted: Option<(Pick, ScreenRect)>,
    pending: Option<Pick>,
    /// The model under the pointer and the point of it seen there.
    hover: Option<(ObjectId, DVec3)>,
    /// Whether what is seen there is of its supports.
    hover_support: bool,
    /// Where the pointer and the camera were when the hover was last asked for.
    asked: Option<(Pos2, Camera)>,
    /// The drag of a number in the number bar.
    number: Option<NumberDrag>,
    /// The camera as the session holds it: of which project, which one and its pose.
    stored: Option<(u64, ViewCamera, Option<CameraPose>)>,
    /// Where the open menu stands, and what it is for.
    menu: Option<(Pos2, MenuFor)>,
    support: SupportView,
    cutter: CutTool,
    holes: HoleTool,
    attacher: AttachTool,
    painter: PaintTool,
    /// The issues on the models: the click that chooses one and the bar of the chosen one.
    marks: IssueMarks,
    /// The flat areas of the lay on face tool.
    areas: Areas,
    /// The number being typed while the bar asks how many copies to make.
    copies: Option<String>,
    /// What the layer slider keeps between frames.
    slider: Slider,
    /// The layers playing and the turntable.
    motion: Motion,
    /// The picture of the view being saved.
    saving: Option<Saving>,
    /// Whether the view has seen the models of the project since there were none.
    seen_models: bool,
}

fn point(pos: Pos2, rect: Rect) -> DVec2 {
    let at = pos - rect.min;
    DVec2::new(at.x.into(), at.y.into())
}

fn size_of_rect(rect: Rect) -> DVec2 {
    DVec2::new(rect.width().into(), rect.height().into())
}

/// The share of the view's width or height the framed plate spans.
const FILL: f64 = 0.9;

/// Whether `event` is a key going down.
fn is_key_press(event: &egui::Event) -> bool {
    matches!(event, egui::Event::Key { pressed: true, .. })
}

/// The layer of `slice` that the height `z_mm`, millimetres, lies in. A height on the border of
/// two layers belongs to the lower one, which it is the top of.
fn layer_at(z_mm: f64, slice: &SliceInfo) -> u32 {
    let above = (z_mm / slice.layer_mm - 1e-6).ceil().max(1.0) - 1.0;
    (above as u32).min(slice.layers.saturating_sub(1))
}

/// `camera` turned to look from the direction `from`, of length 1, at the ball of `radius` about
/// `centre`.
fn looking_from(camera: &Camera, from: DVec3, centre: DVec3, radius: f64, aspect: f64) -> Camera {
    // Straight down or up, +Y or -Y stands for up, as in the Top and Bottom views.
    let up = if from.truncate().length() > 1e-6 {
        DVec3::Z
    } else {
        DVec3::Y * from.z.signum()
    };
    let turned = Camera {
        eye: camera.target + from,
        up,
        ..*camera
    };
    vulcan_render::navigate::frame(&turned, centre, radius, aspect)
}

/// The box on the screen of the view `rect` round what `drawing` shows; none when it is empty.
fn screen_box(drawing: &GizmoDrawing, camera: &Camera, rect: Rect) -> Option<Rect> {
    let lines = drawing.lines.iter().flat_map(|line| [line.from, line.to]);
    let corners = drawing
        .triangles
        .iter()
        .flat_map(|triangle| triangle.corners);
    let viewport = size_of_rect(rect);
    let mut around = Rect::NOTHING;
    for point in lines.chain(corners) {
        if let Some(at) = camera.project(point, viewport) {
            around.extend_with(rect.min + egui::vec2(at.x as f32, at.y as f32));
        }
    }
    around.is_positive().then_some(around)
}

/// The corners of the plate of size `plate`, in millimetres.
fn plate_corners(plate: DVec3) -> [DVec3; 4] {
    [
        DVec3::ZERO,
        DVec3::new(plate.x, 0.0, 0.0),
        DVec3::new(0.0, plate.y, 0.0),
        DVec3::new(plate.x, plate.y, 0.0),
    ]
}

/// `camera` looking the same way, moved and centred so that `points` span `FILL` of a view of
/// `aspect` in the direction that is tighter.
///
/// Source: the perspective divide solved for the eye. A point at offset `x` across and `f` along
/// the view from the target is inside the half field of tangent `t` when `|x - s| <= (d + f) t`,
/// for the sideways shift `s` and the distance `d`; the smallest `d` and its `s` follow from the
/// largest `x - f t` and `-x - f t`.
fn fit(camera: &Camera, points: &[DVec3], aspect: f64) -> Camera {
    let forward = (camera.target - camera.eye).normalize();
    let right = forward.cross(camera.up).normalize();
    let up = right.cross(forward);
    let origin = points.iter().copied().sum::<DVec3>() / points.len() as f64;
    // The shift and the distance needed along one screen axis, for the half field `tangent`.
    let axis = |across: DVec3, tangent: f64| {
        let reach = |sign: f64| {
            points
                .iter()
                .map(|&point| {
                    let offset = point - origin;
                    sign * offset.dot(across) - offset.dot(forward) * tangent
                })
                .fold(f64::NEG_INFINITY, f64::max)
        };
        let (high, low) = (reach(1.0), reach(-1.0));
        ((high - low) / 2.0, (high + low) / 2.0)
    };
    let (shift_right, shift_up, projection, distance) = match camera.projection {
        Projection::Perspective { fov_y } => {
            let tangent = (fov_y / 2.0).tan() * FILL;
            let (x, width) = axis(right, tangent * aspect);
            let (y, height) = axis(up, tangent);
            let distance = (width / (tangent * aspect)).max(height / tangent);
            (x, y, camera.projection, distance)
        }
        Projection::Orthographic { .. } => {
            let (x, width) = axis(right, 0.0);
            let (y, height) = axis(up, 0.0);
            let height = 2.0 * height.max(width / aspect) / FILL;
            let projection = Projection::Orthographic { height };
            (x, y, projection, (camera.target - camera.eye).length())
        }
    };
    let target = origin + right * shift_right + up * shift_up;
    Camera {
        eye: target - forward * distance,
        target,
        projection,
        ..*camera
    }
}

/// Where the pointer ray meets the plate's plane, else the camera's target. A ray near the horizon
/// meets the plane far beyond what the camera looks at, so a meeting point more than twice the
/// view's distance, or height, from the target counts as none. An orthographic ray starts at the
/// eye's plane and runs both ways.
pub(super) fn plate_point(camera: &Camera, at: DVec2, viewport: DVec2) -> DVec3 {
    let ray = camera.ray(at, viewport);
    let along = -ray.origin.z / ray.dir.z;
    let (reach, both_ways) = match camera.projection {
        Projection::Perspective { .. } => (2.0 * (camera.target - camera.eye).length(), false),
        Projection::Orthographic { height } => (2.0 * height, true),
    };
    let met = (along.is_finite() && (both_ways || along > 0.0)).then(|| ray.at(along));
    met.filter(|point| point.distance(camera.target) <= reach)
        .unwrap_or(camera.target)
}

/// The selection after a click on `hit`. With `toggle` the hit is added or, when already
/// selected, removed, and a click on nothing keeps the selection.
fn after_click(selection: &[ObjectId], hit: Option<ObjectId>, toggle: bool) -> Vec<ObjectId> {
    let Some(id) = hit else {
        return if toggle {
            selection.to_vec()
        } else {
            Vec::new()
        };
    };
    if !toggle {
        return vec![id];
    }
    let mut kept: Vec<ObjectId> = selection.iter().copied().filter(|&o| o != id).collect();
    if kept.len() == selection.len() {
        kept.push(id);
    }
    kept
}

fn select(cx: &mut PanelContext<'_>, ids: Vec<ObjectId>) {
    let values = ParamValues::from([(name("objects"), Value::RefList(ids.into_iter().collect()))]);
    cx.run_command(command_id("select.set"), values, None);
}

impl View3dView {
    pub(super) fn new(shared: Arc<Mutex<Shared>>) -> View3dView {
        View3dView {
            shared,
            tool: Tool::Select,
            camera: Camera::fixed(),
            side: ViewCamera::Free,
            free: Camera::fixed(),
            plane: None,
            home: Camera::fixed(),
            picture: None,
            legend: None,
            bounds: Bounds::default(),
            drag: None,
            wanted: None,
            pending: None,
            hover: None,
            hover_support: false,
            support: SupportView::default(),
            cutter: CutTool::default(),
            holes: HoleTool::default(),
            attacher: AttachTool::default(),
            painter: PaintTool::default(),
            marks: IssueMarks::default(),
            asked: None,
            number: None,
            stored: None,
            menu: None,
            areas: Areas::default(),
            copies: None,
            slider: Slider::default(),
            motion: Motion::default(),
            saving: None,
            seen_models: false,
        }
    }

    /// Takes over the camera of the session when it has changed there: a project was opened or a
    /// command moved the camera.
    fn follow_session(&mut self, cx: &PanelContext<'_>) {
        let session = cx.session();
        let active = session.active_camera();
        let poses = session.camera_poses();
        let held = (session.project(), active, poses.get(&active).copied());
        if self.stored == Some(held) {
            return;
        }
        let camera_of = |side| poses.get(&side).map_or(self.home, Camera::from_pose);
        self.side = active;
        self.free = camera_of(ViewCamera::Free);
        self.camera = camera_of(active);
        self.stored = Some(held);
    }

    /// Keeps the plate filling a view of `aspect` while the project holds no camera and the user
    /// has not moved this one.
    fn follow_shape(&mut self, plate: DVec3, aspect: f64) {
        let home = fit(&Camera::fixed(), &plate_corners(plate), aspect);
        let held = matches!(self.stored, Some((.., Some(_))));
        if !held && self.drag.is_none() && self.camera == self.home {
            self.camera = home;
            self.free = home;
        }
        self.home = home;
    }

    /// Draws back when the first models reach above or beside what the untouched camera shows,
    /// so that an import into an empty project is seen whole.
    fn show_models_whole(&mut self, models: &[Model], plate: DVec3, viewport: DVec2) {
        if models.is_empty() {
            self.seen_models = false;
            return;
        }
        let boxes = models
            .iter()
            .filter_map(|model| self.bounds.around(&model.parts));
        let Some(around) = boxes.reduce(Box3::union) else {
            return;
        };
        // Models imported together are worked out one by one. The one look waits for them all.
        if !models.iter().all(|model| model.current) {
            return;
        }
        let held = matches!(self.stored, Some((.., Some(_))));
        if std::mem::replace(&mut self.seen_models, true) || held || self.camera != self.home {
            return;
        }
        let corners: [DVec3; 8] = std::array::from_fn(|corner| {
            let pick = |bit: usize, low: f64, high: f64| {
                if corner & bit == 0 { low } else { high }
            };
            DVec3::new(
                pick(1, around.min.x, around.max.x),
                pick(2, around.min.y, around.max.y),
                pick(4, around.min.z, around.max.z),
            )
        });
        let outside = |point: &DVec3| {
            self.camera
                .project(*point, viewport)
                .is_none_or(|at| at.cmplt(DVec2::ZERO).any() || at.cmpgt(viewport).any())
        };
        if corners.iter().any(outside) {
            let mut points = corners.to_vec();
            points.extend(plate_corners(plate));
            self.camera = fit(&Camera::fixed(), &points, viewport.x / viewport.y);
            self.free = self.camera;
        }
    }

    /// Hands the camera to the session once no drag holds it, so that the project keeps it.
    fn store_camera(&mut self, cx: &mut PanelContext<'_>) {
        let Some((project, side, pose)) = self.stored else {
            return;
        };
        let held = pose.map_or(self.home, |pose| Camera::from_pose(&pose));
        let now = self.camera.to_pose();
        // A turning camera is kept once it stands.
        let moving = self.drag.is_some() || self.motion.turning();
        if moving || (self.side == side && now == held.to_pose()) {
            return;
        }
        let (projection, key, value, unit) = match now.projection {
            Projection::Perspective { fov_y } => ("perspective", "fov", fov_y, Unit::Radian),
            Projection::Orthographic { height } => {
                ("orthographic", "height", height, Unit::Millimetre)
            }
        };
        let choice = |id: &str| Value::Choice(id.to_owned());
        let settings = ParamValues::from([
            (name("camera"), choice(self.side.id())),
            (name("eye"), Value::Point3(now.eye)),
            (name("target"), Value::Point3(now.target)),
            (name("up"), Value::Point3(now.up)),
            (name("projection"), choice(projection)),
            (name(key), Value::Number { value, unit }),
        ]);
        cx.run_command(command_id("camera.set"), settings, None);
        self.stored = Some((project, self.side, Some(now)));
    }

    /// Opens the menu of a right click at `pos`, once it is known what is under it.
    fn ask_menu(&mut self, pos: Pos2, rect: Rect) {
        if self.picture.is_some() {
            let at = point(pos, rect);
            self.wanted = Some((Pick::Menu(pos), ScreenRect::spanning(at, at)));
        } else {
            self.menu = Some((pos, MenuFor::Empty));
        }
    }

    /// The box around the selected models, else all, else the plate.
    fn around(&mut self, models: &[Model], plate: DVec3, all: bool) -> Box3 {
        let any_selected = !all && models.iter().any(|model| model.selected);
        models
            .iter()
            .filter(|model| model.selected || !any_selected)
            .filter_map(|model| self.bounds.around(&model.parts))
            .reduce(Box3::union)
            .unwrap_or(Box3 {
                min: DVec3::ZERO,
                max: plate.with_z(0.0),
            })
    }

    fn follow_requests(
        &mut self,
        cx: &PanelContext<'_>,
        models: &[Model],
        plate: DVec3,
        aspect: f64,
    ) {
        let requests = std::mem::take(&mut lock(&self.shared).requests);
        for request in requests {
            let all = matches!(request, Request::FrameAll);
            let around = self.around(models, plate, all);
            let (centre, radius) = (around.centre(), (around.size().length() / 2.0).max(1.0));
            match request {
                Request::Frame | Request::FrameAll => {
                    self.camera = if models.is_empty() {
                        fit(&self.camera, &plate_corners(plate), aspect)
                    } else {
                        vulcan_render::navigate::frame(&self.camera, centre, radius, aspect)
                    };
                }
                Request::Side(side) => {
                    if self.side == ViewCamera::Free {
                        self.free = self.camera;
                    }
                    self.side = side;
                    self.camera = side_camera(side, centre, radius, aspect).unwrap_or(self.free);
                }
                Request::Projection { perspective } => self.project_as(perspective),
                Request::From(from) => {
                    self.side = ViewCamera::Free;
                    self.camera = looking_from(&self.camera, from, centre, radius, aspect);
                }
                Request::Play(on, speed) => {
                    let top = cx.slice().layers.saturating_sub(1);
                    let view = cx.session().view_state();
                    self.motion
                        .play(on, speed, view.layer, view.layer_from, top);
                }
                Request::Turntable(on) => self.motion.turn(on),
            }
        }
    }

    /// Changes the projection, keeping what is seen at the target's depth the same size. A side
    /// camera is always orthographic, so asking it for perspective hands over to the free one.
    fn project_as(&mut self, perspective: bool) {
        let camera = &mut self.camera;
        let offset = camera.eye - camera.target;
        match (camera.projection, perspective) {
            (Projection::Orthographic { height }, true) => {
                let distance = height / (2.0 * (FRAC_PI_4 / 2.0).tan());
                camera.eye = camera.target + offset.normalize() * distance;
                camera.projection = Projection::Perspective { fov_y: FRAC_PI_4 };
                self.side = ViewCamera::Free;
            }
            (Projection::Perspective { fov_y }, false) => {
                let height = 2.0 * offset.length() * (fov_y / 2.0).tan();
                camera.projection = Projection::Orthographic { height };
            }
            _ => {}
        }
    }

    /// Starts a camera drag when a press in the picture is one of the navigation gestures.
    fn start_navigation(&mut self, ui: &Ui, cx: &PanelContext<'_>, rect: Rect) {
        let started = ui.input(|input| {
            let pos = input.pointer.interact_pos()?;
            let buttons = [
                egui::PointerButton::Primary,
                egui::PointerButton::Middle,
                egui::PointerButton::Secondary,
            ];
            buttons.into_iter().find_map(|button| {
                if !input.pointer.button_pressed(button) {
                    return None;
                }
                let action = NavAction::ALL.into_iter().find(|&action| {
                    cx.navigation().gesture(action).is_some_and(|gesture| {
                        gesture.is_pressed_by(
                            button,
                            input.modifiers,
                            cx.platform(),
                            &input.keys_down,
                        )
                    })
                })?;
                Some((action, button, pos))
            })
        });
        let Some((action, button, pos)) = started else {
            return;
        };
        let side = self.side;
        if action == NavAction::Orbit && self.side != ViewCamera::Free {
            if !cx.navigation().orbit_side_switches_free {
                return;
            }
            self.side = ViewCamera::Free;
        }
        let from = point(pos, rect);
        let mut pivot = None;
        if action == NavAction::Orbit {
            if self.picture.is_some() {
                self.wanted = Some((Pick::Pivot, ScreenRect::spanning(from, from)));
            } else {
                pivot = Some(plate_point(&self.camera, from, size_of_rect(rect)));
            }
        }
        self.drag = Some(Drag::Nav(NavDrag {
            action,
            button,
            start: self.camera,
            side,
            from,
            pivot,
        }));
    }

    fn wheel(&mut self, ui: &Ui, cx: &PanelContext<'_>, at: DVec2, viewport: DVec2) {
        let (scroll, pinch) =
            ui.input(|input| (input.smooth_scroll_delta(), f64::from(input.zoom_delta())));
        let mut factor = pinch;
        match cx.navigation().wheel {
            WheelAction::Zoom => factor *= (f64::from(scroll.y) * WHEEL_ZOOM).exp(),
            WheelAction::Pan => {
                let moved = at + DVec2::new(scroll.x.into(), scroll.y.into());
                self.camera = pan(&self.camera, at, moved, viewport);
            }
        }
        if factor != 1.0 {
            let hit = self.hover.map(|(_, point)| point);
            self.camera = zoom(&self.camera, at, viewport, factor, hit);
        }
    }

    /// The handles of the active tool on the selection.
    fn gizmo(tool: Tool, target: Option<&Target>) -> Option<Gizmo> {
        let mode = match tool {
            Tool::Select
            | Tool::LayOnFace
            | Tool::Cut
            | Tool::Attach
            | Tool::DrainHole
            | Tool::Paint
            | Tool::Measure => return None,
            Tool::Move => GizmoMode::Move,
            Tool::Turn => GizmoMode::Turn,
            Tool::Scale => GizmoMode::Scale,
        };
        let target = target?;
        Some(Gizmo {
            mode,
            centre: target.centre,
            axes: if tool == Tool::Scale {
                target.axes
            } else {
                DMat3::IDENTITY
            },
            snap: GizmoSnap::default(),
        })
    }

    /// The flat areas the lay on face tool offers on the selected model, or the Cut tool on the
    /// model its plane is over, and whether they are still being worked out.
    fn faces(
        &mut self,
        cx: &PanelContext<'_>,
        tool: Tool,
        cutting: Option<CutView>,
        models: &[Model],
        rect: Rect,
    ) -> (Vec<lay::Seen>, bool) {
        let selected = cutting.map_or_else(
            || cx.session().selection().primary(),
            |view| Some(view.model()),
        );
        let model = models.iter().find(|model| Some(model.id) == selected);
        match (tool, model) {
            (Tool::LayOnFace | Tool::Cut, Some(model)) => {
                self.areas.seen(cx, model, &self.camera, rect)
            }
            _ => (Vec::new(), false),
        }
    }

    /// What Escape takes back next: what was last set, else the tool.
    fn step_back(&self, cx: &PanelContext<'_>) -> Option<Back> {
        let shared = lock(&self.shared);
        if shared.other.is_some() {
            return Some(Back::Wait);
        }
        let model = cx.session().selection().primary();
        let project = cx.session().project();
        Some(match self.tool {
            Tool::Select => return None,
            Tool::Cut if model.is_some_and(|model| self.cutter.holds(model)) => Back::Plane,
            Tool::Attach if self.attacher.waiting() => Back::Attach,
            Tool::Measure if shared.measure.begun(project) => Back::Measure,
            Tool::DrainHole if self.holes.has_chosen() => Back::Hole,
            _ => Back::Tool,
        })
    }

    /// Takes one step back. True when there was a step to take back.
    fn back(&mut self, cx: &mut PanelContext<'_>) -> bool {
        let Some(step) = self.step_back(cx) else {
            return false;
        };
        match step {
            Back::Wait => lock(&self.shared).other = None,
            Back::Plane => self.cutter.leave(),
            Back::Attach => self.attacher.leave(),
            Back::Measure => lock(&self.shared).measure = Measure::default(),
            Back::Hole => self.holes.unchoose(),
            Back::Tool => {
                let select = Value::Choice(Tool::Select.id().to_owned());
                let settings = ParamValues::from([(name("tool"), select)]);
                cx.run_command(command_id("view.tool"), settings, None);
            }
        }
        true
    }

    /// Steps back on an Esc that no drag, menu or field takes.
    fn escape(&mut self, ui: &Ui, cx: &mut PanelContext<'_>) {
        let pressed = self.drag.is_none()
            && self.menu.is_none()
            && escape_free(ui.ctx(), cx)
            && ui.input(|input| input.modifiers.is_none() && input.key_pressed(Key::Escape));
        if pressed && self.back(cx) {
            ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
            ui.ctx().request_repaint();
        }
    }

    /// Follows the mouse and Esc.
    fn interact(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        gizmo: Option<Gizmo>,
        content: &Content<'_>,
        over: &Overlay,
    ) {
        let &Content {
            tool,
            models,
            target,
            support,
            cutting,
            drilling,
            ..
        } = content;
        let handle = over.handle.as_ref();
        let rect = response.rect;
        let viewport = size_of_rect(rect);
        let pos = ui.input(|input| input.pointer.latest_pos());
        let modifiers = ui.input(|input| input.modifiers);

        if matches!(
            self.drag,
            Some(
                Drag::Handle(_)
                    | Drag::Box(_)
                    | Drag::Section(_)
                    | Drag::Support(_)
                    | Drag::Cut(_)
                    | Drag::Hole
                    | Drag::Attach
                    | Drag::Paint
            )
        ) && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            match self.drag.replace(Drag::Cancelled) {
                Some(Drag::Handle(drag)) => drag.cancel(cx),
                Some(Drag::Section(drag)) => drag.cancel(cx),
                Some(Drag::Support(_)) => self.support.cancel(),
                Some(Drag::Cut(drag)) => drag.cancel(&mut self.cutter, cx),
                Some(Drag::Hole) => self.holes.cancel(cx),
                Some(Drag::Attach) => self.attacher.cancel(cx),
                Some(Drag::Paint) => self.painter.cancel(cx),
                _ => {}
            }
        }
        if self.drag.is_none() && response.contains_pointer() {
            self.start_navigation(ui, cx, rect);
        }
        if self.drag.is_none() && response.drag_started_by(egui::PointerButton::Primary) {
            let press = ui.input(|input| input.pointer.press_origin());
            if let Some(press) = press {
                let from = point(press, rect);
                let held =
                    gizmo.and_then(|gizmo| Some((gizmo, gizmo.hit(&self.camera, viewport, from)?)));
                self.drag = Some(match (held, target) {
                    (Some((_, handle)), _) if cutting.is_some() => {
                        cutting.zip(gizmo).map_or(Drag::Cancelled, |(view, gizmo)| {
                            let held = (gizmo, handle);
                            Drag::Cut(Box::new(CutDrag::new(&self.cutter, view, held, from)))
                        })
                    }
                    // Measuring is done by clicks.
                    _ if tool == Tool::Measure => Drag::Cancelled,
                    _ if drilling && self.holes.start_drag() => Drag::Hole,
                    _ if tool == Tool::Attach
                        && self
                            .attacher
                            .start_drag(cx, self.sight(rect), models, press) =>
                    {
                        Drag::Attach
                    }
                    _ if tool == Tool::Paint
                        && handle.is_none_or(|handle| handle.press(press).is_none()) =>
                    {
                        if self.painter.start_drag(press, modifiers.shift) {
                            Drag::Paint
                        } else {
                            Drag::Cancelled
                        }
                    }
                    (Some((gizmo, handle)), Some(target)) => {
                        let keep = lock(&self.shared).keep_on_plate;
                        let held = (target, keep);
                        Drag::Handle(Box::new(HandleDrag::new(gizmo, handle, from, held, cx)))
                    }
                    _ => match handle.and_then(|handle| handle.press(press)) {
                        Some(drag) => Drag::Section(drag),
                        None => match support {
                            None => Drag::Box(press),
                            Some(tooling) => {
                                let seen = (self.sight(rect), models, tooling);
                                let front = self.front();
                                match self.support.press(ui, cx, seen, press, front.as_ref()) {
                                    Some(drag) => Drag::Support(drag),
                                    None if tooling.tool == SupportTool::Select => Drag::Box(press),
                                    // Adding and bracing are done by clicks.
                                    None => Drag::Cancelled,
                                }
                            }
                        },
                    },
                });
            }
        }

        let down = |button| ui.input(|input| input.pointer.button_down(button));
        match &mut self.drag {
            Some(Drag::Handle(drag)) => {
                if let Some(pos) = pos {
                    let ctrl = modifiers.command;
                    drag.step(point(pos, rect), ctrl, &self.camera, viewport, cx);
                }
                if !down(egui::PointerButton::Primary) {
                    self.drag = None;
                }
            }
            Some(Drag::Cut(drag)) => {
                if let Some(pos) = pos {
                    let to = point(pos, rect);
                    let ctrl = modifiers.command;
                    drag.step(to, ctrl, &self.camera, viewport, &mut self.cutter, cx);
                }
                if !down(egui::PointerButton::Primary) {
                    self.drag = None;
                }
            }
            Some(Drag::Hole) => {
                if !down(egui::PointerButton::Primary) {
                    if let Some(pos) = pos {
                        self.holes.release(pos);
                    }
                    self.drag = None;
                }
            }
            Some(Drag::Attach) => {
                if !down(egui::PointerButton::Primary) {
                    if let Some(pos) = pos {
                        self.attacher.release(pos);
                    }
                    self.drag = None;
                }
            }
            Some(Drag::Paint) => {
                if !down(egui::PointerButton::Primary) {
                    self.painter.release();
                    self.drag = None;
                }
            }
            Some(Drag::Section(drag)) => {
                if let Some(pos) = pos {
                    drag.step(pos, cx);
                }
                if !down(egui::PointerButton::Primary) {
                    self.drag = None;
                }
            }
            Some(Drag::Box(from)) => {
                if !down(egui::PointerButton::Primary) {
                    if let Some(pos) = pos {
                        let area = ScreenRect::spanning(point(*from, rect), point(pos, rect));
                        let add = modifiers.command;
                        if support.is_some() {
                            // A box takes supports behind the model too, so no pick is asked.
                            let sight = Sight {
                                camera: self.camera,
                                rect,
                                cut: self.plane,
                            };
                            self.support.boxed(cx, sight, models, area, add);
                        } else {
                            self.wanted = Some((Pick::Box { add }, area));
                        }
                    }
                    self.drag = None;
                }
            }
            Some(Drag::Support(drag)) => {
                if !down(egui::PointerButton::Primary) {
                    if let Some(pos) = pos {
                        let sight = Sight {
                            camera: self.camera,
                            rect,
                            cut: self.plane,
                        };
                        self.support.release(sight, drag, pos);
                    }
                    self.drag = None;
                }
            }
            Some(Drag::Nav(nav)) => {
                if let Some(pos) = pos {
                    let to = point(pos, rect);
                    let moved = to - nav.from;
                    match nav.action {
                        NavAction::Pan => {
                            self.camera = pan(&nav.start, nav.from, to, viewport);
                        }
                        NavAction::Zoom => {
                            let factor = (-moved.y * DRAG_ZOOM).exp();
                            self.camera = zoom(&nav.start, nav.from, viewport, factor, None);
                        }
                        NavAction::Orbit => {
                            if let Some(pivot) = nav.pivot
                                && moved != DVec2::ZERO
                            {
                                self.camera = orbit(&nav.start, pivot, moved);
                            }
                        }
                    }
                }
                if !down(nav.button) {
                    // A click is not a drag: what the pointer's tremor moved goes back.
                    if response.secondary_clicked() {
                        self.camera = nav.start;
                        self.side = nav.side;
                    }
                    self.drag = None;
                }
            }
            Some(Drag::Cancelled) => {
                if !down(egui::PointerButton::Primary) {
                    self.drag = None;
                }
            }
            None => {
                let at = pos.map(|pos| point(pos, rect));
                if let Some(at) = at
                    && response.contains_pointer()
                {
                    self.wheel(ui, cx, at, viewport);
                }
                // The Cut tool's handles may cover a small model; a click there that drags
                // nothing goes to the face under it.
                let over_face = pos.is_some_and(|pos| lay::under(&over.faces, pos).is_some());
                let on_handle = at.is_some_and(|at| {
                    !(cutting.is_some() && over_face)
                        && gizmo.is_some_and(|g| g.hit(&self.camera, viewport, at).is_some())
                }) || pos
                    .is_some_and(|pos| handle.is_some_and(|handle| handle.press(pos).is_some()));
                if response.clicked_by(egui::PointerButton::Primary)
                    && !on_handle
                    && let (Some(pos), Some(at)) = (pos, at)
                {
                    let waiting = lock(&self.shared).other.is_some();
                    let face = lay::under(&over.faces, pos).filter(|_| !waiting);
                    let model = cx.session().selection().primary();
                    if tool == Tool::Measure && !waiting {
                        self.wanted = Some((Pick::Measure, ScreenRect::spanning(at, at)));
                    } else if let (Some(face), Some(view)) = (face, cutting) {
                        let face = &over.faces[face];
                        self.cutter.set(cx, &view, face.middle, face.normal, None);
                    } else if let (Some(face), Some(model)) = (face, model) {
                        lay::lay(cx, model, over.faces[face].normal);
                    } else if drilling && !waiting {
                        self.holes.click(pos);
                    } else if tool == Tool::Attach && !waiting {
                        self.attacher.click(pos);
                    } else if tool == Tool::Paint && !waiting {
                        self.painter.click(pos, modifiers.shift);
                    } else {
                        let toggle = modifiers.command;
                        // A click that may choose an issue first looks for one along its ray.
                        let chooses = !toggle && !waiting && self.chooses_issues(support);
                        let rows = shown_issues(cx);
                        let sight = self.sight(rect);
                        if chooses && self.marks.click(cx, sight, pos, &rows) {
                            ui.ctx().request_repaint();
                        } else if let Some(tooling) = support
                            && self.picture.is_none()
                        {
                            let seen = (sight, models, tooling);
                            self.support.click(ui, cx, seen, pos, None, toggle);
                        } else {
                            let to_layer =
                                content.preview && tool == Tool::Select && !toggle && !waiting;
                            let pick = Pick::Click {
                                toggle,
                                at: pos,
                                to_layer,
                            };
                            self.wanted = Some((pick, ScreenRect::spanning(at, at)));
                        }
                    }
                }
            }
        }
        if response.secondary_clicked()
            && let Some(pos) = pos
        {
            match support {
                Some(_) if self.picture.is_none() => {
                    let sight = self.sight(rect);
                    let on = self.support.menu_at(cx, sight, models, pos, None);
                    let on = if on { MenuFor::Support } else { MenuFor::Empty };
                    self.menu = Some((pos, on));
                }
                _ => self.ask_menu(pos, rect),
            }
        }
    }

    /// Whether a click may choose an issue: they show on a picture and the tool selects.
    fn chooses_issues(&self, support: Option<&Tooling>) -> bool {
        let selects = support.is_none_or(|held| held.tool == SupportTool::Select);
        selects && self.picture.is_some() && lock(&self.shared).show().issues
    }

    fn sight(&self, rect: Rect) -> Sight {
        Sight {
            camera: self.camera,
            rect,
            cut: self.plane,
        }
    }

    /// What the last answered pick under the pointer saw.
    fn front(&self) -> Option<Hit> {
        self.hover.map(|(model, point)| Hit {
            model: Some(model),
            support: self.hover_support,
            point,
        })
    }

    /// Combines the selected model with `hit` when that is another one, and ends the wait.
    fn combine(shared: &Mutex<Shared>, cx: &mut PanelContext<'_>, hit: Option<ObjectId>) {
        let waiting = lock(shared).other;
        let Some((model, (command, _))) =
            waiting.and_then(|((model, _), other)| Some((model, other.parts()?)))
        else {
            return;
        };
        let Some(with) = hit.filter(|&with| with != model) else {
            return;
        };
        let settings = ParamValues::from([
            (name("model"), Value::Ref(Some(model))),
            (name("with"), Value::Ref(Some(with))),
        ]);
        cx.run_command(command_id(command), settings, None);
        lock(shared).other = None;
    }

    /// Takes the answer of the last pick and asks for the next.
    fn pick(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        rect: Rect,
        models: &[Model],
        support: Option<&Tooling>,
    ) {
        let sight = self.sight(rect);
        let chooses = self.chooses_issues(support);
        let Some(picture) = &mut self.picture else {
            return;
        };
        let scale = f64::from(ui.ctx().pixels_per_point());
        if let Some(hits) = picture.take_pick() {
            let first = hits.first().map(|hit| (hit.model, hit.point));
            let selection = cx.session().selection().ids();
            match self.pending.take() {
                Some(Pick::Hover) => {
                    self.hover = first.and_then(|(model, point)| Some((model?, point)));
                    self.hover_support = hits.first().is_some_and(|hit| hit.support);
                }
                Some(Pick::Click { .. }) if lock(&self.shared).other.is_some() => {
                    Self::combine(&self.shared, cx, first.and_then(|(id, _)| id));
                }
                Some(Pick::Click {
                    toggle,
                    at,
                    to_layer,
                }) => {
                    let issue = (chooses && !toggle)
                        .then(|| {
                            let rows = shown_issues(cx);
                            let plate = plate_size(cx.session().editor().document());
                            let hit = hits.first();
                            self.marks.under(hit, &rows, plate)
                        })
                        .flatten();
                    if let Some(key) = issue {
                        let values = ParamValues::from([(name("key"), Value::Text(key))]);
                        cx.run_command(command_id("issue.go_to"), values, None);
                    } else if let Some(tooling) = support {
                        let seen = (sight, models, tooling);
                        self.support.click(ui, cx, seen, at, hits.first(), toggle);
                    } else if let Some((_, place)) =
                        first.filter(|_| to_layer && !cx.slice().figures.is_empty())
                    {
                        let slice = cx.slice();
                        if slice.layers > 0 && slice.layer_mm > 0.0 {
                            section::show_layer(cx, layer_at(place.z, &slice));
                        }
                    } else if !matches!(first, Some((None, _))) {
                        // A click on the sliced layers leaves the selection.
                        let ids = after_click(selection, first.and_then(|(id, _)| id), toggle);
                        select(cx, ids);
                    }
                }
                Some(Pick::Box { add }) => {
                    let mut ids: BTreeSet<ObjectId> =
                        hits.iter().filter_map(|hit| hit.model).collect();
                    if add {
                        ids.extend(selection);
                    }
                    select(cx, ids.into_iter().collect());
                }
                Some(Pick::Measure) => {
                    if let Some((_, place)) = first {
                        let project = cx.session().project();
                        lock(&self.shared).measure.click(project, place);
                        ui.ctx().request_repaint();
                    }
                }
                Some(Pick::Pivot) => {
                    let viewport = size_of_rect(rect);
                    if let Some(Drag::Nav(nav)) = &mut self.drag {
                        let plate = plate_point(&nav.start, nav.from, viewport);
                        nav.pivot = Some(first.map_or(plate, |(_, point)| point));
                    }
                }
                Some(Pick::Menu(at)) => {
                    let front = hits.first();
                    let on_support =
                        support.is_some() && self.support.menu_at(cx, sight, models, at, front);
                    let on = if on_support {
                        MenuFor::Support
                    } else if let Some((Some(id), _)) = first {
                        select(cx, right_clicked(selection, id));
                        MenuFor::Model
                    } else {
                        MenuFor::Empty
                    };
                    self.menu = Some((at, on));
                }
                None => {}
            }
        }
        let pointer = ui
            .input(|input| input.pointer.hover_pos())
            .filter(|pos| rect.contains(*pos) && !cube::area(rect).contains(*pos));
        if pointer.is_none() {
            self.hover = None;
            self.asked = None;
        }
        // A click or a box takes the place of a hover that is not answered yet.
        if self.wanted.is_none()
            && self.pending.is_none()
            && self.drag.is_none()
            && let Some(pos) = pointer
            && self.asked != Some((pos, self.camera))
        {
            let at = point(pos, rect);
            self.wanted = Some((Pick::Hover, ScreenRect::spanning(at, at)));
            self.asked = Some((pos, self.camera));
        }
        if matches!(self.pending, None | Some(Pick::Hover))
            && let Some((pick, area)) = self.wanted.take()
        {
            picture.request_pick(ScreenRect {
                min: area.min * scale,
                max: area.max * scale,
            });
            self.pending = Some(pick);
        }
        if self.pending.is_some() {
            ui.ctx().request_repaint();
        }
        if self.wanted.is_some() || self.pending.is_some_and(|pick| pick != Pick::Hover) {
            input_unanswered(ui.ctx());
        }
    }

    /// Shows the next layer while the layers play, which they do in Preview.
    fn play(&mut self, ui: &Ui, cx: &mut PanelContext<'_>, preview: bool) {
        if !self.motion.playing() {
            return;
        }
        let slice = cx.slice();
        let top = slice.layers.checked_sub(1).filter(|_| preview);
        let Some(top) = top else {
            self.motion.stop_play();
            return;
        };
        let time = ui.input(|input| input.time);
        if let Some(layer) = self.motion.layer(time, top)
            && layer != cx.session().view_state().layer
        {
            section::show_layer(cx, layer);
        }
        if self.motion.playing() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
    }

    /// Turns the camera about `pivot` while the turntable runs. A drag of the view ends it.
    fn turn(&mut self, ui: &Ui, response: &egui::Response, pivot: DVec3) {
        if response.dragged() {
            self.motion.stop_turning();
        }
        if !self.motion.turning() {
            return;
        }
        // A button held on the view holds the turntable until it drags or is let go.
        if response.is_pointer_button_down_on() || self.drag.is_some() {
            self.motion.hold();
        } else {
            self.side = ViewCamera::Free;
            let time = ui.input(|input| input.time);
            self.camera = self.motion.turned(time, &self.camera, pivot);
        }
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }

    /// Takes the picture of the view `rect` while one is to be saved or copied.
    fn save(&mut self, ui: &Ui, cx: &mut PanelContext<'_>, rect: Rect) {
        if let Some(to) = lock(&self.shared).save.take() {
            self.saving = Some(Saving::new(to, ui.ctx()));
        }
        let Some(saving) = &mut self.saving else {
            return;
        };
        if !saving.step(ui, cx, rect, &self.shared) {
            self.saving = None;
        }
    }

    /// The picture and everything drawn over it.
    fn view(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        content: &Content<'_>,
        size: egui::Vec2,
    ) {
        let &Content {
            tool,
            models,
            target,
            cut,
            cutting,
            drilling,
            support,
            ..
        } = content;
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }
        let document = cx.session().editor().document();
        let plate = plate_size(document);
        let no_model = !document
            .objects()
            .any(|object| object.kind().to_string() == scene::MODEL);
        let viewport = size_of_rect(rect);
        self.follow_shape(plate, viewport.x / viewport.y);
        self.follow_session(cx);
        self.show_models_whole(models, plate, viewport);
        // A key ends the play, though a shortcut may have taken it already.
        if ui.input(|input| input.raw.events.iter().any(is_key_press)) {
            self.motion.stop_play();
        }
        self.follow_requests(cx, models, plate, viewport.x / viewport.y);
        self.play(ui, cx, content.preview);
        let choices = *lock(&self.shared).choices();
        let layers_chosen = body::takes_over(choices.layers, tool, support.is_some());
        let layered = cx.sliced_body().filter(|_| layers_chosen);
        if layered.is_some() {
            // No model is under the pointer on the sliced layers.
            self.hover = None;
        }
        let gizmo = cutting.map_or_else(|| Self::gizmo(tool, target), |view| view.gizmo());
        let gizmo = gizmo.filter(|_| layered.is_none());
        let around = self.around(models, plate, false);
        self.turn(ui, &response, around.centre());
        let handle = cut.and_then(|cut| section::Handle::new(cut, &around, &self.camera, rect));
        let (faces, facing) = self.faces(cx, tool, cutting, models, rect);
        let over = Overlay { handle, faces };
        let plane = cutting.map_or_else(
            || cut.map(|cut| cut.ranged(choices.section_plane(cut.plane()))),
            |view| view.plane(),
        );
        self.plane = plane;
        self.interact(ui, cx, &response, gizmo, content, &over);
        {
            let mut shared = lock(&self.shared);
            shared.around = around;
            shared.drawn = Some((self.camera, rect, plane));
        }

        let (gizmo, highlighted) = match &self.drag {
            Some(Drag::Handle(drag)) => (Some(drag.gizmo(target)), Some(drag.handle)),
            Some(Drag::Cut(drag)) => (drag.shown(), Some(drag.handle)),
            _ => {
                let at = ui.input(|input| input.pointer.hover_pos());
                let under = gizmo
                    .zip(at)
                    .and_then(|(gizmo, at)| gizmo.hit(&self.camera, viewport, point(at, rect)));
                (gizmo, under)
            }
        };
        let palette = theme::palette(ui.ctx());
        let mut handles = gizmo.map_or_else(GizmoDrawing::default, |gizmo| {
            gizmo.drawing(&self.camera, viewport, highlighted, &palette)
        });
        let grips = gizmo.and_then(|_| screen_box(&handles, &self.camera, rect));
        step_marks(ui.ctx(), cx, &mut handles);
        let list = cx.issues();
        let shows = lock(&self.shared).show().issues;
        let rows = list.rows(cx.session().issue_view());
        // The chosen issue shows also where the marks of the others are switched off.
        if shows && choices.look == Look::Xray {
            let marked = shown_issues(cx);
            let layer_mm =
                plate::print_settings(cx.session().editor().document(), plate_of(cx.session()))
                    .map_or(0.0, |print| print.layer_mm);
            let chosen = cx.session().issue();
            handles
                .lines
                .extend(hollow_lines(ui.ctx(), &marked, chosen, layer_mm));
        }
        let chosen = cx.session().issue();
        let chosen = chosen.and_then(|key| rows.iter().copied().find(|issue| issue.key == key));
        let chosen = chosen.map(|issue| {
            let session = cx.session();
            let settings = plate::print_settings(session.editor().document(), plate_of(session));
            let layer_mm = settings.map_or(0.0, |print| print.layer_mm);
            (issue, chosen_box(issue, layer_mm))
        });
        if let Some((_, bounds)) = chosen {
            let colour = theme::line_colour(ui.ctx(), Role::ChosenMark);
            handles.lines.extend(box_lines(bounds, colour));
        }

        let painter = ui.painter_at(rect);
        // Texts over the picture stand on a veil of the panel, so any picture keeps them legible.
        let plate_fill = theme::veil(ui.ctx(), Role::Panel, 180);
        let ink = theme::colour(ui.ctx(), Role::Text);
        let tag = |at: Pos2, align: Align2, words: &str| {
            let font = FontId::proportional(TAG_FONT);
            let galley = painter.layout_no_wrap(words.to_owned(), font, ink);
            let area = align.anchor_size(at, galley.size());
            painter.rect_filled(area.expand(TAG_ROOM), TAG_ROOM, plate_fill);
            painter.galley(area.min, galley, ink);
            area
        };
        let text = |at: Pos2, align: Align2, words: &str| {
            tag(at, align, words);
        };

        let mut behind = models.iter().any(|model| !model.current);
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let sight = self.sight(rect);
        let held = match &self.drag {
            Some(Drag::Support(drag)) => Some(drag),
            _ => None,
        };
        // A click that puts an end of a fin anew shows no faint support.
        let puts_fin_end = asked_re_place(ui.ctx()).is_some_and(|wanted| wanted.fin_end);
        let ghost = self
            .support
            .ghost(ui, cx, (sight, models, support), pointer, held)
            .filter(|_| !puts_fin_end);
        let mut extras = if support.is_some() {
            let front = self.front();
            // While something is dragged, nothing else is pointed at.
            let at = ui.input(|input| input.pointer.hover_pos());
            let at = at.filter(|_| self.drag.is_none());
            let seen = (sight, models);
            self.support
                .extras(ui, cx, seen, at, front.as_ref(), ghost.as_deref())
        } else {
            Vec::new()
        };
        let mut hole_note = None;
        if drilling {
            let at = ui.input(|input| input.pointer.hover_pos());
            let at =
                at.filter(|at| rect.contains(*at) && matches!(self.drag, None | Some(Drag::Hole)));
            let shown = self.holes.follow(ui, cx, models, sight, at, &mut handles);
            hole_note = shown.note;
            // In x-ray the drill of a hole shows in full, as the other markings do.
            let xray = choices.look == Look::Xray;
            extras.extend(shown.extras.into_iter().map(|extra| Extra {
                kind: if xray { ItemKind::Marking } else { extra.kind },
                ..extra
            }));
        } else {
            self.holes.leave(ui, cx);
        }
        let at = ui.input(|input| input.pointer.hover_pos());
        let at = at.filter(|at| rect.contains(*at));
        if tool == Tool::Attach {
            let at = at.filter(|_| matches!(self.drag, None | Some(Drag::Attach)));
            extras.extend(
                self.attacher
                    .follow(ui, cx, models, sight, at, &mut handles),
            );
        } else {
            self.attacher.leave();
        }
        if tool == Tool::Paint {
            let at = at.filter(|_| matches!(self.drag, None | Some(Drag::Paint)));
            // In the Support workspace the brush stays on the model whose supports step it is.
            let only = support.and_then(|_| cx.session().selection().primary());
            let seen = (models, only);
            self.painter.follow(ui, cx, seen, sight, at, &mut handles);
        } else {
            self.painter.leave();
        }
        extras.extend(self.painter.shown(ui, cx, models, tool == Tool::Paint));
        let body_items = layered.as_ref().map_or_else(Vec::new, |layers| {
            // What is marked on the models has nothing to lie on.
            extras.clear();
            let colour = theme::mesh_colour(ui.ctx(), Role::Model);
            body::items(ui.ctx(), layers, colour)
        });
        if shows || cx.session().issue().is_some() {
            let mut marked = shown_issues(cx);
            // The chosen issue keeps its shape where the marks of the others are switched off.
            // Shapes of issues tint the colours of a colour view: only the chosen one keeps its.
            if !shows || lock(&self.shared).colours() != ColourChoice::Own {
                let chosen = cx.session().issue();
                marked.retain(|issue| Some(issue.key.as_str()) == chosen);
            }
            extras.extend(issue_items(ui.ctx(), &marked));
        }
        #[cfg(test)]
        {
            let findings = extras
                .iter()
                .filter(|extra| extra.kind == ItemKind::Finding);
            let lines = chosen.map_or(0, |(_, bounds)| {
                box_lines(bounds, theme::line_colour(ui.ctx(), Role::ChosenMark)).count()
            });
            lock(&self.shared).issues_drawn = [findings.count(), lines];
        }
        if let Some(state) = cx.gpu() {
            let picture = self.picture.get_or_insert_with(|| Picture::new(state));
            let scale = ui.ctx().pixels_per_point();
            let size = [rect.width() * scale, rect.height() * scale]
                .map(|side| side.round().max(1.0) as u32);
            let hovered = self.hover.map(|(id, _)| id);
            let (look, light, colours) = {
                let shared = lock(&self.shared);
                (
                    shared.look(),
                    shared.light(),
                    look::colours(&shared, ui.ctx(), cx),
                )
            };
            // The layers have no edges of their own.
            let look = match look {
                Look::Wire if layered.is_some() => Look::Solid,
                look => look,
            };
            let colours = if layered.is_some() {
                body::colours(colours)
            } else {
                colours
            };
            let surroundings = Surroundings {
                project: cx.session().project(),
                camera: &self.camera,
                size,
                plate,
                handles: &handles,
                cut: plane,
                cut_only: cutting.map(|view| view.model()),
                extras: &extras,
                body: &body_items,
                look,
                light,
                colours,
                wire_px: scale,
                palette,
                model_colour: theme::mesh_colour(ui.ctx(), Role::Model),
                support_colour: theme::mesh_colour(ui.ctx(), Role::Support),
            };
            let (texture, waiting) = picture.draw(cx.pool(), models, hovered, &surroundings);
            behind |= waiting;
            #[cfg(test)]
            lock(&self.shared).faint.clone_from(&picture.faint);
            #[cfg(test)]
            {
                lock(&self.shared).worn = Some(picture.worn.clone());
            }
            let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.image(texture, rect, whole, Color32::WHITE);
        } else {
            let fill = theme::colour(ui.ctx(), Role::Background);
            painter.rect_filled(rect, 0.0, fill);
            let words = cx.strings().text(View3dText::NoGraphics);
            text(
                rect.left_bottom() + egui::vec2(8.0, -8.0),
                Align2::LEFT_BOTTOM,
                words,
            );
        }
        if let Some(pos) = self.marks.answer() {
            let at = point(pos, rect);
            let pick = Pick::Click {
                toggle: false,
                at: pos,
                to_layer: content.preview && tool == Tool::Select,
            };
            self.wanted = Some((pick, ScreenRect::spanning(at, at)));
        }
        if self.marks.waits() {
            ui.ctx().request_repaint();
            input_unanswered(ui.ctx());
        }
        self.pick(ui, cx, rect, models, support);
        if support.is_some() {
            if self.support.waits() {
                input_unanswered(ui.ctx());
            }
            let handles =
                tool != Tool::Paint && support.is_some_and(|held| held.tool == SupportTool::Select);
            self.support
                .paint_handles(&painter, cx, sight, models, handles);
        }
        let pointer = ui.input(|input| input.pointer.hover_pos());
        let hovered = pointer.and_then(|at| lay::under(&over.faces, at));
        if cutting.is_some() {
            // Only the face a click would take shows, so that the plane stays in sight.
            if let Some(face) = hovered {
                lay::paint(&painter, &over.faces[face..=face], Some(0));
            }
        } else {
            lay::paint(&painter, &over.faces, hovered);
        }
        if let Some(letters) = cutting.and_then(|view| view.letters(&self.camera, rect)) {
            for (at, letter) in letters {
                text(at, Align2::CENTER_CENTER, cx.strings().text(letter));
            }
        }
        {
            let mut shared = lock(&self.shared);
            if tool == Tool::Measure {
                let project = cx.session().project();
                let strings = cx.strings();
                let measure = &shared.measure;
                measure.paint(project, &painter, &self.camera, rect, strings);
            } else {
                shared.measure = Measure::default();
            }
        }
        if facing {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        if let Some(handle) = &over.handle {
            handle.paint(&painter);
        }
        let facts = Over {
            painter: &painter,
            camera: &self.camera,
            rect,
        };
        if choices.show.size_box && !models.is_empty() {
            facts.sizes(around, cx.strings(), text);
        }
        if choices.show.balance
            && let Some(balance) = cx.balance()
        {
            let info = cx.slice();
            let first = info.figures.first().map(|figure| figure.area_mm2);
            let stand = info.stands.iter().find(|it| it.model == balance.model);
            let contact_mm2 = if info.stands.is_empty() {
                // The area of a whole layer is that of no one model among several.
                first.filter(|_| !balance.several)
            } else {
                stand.map(|stand| stand.contact_mm2)
            };
            let said = Said {
                contact_mm2,
                model: balance
                    .several
                    .then(|| name_of(cx.session(), balance.model)),
                old: contact_mm2.is_some() && info.state != SliceState::Ready,
                keep_off: self.legend,
            };
            if let Some((area, words)) = facts.balance(&balance, said, cx.strings(), tag) {
                let help = cx.strings().text(View3dText::BalanceHelp);
                let id = ui.scope_id().with("view3d.balance");
                let said = ui.interact(area, id, egui::Sense::hover());
                said.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &words));
                said.on_hover_text(help);
            }
        }

        if layers_chosen {
            let state = cx.body_state();
            if let Some((words, help)) = body::note(cx.strings(), state, layered.as_deref()) {
                let at = rect.center_top() + egui::vec2(0.0, 8.0);
                let area = tag(at, Align2::CENTER_TOP, &words);
                let id = ui.scope_id().with("view3d.layers_note");
                let said = ui.interact(area, id, egui::Sense::hover());
                said.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &words));
                if let Some(help) = help {
                    said.on_hover_text(help);
                }
            }
            if matches!(state, BodyState::Building(_)) {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        }
        if behind {
            let words = cx.strings().text(Text::Updating);
            text(
                rect.right_bottom() - egui::vec2(8.0, 8.0),
                Align2::RIGHT_BOTTOM,
                words,
            );
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        let pointer = ui.input(|input| input.pointer.hover_pos());
        let refused = self.support.refusal(pointer);
        if let (Some(why), Some(pos)) = (refused, pointer) {
            let why = cx.strings().message(why);
            text(pos + egui::vec2(14.0, 14.0), Align2::LEFT_TOP, &why);
        }
        match (&self.drag, pointer) {
            (Some(Drag::Handle(drag)), Some(pos)) if !drag.readout.is_empty() => {
                text(
                    pos + egui::vec2(14.0, 14.0),
                    Align2::LEFT_TOP,
                    &drag.readout,
                );
            }
            (Some(Drag::Cut(drag)), Some(pos)) if !drag.readout.is_empty() => {
                text(
                    pos + egui::vec2(14.0, 14.0),
                    Align2::LEFT_TOP,
                    &drag.readout,
                );
            }
            (Some(Drag::Box(from)), Some(pos)) => {
                painter.rect(
                    Rect::from_two_pos(*from, pos),
                    0.0,
                    theme::veil(ui.ctx(), Role::ChosenMark, 20),
                    Stroke::new(1.0, theme::colour(ui.ctx(), Role::ChosenMark)),
                    StrokeKind::Inside,
                );
            }
            (None | Some(Drag::Support(_)), Some(pos))
                if rect.contains(pos)
                    && ghost.as_ref().is_some_and(|ghost| {
                        // Before the first click of a fin there is no pair of places to name
                        // a fault of.
                        let begins = matches!(ghost.ask, GhostAsk::AddFin { first: None, .. });
                        ghost.edit.is_some() && ghost.made.is_err() && !begins
                    }) =>
            {
                if let Some(Err(why)) = ghost.as_ref().map(|ghost| &ghost.made) {
                    let why = cx.strings().message(why);
                    text(pos + egui::vec2(14.0, 14.0), Align2::LEFT_TOP, &why);
                }
            }
            (None, Some(pos)) if rect.contains(pos) && hole_note.is_some() => {
                if let Some(note) = hole_note {
                    let note = cx.strings().text(note);
                    // Near an edge of the view the note moves inwards, so that all of it shows.
                    let font = FontId::proportional(TAG_FONT);
                    let size = painter.layout_no_wrap(note.to_owned(), font, ink).size();
                    let last = rect.max - size - egui::Vec2::splat(TAG_ROOM);
                    let at = (pos + egui::vec2(14.0, 14.0)).min(last);
                    text(at, Align2::LEFT_TOP, note);
                }
            }
            (None, Some(pos)) if rect.contains(pos) => {
                // The tools of supports work on one model, whose name would cover them.
                let worked_on = content.support.and_then(|_| shown_model(cx.session()));
                let under = self
                    .hover
                    .filter(|&(id, _)| Some(id) != worked_on)
                    .and_then(|(id, _)| models.iter().find(|model| model.id == id));
                if let Some(model) = under {
                    text(pos + egui::vec2(14.0, 14.0), Align2::LEFT_TOP, &model.name);
                }
            }
            _ => {}
        }
        if no_model {
            empty_view(ui, cx, rect);
        }
        let step_height = step_bar(ui, cx, rect);
        if let Some((issue, bounds)) = chosen {
            // With a tool on, the top row of the picture is left to the tool's bar.
            let tool_on = tool != Tool::Select
                || support.is_some_and(|held| held.tool != SupportTool::Select);
            let row = if tool_on {
                ui.spacing().interact_size.y + ui.spacing().item_spacing.y
            } else {
                0.0
            };
            let taken = step_height.max(row);
            let letters = cutting.and_then(|view| view.letters(&self.camera, rect));
            let grips = letters.into_iter().flatten().fold(grips, |grips, (at, _)| {
                let letter = Rect::from_center_size(at, egui::Vec2::splat(2.0 * LETTER_ROOM));
                Some(grips.map_or(letter, |grips| grips.union(letter)))
            });
            let over = [grips, self.legend];
            self.marks.bar(ui, cx, sight, issue, bounds, (taken, over));
        }
        // The legend stands under the cube.
        let under = rect.with_min_y(cube::area(rect).bottom().min(rect.bottom()));
        let legend = colours::legend(ui, cx, &self.shared, under, layered.as_deref());
        // The bar of an issue is placed before the legend is drawn.
        if std::mem::replace(&mut self.legend, legend) != legend {
            ui.ctx().request_repaint();
        }
        cube::show(ui, cx, &self.camera, rect);
        self.save(ui, cx, rect);
        self.store_camera(cx);
        if let Some((at, on)) = self.menu
            && !menu::show(ui, cx, at, on)
        {
            self.menu = None;
        }
    }
}

impl PanelView for View3dView {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let slice = cx.slice();
        let painting = paints_supports(&self.shared, cx.session());
        self.motion.follow_frame(ui.ctx().cumulative_pass_nr());
        let (tool, preview, section, tooling, measuring) = {
            let mut shared = lock(&self.shared);
            if std::mem::take(&mut shared.copy_asked) {
                self.copies = Some("1".to_owned());
            }
            let section = section::shown(cx, &shared);
            let measuring = shared.tool == Tool::Measure;
            let tooling = (shared.support && !shared.preview).then(|| Tooling {
                tool: if painting || measuring {
                    SupportTool::Select
                } else {
                    shared.support_tool
                },
                type_name: shared.add_type.clone(),
                shape: shared.add_shape,
            });
            // In the Support workspace the tools of supports take the place of the model's, but
            // for the brush on a step of supports and for measuring.
            let tool = if tooling.is_some() && !painting && !measuring {
                Tool::Select
            } else {
                shared.tool
            };
            (tool, shared.preview, section, tooling, measuring)
        };
        self.tool = tool;
        {
            // A selected Skin or Supports step is a choice of what to paint.
            let mut shared = lock(&self.shared);
            let model = cx.session().selection().primary();
            let here = ChosenFor::new(cx.session(), (shared.support, shared.preview), model);
            if let Some(target) = selected_target(cx.session()) {
                shared.paint_target = Some(target);
                shared.paint_for = None;
            }
            match shared.paint_for {
                Some(chosen) if chosen.left(here) => {
                    shared.paint_target = None;
                    shared.paint_for = None;
                }
                chosen if shared.paint_target.is_some() => {
                    shared.paint_for = Some(here.keeping(chosen));
                }
                _ => {}
            }
            self.painter.target = shared.paint_target;
            self.painter.chosen_on = shared.paint_for.and_then(ChosenFor::model);
        }
        match &tooling {
            Some(tooling) => {
                self.escape(ui, cx);
                if self.drag.is_none() && self.menu.is_none() {
                    self.support.leave(ui, cx, tooling.tool);
                }
            }
            None => {
                self.support.cancel();
                self.escape(ui, cx);
            }
        }
        // The sliced layers are kept while any workspace asks for them.
        let wants_body = lock(&self.shared).choices.iter().any(|held| held.layers);
        cx.want_body(wants_body);
        let view = cx.session().view_state();
        let top = slice.layers.checked_sub(1);
        // Preview opens at the middle layer while none was chosen.
        let opening = preview && !view.layer_chosen;
        // A new slice with fewer layers shows the nearest one it has, and a layer set below the
        // lower end takes that end along.
        let below = view.layer_from.is_some_and(|from| from > view.layer);
        let wanted = top.and_then(|top| {
            if opening {
                Some(slice.layers / 2)
            } else {
                (view.layer > top || below).then_some(view.layer.min(top))
            }
        });
        if let Some(wanted) = wanted {
            section::show_layer(cx, wanted);
        }
        let layer = wanted.unwrap_or(view.layer.min(top.unwrap_or(u32::MAX)));
        let from = view.layer_from.map(|from| from.min(layer));
        // The Cut tool's plane takes the place of the cross-section.
        let section = section.filter(|_| tool != Tool::Cut);
        let cut = section.and_then(|held| Cut::new(held, layer, from, preview, &slice));
        let (mut unchosen, mut plane_set) = (false, false);
        ui.horizontal_top(|ui| {
            theme::panel(ui, |ui| match &tooling {
                Some(tooling) => {
                    let tools = SupportTool::ALL.map(|(_, id, label, help, _)| (id, label, help));
                    let brush = painting || measuring;
                    let on = if brush { "" } else { tooling.tool.id() };
                    tool_rail(ui, cx, "view.support_tool", &tools, on);
                }
                None => {
                    let tools = Tool::ALL.map(|(_, id, label, help)| (id, label, help));
                    tool_rail(ui, cx, "view.tool", &tools, tool.id());
                }
            });
            ui.vertical(|ui| {
                let mut models = models(cx.session(), cx.evaluator());
                let tools = cx.tools();
                // The wait for another model belongs to the model it was started for, and to the
                // project as it was then.
                let selected = cx.session().selection().primary();
                let revision = cx.session().editor().document().revision();
                lock(&self.shared)
                    .other
                    .take_if(|((model, at), _)| Some(*model) != selected || *at != revision);
                for model in &mut models {
                    model.faint = tools.contains(&model.id);
                    let skins = cx.skinned(model.id);
                    model.dress(&skins);
                }
                let cutting = if tool == Tool::Cut {
                    let bounds = &mut self.bounds;
                    let middle = |parts: &_| bounds.around(parts).map(Box3::centre);
                    self.cutter.follow(cx, &mut models, middle)
                } else {
                    self.cutter.leave();
                    None
                };
                let other = lock(&self.shared)
                    .other
                    .and_then(|((kept, _), other)| Some((kept, other.parts()?)));
                let target = target(cx.session(), cx.evaluator(), |id| cx.world_box(id));
                if selected_nodes(cx.session()).is_empty() {
                    self.copies = None;
                }
                plane_set = cutting.is_some_and(|view| view.is_set());
                unchosen = match tool {
                    Tool::Move | Tool::Turn | Tool::Scale => target.is_none(),
                    Tool::Cut | Tool::Attach => {
                        !models.iter().any(|model| Some(model.id) == selected)
                    }
                    _ => false,
                };
                // Scale shows the size of what is selected.
                let size_mm = target.as_ref().and_then(|target| match target.nodes[..] {
                    [only] if models.iter().any(|model| model.id == only) => models
                        .iter()
                        .find(|model| model.id == only)
                        .and_then(|model| self.bounds.size(&model.parts[..model.own])),
                    _ => target
                        .nodes
                        .iter()
                        .filter_map(|&node| cx.world_box(node))
                        .reduce(Box3::union)
                        .map(|around| around.size()),
                });
                ui.add_space(FOCUS_ROOM);
                // In a narrow panel the bar takes a second row rather than lose a control.
                ui.horizontal_wrapped(|ui| {
                    // What is about the view stands first, so that it stays where it is.
                    section::section_switch(ui, cx, section);
                    look::bar(ui, cx, &self.shared, cut.is_some());
                    ui.separator();
                    section::axis_choice(ui, cx, section, &self.shared);
                    // The numbers of a transform have rows of their own, as many with a model
                    // chosen as without, so that choosing one does not move the picture.
                    let numbered = matches!(tool, Tool::Move | Tool::Turn | Tool::Scale);
                    if numbered && self.copies.is_none() && other.is_none() {
                        ui.end_row();
                    }
                    if let Some(copies) = &mut self.copies {
                        if !how_many(ui, cx, copies) {
                            self.copies = None;
                        }
                    } else if let Some((kept, (_, hint))) = other {
                        let kept = name_of(cx.session(), kept);
                        ui.label(cx.strings().format(hint, &[("model", &kept)]));
                    } else if unchosen {
                        ui.label(cx.strings().text(View3dText::ChooseModel));
                        if numbered {
                            // As high as the rows of numbers that a chosen model fills.
                            number_bar(ui, cx, tool, None, false, &mut self.number);
                            if tool == Tool::Scale {
                                ui.end_row();
                                number_bar(ui, cx, tool, None, false, &mut self.number);
                            }
                        }
                    } else if tool == Tool::Cut {
                        if let Some(view) = &cutting {
                            self.cutter.bar(ui, cx, view);
                        }
                    } else if tool == Tool::DrainHole {
                        self.holes.bar(ui, cx);
                    } else if tool == Tool::Attach {
                        self.attacher.bar(ui, cx);
                    } else if tool == Tool::Paint {
                        // The Support workspace paints supports only.
                        self.painter.bar(ui, cx, &models, tooling.is_none());
                    } else if let Some(tooling) = &tooling {
                        let next = self.support.bar(ui, cx, &models, tooling);
                        let mut shared = lock(&self.shared);
                        shared.add_type = next.type_name;
                        shared.add_shape = next.shape;
                    } else if !matches!(tool, Tool::Move | Tool::Turn | Tool::Scale) {
                        // Nothing is copied or arranged in Preview.
                        if !preview {
                            // The bar draws on a copy, so no lock is held while it does.
                            let mut arrange = lock(&self.shared).arrange;
                            let copy = arrange.show(ui, cx, !models.is_empty());
                            lock(&self.shared).arrange = arrange;
                            if copy {
                                self.copies = Some("1".to_owned());
                            }
                        }
                    } else {
                        let keep = lock(&self.shared).keep_on_plate;
                        let target = target.as_ref().map(|target| (target, size_mm));
                        number_bar(ui, cx, tool, target, keep, &mut self.number);
                    }
                });
                let slides = preview && slice.layers > 0 && slice.layer_mm > 0.0;
                ui.horizontal_top(|ui| {
                    let mut size = ui.available_size();
                    if slides {
                        size.x -= slider::WIDTH + ui.spacing().item_spacing.x;
                    }
                    let content = Content {
                        tool,
                        models: &models,
                        target: target.as_ref(),
                        cut,
                        cutting,
                        drilling: tool == Tool::DrainHole,
                        support: tooling.as_ref(),
                        preview,
                    };
                    // In a scope of its own, so that a bar floating over the picture does not move
                    // what stands beside it.
                    let pictured = ui.scope(|ui| self.view(ui, cx, &content, size));
                    let pictured = pictured.response.rect;
                    // The status bar says what the next click does, and is drawn before the view.
                    let drawing = self.support.drawing_fin();
                    if std::mem::replace(&mut lock(&self.shared).drawing_fin, drawing) != drawing {
                        ui.ctx().request_repaint();
                    }
                    if slides {
                        ui.vertical(|ui| {
                            ui.set_width(slider::WIDTH);
                            self.motion.controls(ui, cx);
                            let shows = lock(&self.shared).show().issues;
                            let shown = (layer, from);
                            let cube = cube::area(pictured).bottom();
                            let ceiling =
                                self.legend.map_or(cube, |legend| legend.bottom().max(cube));
                            if self.slider.show(ui, cx, &slice, shown, shows, ceiling) {
                                self.motion.stop_play();
                            }
                        });
                    }
                });
            });
        });
        // The status bar is drawn before the view, so it takes these in the next frame.
        let told = ViewTold {
            back: self.step_back(cx).is_some(),
            unchosen,
            plane: plane_set,
        };
        if std::mem::replace(&mut lock(&self.shared).told, told) != told {
            ui.ctx().request_repaint();
        }
    }
}
