// SPDX-License-Identifier: GPL-3.0-only
//! The transform gizmo: hit testing, the drawing description and the drag maths.
//!
//! Every handle has a fixed size in points; it is converted to millimetres at the gizmo centre
//! with [Camera::pixel_size_at], so the gizmo keeps its size on screen at any distance. Drag
//! maths: closest points of two lines and ray-plane intersection (Ericson 2005, "Real-Time
//! Collision Detection", 5.1.8 and 5.3.1).

use std::f64::consts::PI;

use glam::{DMat3, DVec2, DVec3};

use super::camera::{Camera, Ray3};

/// Arrow length from the gizmo centre, in points.
const ARROW_LENGTH: f64 = 90.0;
/// Distances within this many points are a tie between two handles.
const HIT_TIE: f64 = 1e-6;
/// Arrow head length along the arrow, in points.
const ARROW_HEAD_LENGTH: f64 = 14.0;
/// Arrow head half width, in points.
const ARROW_HEAD_HALF: f64 = 5.0;
/// Distance of a plane square's near corner from the centre along each of its axes, in points.
const PLANE_OFFSET: f64 = 25.0;
/// Side of a plane square, in points.
const PLANE_SIDE: f64 = 20.0;
/// Ring radius, in points.
const RING_RADIUS: f64 = 80.0;
/// Number of segments a ring is drawn and hit tested with.
const RING_SEGMENTS: usize = 64;
/// Distance of a scale box centre from the gizmo centre along its axis, in points.
const SCALE_BOX_DISTANCE: f64 = 90.0;
/// Half side of a scale box, in points.
const SCALE_BOX_HALF: f64 = 6.0;
/// Half side of the centre box, in points.
const CENTRE_BOX_HALF: f64 = 8.0;
/// Distance from a handle within which the pointer hits it, in points. 12 points makes a band 24
/// points wide, the minimum target size of WCAG 2.2 success criterion 2.5.8 (Target Size
/// (Minimum)).
const HIT_TOLERANCE: f64 = 12.0;
/// Smallest factor of one drag.
const MIN_FACTOR: f64 = 0.01;
/// Largest factor of one drag.
const MAX_FACTOR: f64 = 100.0;
/// Sine (cosine, for a plane) of the angle below which a ray counts as parallel.
const PARALLEL: f64 = 1e-9;
/// Smallest absolute cosine between a pointer ray and a plane square's normal for the square to
/// take a press; a flatter square is seen nearly edge on and its drag would be erratic.
const PLANE_MIN_COSINE: f64 = 0.1;
/// Smallest absolute cosine between the press ray and a ring's normal for the drag to read the
/// angle from the pointer's position in the ring plane; a flatter ring is dragged along its
/// screen tangent.
const RING_PLANE_MIN_COSINE: f64 = 0.25;
/// Number of ring points searched for the one nearest the press when dragging along the tangent.
const RING_SEARCH_POINTS: usize = 720;
/// Distance in points within which a ring point counts as equally near the press; the one nearest
/// the camera wins.
const RING_SEARCH_TIE: f64 = 1.0;
/// Step of the central difference that measures a ring point's screen speed, in radians.
const RING_SPEED_STEP: f64 = 1e-4;
/// Smallest screen speed of a ring point, as a fraction of the ring radius in points per radian;
/// a slower point (the ring seen edge on, at its ends) turns less than the pointer moves.
const RING_MIN_SPEED: f64 = 0.25;

/// An sRGB colour with straight alpha: red, green, blue, alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba(pub [u8; 4]);

/// What the gizmo does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoMode {
    /// Arrows and plane squares that translate.
    Move,
    /// Rings that turn about a gizmo axis.
    Turn,
    /// Boxes that scale along one axis and a centre box that scales all three alike.
    Scale,
}

/// One of the gizmo's three axes: a column of [Gizmo::axes], which is a world axis when the
/// columns are the identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// The first column.
    X,
    /// The second column.
    Y,
    /// The third column.
    Z,
}

impl Axis {
    /// The column of the gizmo's `axes` matrix that the axis names.
    fn index(self) -> usize {
        match self {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        }
    }

    /// The colour of the axis.
    fn colour(self) -> Rgba {
        match self {
            Axis::X => colour(0.90, 0.25, 0.25),
            Axis::Y => colour(0.35, 0.80, 0.30),
            Axis::Z => colour(0.25, 0.45, 0.95),
        }
    }
}

/// A part of the gizmo the pointer can grab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    /// The move arrow along an axis.
    Arrow(Axis),
    /// The move square in the plane normal to the axis.
    Plane(Axis),
    /// The turn ring about an axis.
    Ring(Axis),
    /// The scale box on an axis.
    ScaleBox(Axis),
    /// The centre box that scales all three axes alike.
    ScaleCentre,
}

impl Handle {
    /// The colour of the handle when it is not highlighted.
    fn colour(self) -> Rgba {
        match self {
            Handle::Arrow(a) | Handle::Plane(a) | Handle::Ring(a) | Handle::ScaleBox(a) => {
                a.colour()
            }
            Handle::ScaleCentre => colour(0.85, 0.85, 0.85),
        }
    }
}

impl GizmoMode {
    /// The handles of the mode, in hit priority order: on equal distance the first wins.
    fn handles(self) -> Vec<Handle> {
        let axes = [Axis::X, Axis::Y, Axis::Z];
        match self {
            GizmoMode::Move => axes
                .into_iter()
                .map(Handle::Plane)
                .chain(axes.into_iter().map(Handle::Arrow))
                .collect(),
            GizmoMode::Turn => axes.into_iter().map(Handle::Ring).collect(),
            GizmoMode::Scale => std::iter::once(Handle::ScaleCentre)
                .chain(axes.into_iter().map(Handle::ScaleBox))
                .collect(),
        }
    }
}

/// An opaque colour from channels in 0 to 1.
fn colour(r: f64, g: f64, b: f64) -> Rgba {
    let byte = |v: f64| (v * 255.0).round() as u8;
    Rgba([byte(r), byte(g), byte(b), 255])
}

/// The colour of the highlighted handle.
fn highlight_colour() -> Rgba {
    colour(1.0, 0.85, 0.20)
}

/// The snap steps of a drag and whether each is on. Ctrl held during a drag snaps to the step of
/// the handle's kind whether or not its toggle is on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GizmoSnap {
    /// Whether a move snaps without Ctrl.
    pub move_on: bool,
    /// The move step, in millimetres.
    pub move_step: f64,
    /// Whether a turn snaps without Ctrl.
    pub turn_on: bool,
    /// The turn step, in radians.
    pub turn_step: f64,
    /// Whether a scale snaps without Ctrl.
    pub scale_on: bool,
    /// The scale step, as a ratio: 0.1 is 10 percent.
    pub scale_step: f64,
}

impl Default for GizmoSnap {
    /// Every toggle off; a move step of 1 mm, a turn step of 15 degrees and a scale step of 0.1.
    fn default() -> GizmoSnap {
        GizmoSnap {
            move_on: false,
            move_step: 1.0,
            turn_on: false,
            turn_step: PI / 12.0,
            scale_on: false,
            scale_step: 0.1,
        }
    }
}

/// The gizmo: a mode, the point, in world millimetres, it is drawn at, its axes and its snap
/// settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gizmo {
    /// The active mode.
    pub mode: GizmoMode,
    /// The gizmo centre, in world millimetres.
    pub centre: DVec3,
    /// The gizmo's X, Y and Z as the columns of an orthonormal matrix: the identity for world
    /// axes, a model's rotation matrix for its own axes.
    pub axes: DMat3,
    /// The snap steps.
    pub snap: GizmoSnap,
}

/// A line of the gizmo drawing, in world millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoLine {
    /// Start, in world millimetres.
    pub from: DVec3,
    /// End, in world millimetres.
    pub to: DVec3,
    /// Line colour.
    pub colour: Rgba,
}

/// A filled triangle of the gizmo drawing, in world millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoTriangle {
    /// Corners, in world millimetres.
    pub corners: [DVec3; 3],
    /// Fill colour.
    pub colour: Rgba,
}

/// Everything the gizmo draws: lines and filled triangles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GizmoDrawing {
    /// The lines.
    pub lines: Vec<GizmoLine>,
    /// The filled triangles.
    pub triangles: Vec<GizmoTriangle>,
}

/// The pointer movement of one drag step: from the press point to the current point, in points
/// from the top-left corner of the viewport, and whether Ctrl is held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoPointer {
    /// The press point, in points.
    pub from: DVec2,
    /// The current point, in points.
    pub to: DVec2,
    /// Whether Ctrl is held, which snaps the result to its step.
    pub ctrl: bool,
}

/// What a drag did since it began, after snapping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GizmoChange {
    /// Translate by a vector, in world millimetres.
    Move(DVec3),
    /// Turn through the gizmo centre.
    Turn {
        /// The unit axis, in world coordinates.
        axis: DVec3,
        /// The signed angle about the axis, in radians.
        angle: f64,
    },
    /// Multiply the sizes along the gizmo's X, Y and Z by these factors, each above zero.
    Scale(DVec3),
}

impl Gizmo {
    /// The unit vector of `axis`, a column of `axes`.
    fn dir(&self, axis: Axis) -> DVec3 {
        self.axes.col(axis.index())
    }

    /// The two other axes of `axis`, as unit vectors, in the order Y Z, Z X, X Y.
    fn others(&self, axis: Axis) -> (DVec3, DVec3) {
        let i = axis.index();
        (self.axes.col((i + 1) % 3), self.axes.col((i + 2) % 3))
    }

    /// The handle under the pointer, or `None`. The pointer is in points from the top-left corner
    /// of a viewport of `viewport` points. The nearest handle within 12 points wins; on equal
    /// distance (within 1e-6 points) the order is plane square, arrow, ring. A plane square seen nearly edge on (the cosine
    /// between the pointer ray and its normal below 0.1) is never hit.
    pub fn hit(&self, camera: &Camera, viewport: DVec2, pointer: DVec2) -> Option<Handle> {
        let unit = camera.pixel_size_at(self.centre, viewport);
        let mut best: Option<(f64, Handle)> = None;
        let ray = camera.ray(pointer, viewport);
        for handle in self.mode.handles() {
            if let Handle::Plane(a) = handle
                && self.dir(a).dot(ray.dir).abs() < PLANE_MIN_COSINE
            {
                continue;
            }
            if let Some(distance) = self.screen_distance(handle, unit, camera, viewport, pointer)
                && distance <= HIT_TOLERANCE
                && best.is_none_or(|(nearest, _)| distance < nearest - HIT_TIE)
            {
                best = Some((distance, handle));
            }
        }
        best.map(|(_, handle)| handle)
    }

    /// The distance in points from the pointer to a handle on screen, or `None` when part of the
    /// handle is behind the camera. `unit` is millimetres per point at the gizmo centre.
    fn screen_distance(
        &self,
        handle: Handle,
        unit: f64,
        camera: &Camera,
        viewport: DVec2,
        pointer: DVec2,
    ) -> Option<f64> {
        let project = |p: DVec3| camera.project(p, viewport);
        let c = self.centre;
        match handle {
            Handle::Arrow(a) => {
                let tip = project(c + self.dir(a) * ARROW_LENGTH * unit)?;
                Some(segment_distance(pointer, project(c)?, tip))
            }
            Handle::Plane(a) => {
                let (u, v) = self.others(a);
                let corners = plane_corners(u, v, c, unit);
                let screen = [
                    project(corners[0])?,
                    project(corners[1])?,
                    project(corners[2])?,
                    project(corners[3])?,
                ];
                Some(quad_distance(pointer, &screen))
            }
            Handle::Ring(a) => {
                let (u, v) = self.others(a);
                let ring: Option<Vec<DVec2>> = ring_points(u, v, c, unit)
                    .into_iter()
                    .map(project)
                    .collect();
                let ring = ring?;
                ring.iter()
                    .zip(ring.iter().cycle().skip(1))
                    .map(|(p, q)| segment_distance(pointer, *p, *q))
                    .reduce(f64::min)
            }
            Handle::ScaleBox(a) => {
                let at = project(c + self.dir(a) * SCALE_BOX_DISTANCE * unit)?;
                Some(square_distance(pointer, at, SCALE_BOX_HALF))
            }
            Handle::ScaleCentre => Some(square_distance(pointer, project(c)?, CENTRE_BOX_HALF)),
        }
    }

    /// The lines and triangles of the gizmo for `camera`, with `highlighted` drawn in the
    /// highlight colour. Positions are world millimetres.
    pub fn drawing(
        &self,
        camera: &Camera,
        viewport: DVec2,
        highlighted: Option<Handle>,
    ) -> GizmoDrawing {
        let unit = camera.pixel_size_at(self.centre, viewport);
        let c = self.centre;
        let mut out = GizmoDrawing::default();
        for handle in self.mode.handles() {
            let colour = if highlighted == Some(handle) {
                highlight_colour()
            } else {
                handle.colour()
            };
            match handle {
                Handle::Arrow(a) => {
                    let d = self.dir(a);
                    let tip = c + d * ARROW_LENGTH * unit;
                    out.lines.push(GizmoLine {
                        from: c,
                        to: tip,
                        colour,
                    });
                    let (u, v) = self.others(a);
                    let base = c + d * (ARROW_LENGTH - ARROW_HEAD_LENGTH) * unit;
                    let half = ARROW_HEAD_HALF * unit;
                    let ring = [
                        base + (u + v) * half,
                        base + (v - u) * half,
                        base - (u + v) * half,
                        base + (u - v) * half,
                    ];
                    for i in 0..4 {
                        out.triangles.push(GizmoTriangle {
                            corners: [tip, ring[i], ring[(i + 1) % 4]],
                            colour,
                        });
                    }
                    push_quad(&mut out, ring, colour);
                }
                Handle::Plane(a) => {
                    let (u, v) = self.others(a);
                    push_quad(&mut out, plane_corners(u, v, c, unit), colour);
                }
                Handle::Ring(a) => {
                    let (u, v) = self.others(a);
                    let ring = ring_points(u, v, c, unit);
                    for (p, q) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                        out.lines.push(GizmoLine {
                            from: *p,
                            to: *q,
                            colour,
                        });
                    }
                }
                Handle::ScaleBox(a) => {
                    let at = c + self.dir(a) * SCALE_BOX_DISTANCE * unit;
                    out.lines.push(GizmoLine {
                        from: c,
                        to: at,
                        colour,
                    });
                    push_cube(&mut out, at, SCALE_BOX_HALF * unit, self.axes, colour);
                }
                Handle::ScaleCentre => {
                    push_cube(&mut out, c, CENTRE_BOX_HALF * unit, self.axes, colour);
                }
            }
        }
        out
    }

    /// What a drag of `handle` has done since the press, after snapping. It is computed from the
    /// whole pointer movement, so repeated calls do not accumulate error. A ray parallel to the
    /// plane or line the drag must meet changes nothing.
    pub fn drag(
        &self,
        handle: Handle,
        pointer: GizmoPointer,
        camera: &Camera,
        viewport: DVec2,
    ) -> GizmoChange {
        self.change(handle, pointer, camera, viewport)
            .unwrap_or_else(|| match handle {
                Handle::Arrow(_) | Handle::Plane(_) => GizmoChange::Move(DVec3::ZERO),
                Handle::Ring(a) => GizmoChange::Turn {
                    axis: self.dir(a),
                    angle: 0.0,
                },
                Handle::ScaleBox(_) | Handle::ScaleCentre => GizmoChange::Scale(DVec3::ONE),
            })
    }

    /// The change a drag makes, or `None` when a pointer ray is parallel to what it must meet.
    fn change(
        &self,
        handle: Handle,
        pointer: GizmoPointer,
        camera: &Camera,
        viewport: DVec2,
    ) -> Option<GizmoChange> {
        let c = self.centre;
        let snap = self.snap;
        let ray_from = camera.ray(pointer.from, viewport);
        let ray_to = camera.ray(pointer.to, viewport);
        match handle {
            Handle::Arrow(a) => {
                let d = self.dir(a);
                let t = line_parameter(c, d, &ray_to)? - line_parameter(c, d, &ray_from)?;
                let on = snap.move_on || pointer.ctrl;
                Some(GizmoChange::Move(d * stepped(t, snap.move_step, on)))
            }
            Handle::Plane(a) => {
                let n = self.dir(a);
                let (u, v) = self.others(a);
                let delta = plane_hit(c, n, &ray_to)? - plane_hit(c, n, &ray_from)?;
                let on = snap.move_on || pointer.ctrl;
                Some(GizmoChange::Move(
                    u * stepped(delta.dot(u), snap.move_step, on)
                        + v * stepped(delta.dot(v), snap.move_step, on),
                ))
            }
            Handle::Ring(a) => {
                let n = self.dir(a);
                let angle = if n.dot(ray_from.dir).abs() < RING_PLANE_MIN_COSINE {
                    let unit = camera.pixel_size_at(c, viewport);
                    let (u, v) = self.others(a);
                    ring_tangent_angle(u, v, c, unit, camera, viewport, pointer)?
                } else {
                    let u = plane_hit(c, n, &ray_from)? - c;
                    let v = plane_hit(c, n, &ray_to)? - c;
                    n.dot(u.cross(v)).atan2(u.dot(v))
                };
                let on = snap.turn_on || pointer.ctrl;
                Some(GizmoChange::Turn {
                    axis: n,
                    angle: stepped(angle, snap.turn_step, on),
                })
            }
            Handle::ScaleBox(a) => {
                let d = self.dir(a);
                let from = line_parameter(c, d, &ray_from)?;
                let to = line_parameter(c, d, &ray_to)?;
                let raw = if from.abs() < PARALLEL {
                    1.0
                } else {
                    to / from
                };
                let on = snap.scale_on || pointer.ctrl;
                let mut factors = DVec3::ONE;
                factors[a.index()] = drag_factor(raw, snap.scale_step, on);
                Some(GizmoChange::Scale(factors))
            }
            Handle::ScaleCentre => {
                let at = camera.project(c, viewport)?;
                let from = (pointer.from - at).length();
                let to = (pointer.to - at).length();
                let raw = if from < PARALLEL { 1.0 } else { to / from };
                let on = snap.scale_on || pointer.ctrl;
                let factor = drag_factor(raw, snap.scale_step, on);
                Some(GizmoChange::Scale(DVec3::splat(factor)))
            }
        }
    }
}

/// `value` rounded to the nearest multiple of `step` when `on` is set.
pub(super) fn stepped(value: f64, step: f64, on: bool) -> f64 {
    if on {
        (value / step).round() * step
    } else {
        value
    }
}

/// A drag factor kept within 0.01 to 100 and, when `on`, equal to 1 plus a whole number of
/// `step`s: the change from 1 is rounded to the nearest multiple of `step`, then limited to the
/// whole numbers of steps that keep the factor within 0.01 to 100.
fn drag_factor(raw: f64, step: f64, on: bool) -> f64 {
    let factor = raw.clamp(MIN_FACTOR, MAX_FACTOR);
    if on {
        let fewest = ((MIN_FACTOR - 1.0) / step).ceil();
        let most = ((MAX_FACTOR - 1.0) / step).floor();
        let steps = ((factor - 1.0) / step).round().clamp(fewest, most);
        1.0 + steps * step
    } else {
        factor
    }
}

/// The parameter `s` of the point `origin + s * dir` on the line that is closest to the
/// ray, or `None` when the ray is parallel to the line. `dir` is a unit vector. Source:
/// closest points of two lines (Ericson 2005, 5.1.8).
fn line_parameter(origin: DVec3, dir: DVec3, ray: &Ray3) -> Option<f64> {
    if dir.cross(ray.dir).length() < PARALLEL {
        return None;
    }
    let b = dir.dot(ray.dir);
    let r = origin - ray.origin;
    Some((b * ray.dir.dot(r) - dir.dot(r)) / (1.0 - b * b))
}

/// Where the ray meets the plane through `point` with unit normal `normal`, or `None` when the
/// ray is parallel to it. Source: ray-plane intersection (Ericson 2005, 5.3.1).
fn plane_hit(point: DVec3, normal: DVec3, ray: &Ray3) -> Option<DVec3> {
    let cosine = normal.dot(ray.dir);
    if cosine.abs() < PARALLEL {
        return None;
    }
    Some(ray.at(normal.dot(point - ray.origin) / cosine))
}

/// The angle in radians, positive about the axis, that a pointer movement turns a ring seen
/// nearly edge on. The ring point nearest the press (the one nearest the camera among equals)
/// moves on screen at a speed `s` in points per radian; the angle is the pointer movement
/// projected on `s`, divided by the squared speed. Source: least-squares fit of a one-parameter
/// motion to a displacement (Golub and Van Loan 2013, ch. 5). `unit` is millimetres per point.
fn ring_tangent_angle(
    u: DVec3,
    v: DVec3,
    c: DVec3,
    unit: f64,
    camera: &Camera,
    viewport: DVec2,
    pointer: GizmoPointer,
) -> Option<f64> {
    let radius = RING_RADIUS * unit;
    let at = |angle: f64| c + (u * angle.cos() + v * angle.sin()) * radius;
    let samples: Vec<(f64, DVec2)> = (0..RING_SEARCH_POINTS)
        .filter_map(|i| {
            let angle = 2.0 * PI * i as f64 / RING_SEARCH_POINTS as f64;
            Some((angle, camera.project(at(angle), viewport)?))
        })
        .collect();
    let nearest = samples
        .iter()
        .map(|(_, p)| (*p - pointer.from).length())
        .fold(f64::INFINITY, f64::min);
    let (angle, _) = samples
        .iter()
        .filter(|(_, p)| (*p - pointer.from).length() <= nearest + RING_SEARCH_TIE)
        .min_by(|(a, _), (b, _)| {
            let da = (at(*a) - camera.eye).length_squared();
            let db = (at(*b) - camera.eye).length_squared();
            da.total_cmp(&db)
        })?;
    let ahead = camera.project(at(angle + RING_SPEED_STEP), viewport)?;
    let behind = camera.project(at(angle - RING_SPEED_STEP), viewport)?;
    let speed = (ahead - behind) / (2.0 * RING_SPEED_STEP);
    let floor = RING_MIN_SPEED * RING_RADIUS;
    let divisor = speed.length().max(floor).powi(2);
    Some((pointer.to - pointer.from).dot(speed) / divisor)
}

/// The four corners of the plane square spanned by the unit vectors `u` and `v` around centre
/// `c`, in order around the square. `unit` is millimetres per point.
fn plane_corners(u: DVec3, v: DVec3, c: DVec3, unit: f64) -> [DVec3; 4] {
    let near = PLANE_OFFSET * unit;
    let far = (PLANE_OFFSET + PLANE_SIDE) * unit;
    [
        c + u * near + v * near,
        c + u * far + v * near,
        c + u * far + v * far,
        c + u * near + v * far,
    ]
}

/// The points of the ring in the plane of the unit vectors `u` and `v` around centre `c`;
/// consecutive points, and the last and the first, are the ends of a segment. `unit` is
/// millimetres per point.
fn ring_points(u: DVec3, v: DVec3, c: DVec3, unit: f64) -> Vec<DVec3> {
    (0..RING_SEGMENTS)
        .map(|i| {
            let angle = 2.0 * PI * i as f64 / RING_SEGMENTS as f64;
            c + (u * angle.cos() + v * angle.sin()) * RING_RADIUS * unit
        })
        .collect()
}

/// Adds the two triangles of a quad given in order around its edge.
fn push_quad(out: &mut GizmoDrawing, q: [DVec3; 4], colour: Rgba) {
    out.triangles.push(GizmoTriangle {
        corners: [q[0], q[1], q[2]],
        colour,
    });
    out.triangles.push(GizmoTriangle {
        corners: [q[0], q[2], q[3]],
        colour,
    });
}

/// Adds the twelve triangles of a cube of half side `half` around `at` whose edges run along the
/// columns of `axes`.
fn push_cube(out: &mut GizmoDrawing, at: DVec3, half: f64, axes: DMat3, colour: Rgba) {
    let corner = |i: usize| {
        at + axes
            * DVec3::new(
                if i & 1 == 0 { -half } else { half },
                if i & 2 == 0 { -half } else { half },
                if i & 4 == 0 { -half } else { half },
            )
    };
    for face in [
        [0, 1, 3, 2],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 3, 7, 5],
    ] {
        push_quad(out, face.map(corner), colour);
    }
}

/// The distance from `p` to the segment from `a` to `b`.
fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let length_squared = ab.length_squared();
    let t = if length_squared == 0.0 {
        0.0
    } else {
        ((p - a).dot(ab) / length_squared).clamp(0.0, 1.0)
    };
    (p - (a + ab * t)).length()
}

/// The distance from `p` to a convex quad given in order around its edge; 0 inside. A quad seen edge on has no inside.
fn quad_distance(p: DVec2, q: &[DVec2; 4]) -> f64 {
    let sides: Vec<f64> = (0..4)
        .map(|i| (q[(i + 1) % 4] - q[i]).perp_dot(p - q[i]))
        .collect();
    if sides.iter().all(|s| *s > 0.0) || sides.iter().all(|s| *s < 0.0) {
        return 0.0;
    }
    (0..4)
        .map(|i| segment_distance(p, q[i], q[(i + 1) % 4]))
        .fold(f64::INFINITY, f64::min)
}

/// The distance from `p` to the axis-aligned square of half side `half` around `at`; 0 inside.
fn square_distance(p: DVec2, at: DVec2, half: f64) -> f64 {
    let outside = ((p - at).abs() - DVec2::splat(half)).max(DVec2::ZERO);
    outside.length()
}

#[cfg(test)]
mod tests;
