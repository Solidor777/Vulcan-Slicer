// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! The issues of the plate in the 3D view: the findings drawn on the models, the box round the
//! chosen issue with its bar, the click that chooses one and the ticks of the layer slider.

use std::collections::BTreeMap;
use std::sync::Arc;

use eframe::egui::{self, Pos2, Rect, Ui, Vec2};
use glam::DVec3;
use vulcan_cmd::slice::{SliceInfo, SliceState};
use vulcan_cmd::{Issue, IssueKind, LayerHeights, ListRow};
use vulcan_geom::Box3;
use vulcan_geom::surface::SurfaceCache;
use vulcan_graph::ObjectId;
use vulcan_render::{GizmoLine, ItemKind, Rgba};
use vulcan_task::{Queue, Task, TaskEnd};

use super::bars::View3dText;
use super::cube;
use super::holes::{Target, cast};
use super::picture::{Extra, Hit};
use super::supports::Sight;
use crate::lists::issues::{close_button, issue_buttons, kind_name, size_text, step_arrow};
use crate::strings::define_texts;
use crate::theme;
use crate::{PanelContext, units};

#[cfg(test)]
mod tests;

/// The share of its width and depth by which the box of the chosen issue stands off it.
const WIDEN: f64 = 0.08;
/// The least the box stands off the issue at the sides, and above and below, millimetres.
const SIDE_MM: f64 = 0.4;
const UP_MM: f64 = 0.2;
/// How far the bar keeps from the box, in points.
const GAP: f32 = 8.0;
/// How far the pointer may be from a tick and still be on it, in points.
const TICK_REACH: f32 = 2.0;
/// A point this far past a side of the build volume is in the tinted part, millimetres.
const PAST_MM: f64 = 1e-3;

define_texts! {
    enum TickText {
        /// Placeholders: `height`, `layer`, `share`.
        Layer => "view3d.tick" = "{height} mm, layer {layer}, {share} %",
        /// Placeholders: `hours`, `minutes`.
        Time => "view3d.tick_time" = "{hours} h {minutes} min to here",
        /// Placeholders: `hours`, `minutes`.
        LeastTime => "view3d.tick_least_time" = "At least {hours} h {minutes} min to here",
        /// Placeholders: `height`, `share`.
        Knob => "view3d.knob_place" = "{height} mm\n{share} %",
        /// Placeholders: `hours`, `minutes`.
        KnobTime => "view3d.knob_time" = "{hours} h {minutes} min",
        /// Placeholders: `hours`, `minutes`.
        KnobLeastTime => "view3d.knob_least_time" = "{hours} h {minutes} min+",
    }
}

/// The issues of the list as it is shown, from the top, the folded ones among them: those the
/// view marks.
pub(super) fn shown_issues(cx: &PanelContext<'_>) -> Vec<Issue> {
    let rows = cx.list_rows().into_iter();
    rows.flat_map(|row| match row {
        ListRow::Problem(_) => Vec::new(),
        ListRow::Issue(issue) => vec![issue],
        ListRow::Small(issues) => issues,
    })
    .collect()
}

/// The findings of `rows`, each as a mesh in the colour of its kind. An
/// issue without a shape, such as a model above the printer's height, has none: the view tints
/// what lies outside the build volume.
pub(super) fn issue_items(ctx: &egui::Context, rows: &[Issue]) -> Vec<Extra> {
    let rows = rows.iter();
    rows.filter_map(|issue| {
        let shape = issue.shape.as_ref()?;
        Some(Extra {
            mesh: Arc::clone(&shape.mesh),
            placement: shape.to_world,
            colour: theme::mesh_colour(ctx, theme::issue_role(issue.kind)),
            kind: ItemKind::Finding,
        })
    })
    .collect()
}

/// The box drawn round the chosen `issue`, of a print with layers of `layer_mm` millimetres:
/// the issue's own box, wider by a share of its size and at least `SIDE_MM` at each side, and
/// taller by half a layer and at least `UP_MM` above and below.
pub(super) fn chosen_box(issue: &Issue, layer_mm: f64) -> Box3 {
    let size = issue.around.size();
    let side = |along: f64| (along * WIDEN).max(SIDE_MM);
    let pad = DVec3::new(side(size.x), side(size.y), (layer_mm / 2.0).max(UP_MM));
    Box3 {
        min: issue.around.min - pad,
        max: issue.around.max + pad,
    }
}

/// The twelve edges of `bounds` in `colour`, as lines drawn over everything.
pub(super) fn box_lines(bounds: Box3, colour: Rgba) -> impl Iterator<Item = GizmoLine> {
    let corners = bounds.corners();
    // An edge joins two corners that differ along one axis.
    (0..8).flat_map(move |from: usize| {
        let along = [1, 2, 4].into_iter().filter(move |bit| from & bit == 0);
        along.map(move |bit| GizmoLine {
            from: corners[from],
            to: corners[from | bit],
            colour,
        })
    })
}

/// The share of its size that each line of the cross reaches from the middle of a box.
const CROSS_SHARE: f64 = 0.35;

/// A box with a cross in it round each suction cup and resin trap of `rows` but the chosen one,
/// in the colour of its kind, for a print with layers of `layer_mm` millimetres. The outlines
/// are those of UVtools (`LayerModel3DView`).
pub(super) fn hollow_lines<'a>(
    ctx: &'a egui::Context,
    rows: &'a [Issue],
    chosen: Option<&'a str>,
    layer_mm: f64,
) -> impl Iterator<Item = GizmoLine> + 'a {
    let hollows = rows
        .iter()
        .filter(move |issue| matches!(issue.kind, IssueKind::Cup | IssueKind::Trap))
        .filter(move |issue| chosen != Some(issue.key.as_str()));
    hollows.flat_map(move |issue| {
        let colour = theme::line_colour(ctx, theme::issue_role(issue.kind));
        let bounds = chosen_box(issue, layer_mm);
        let (middle, size) = (bounds.centre(), bounds.size());
        let cross = [DVec3::X, DVec3::Y, DVec3::Z].map(|axis| {
            let arm = axis * size * CROSS_SHARE;
            GizmoLine {
                from: middle - arm,
                to: middle + arm,
                colour,
            }
        });
        box_lines(bounds, colour).chain(cross)
    })
}

/// The order in which one tick stands for several kinds, the strongest first.
fn strength(kind: IssueKind) -> u8 {
    match kind {
        IssueKind::Island => 0,
        IssueKind::Cup => 1,
        IssueKind::Trap => 2,
        IssueKind::Overhang => 3,
        IssueKind::Bounds => 4,
        IssueKind::Height => 5,
        IssueKind::Empty => 6,
    }
}

/// For each point of a track `height_pt` points high over `layers` layers, counted from the
/// bottom, that has an issue on a layer: the strongest kind there and its layer.
fn marks(
    rows: &[Issue],
    heights: LayerHeights,
    layers: u32,
    height_pt: f32,
) -> BTreeMap<u32, (IssueKind, u32)> {
    let mut marks: BTreeMap<u32, (IssueKind, u32)> = BTreeMap::new();
    for issue in rows {
        let Some(layer) = issue.layer else {
            continue;
        };
        let layer = heights.shown(layer).min(layers - 1);
        let point = (f64::from(layer) * f64::from(height_pt) / f64::from(layers)) as u32;
        let mark = marks.entry(point).or_insert((issue.kind, layer));
        if (strength(issue.kind), layer) < (strength(mark.0), mark.1) {
            *mark = (issue.kind, layer);
        }
    }
    marks
}

/// The ticks of a layer slider whose track is `height_pt` points high over `layers` layers: how
/// high above the bottom of the track each stands, in points, and the kind it shows.
pub(super) fn ticks(
    rows: &[Issue],
    heights: LayerHeights,
    layers: u32,
    height_pt: f32,
) -> Vec<(f32, IssueKind)> {
    let marks = marks(rows, heights, layers, height_pt).into_iter();
    marks
        .map(|(point, (kind, _))| (point as f32, kind))
        .collect()
}

/// The layer of the tick nearest to `at_pt` points above the bottom of the track, when the
/// pointer is on one.
pub(super) fn tick_layer(
    rows: &[Issue],
    heights: LayerHeights,
    layers: u32,
    height_pt: f32,
    at_pt: f32,
) -> Option<u32> {
    let away = |point: u32| (point as f32 + 0.5 - at_pt).abs();
    marks(rows, heights, layers, height_pt)
        .into_iter()
        .filter(|&(point, _)| away(point) <= TICK_REACH)
        .min_by(|a, b| away(a.0).total_cmp(&away(b.0)))
        .map(|(_, (_, layer))| layer)
}

/// How high above the plate the top of `layer` of `slice` is, millimetres, and how far up the print
/// that is, percent, as they are told.
fn height_and_share(slice: &SliceInfo, layer: u32) -> (String, String) {
    let count = f64::from(layer + 1);
    let height = units::number(count * slice.layer_mm);
    let share = format!("{:.0}", count * 100.0 / f64::from(slice.layers));
    (height, share)
}

/// The hours and minutes the print of `slice` takes up to and with `layer`, and whether that
/// is a lower bound, where the printer's own moves are left out. None for a layer that is not
/// sliced.
fn time_to(slice: &SliceInfo, layer: u32) -> Option<(String, String, bool)> {
    let time_s = slice.parts(layer)[0].time_s;
    let seconds = time_s.filter(|_| (layer as usize) < slice.figures.len())?;
    let total = (seconds / 60.0).round() as u64;
    let numbers = slice.numbers.as_ref();
    Some((
        (total / 60).to_string(),
        (total % 60).to_string(),
        numbers.is_some_and(|numbers| numbers.at_least),
    ))
}

/// What a tick at `layer` of `slice` says on hover: the height and the layer, how far up the
/// print that is and, once the plate is sliced, how long the print takes to get there.
pub(super) fn tick_text(cx: &PanelContext<'_>, slice: &SliceInfo, layer: u32) -> String {
    let strings = cx.strings();
    let (height, share) = height_and_share(slice, layer);
    let args = [
        ("height", height.as_str()),
        ("layer", &(layer + 1).to_string()),
        ("share", &share),
    ];
    let mut text = strings.format(TickText::Layer, &args);
    if let Some((hours, minutes, at_least)) = time_to(slice, layer) {
        let key = if at_least {
            TickText::LeastTime
        } else {
            TickText::Time
        };
        let time = strings.format(key, &[("hours", &hours), ("minutes", &minutes)]);
        text = format!("{text}\n{time}");
    }
    text
}

/// What stands beside the knob of the layer shown: the height, the share of the print and, once
/// the plate is sliced, the time up to there.
pub(super) fn knob_text(cx: &PanelContext<'_>, slice: &SliceInfo, layer: u32) -> String {
    let strings = cx.strings();
    let (height, share) = height_and_share(slice, layer);
    let args = [("height", height.as_str()), ("share", &share)];
    let mut text = strings.format(TickText::Knob, &args);
    if let Some((hours, minutes, at_least)) = time_to(slice, layer) {
        let key = if at_least {
            TickText::KnobLeastTime
        } else {
            TickText::KnobTime
        };
        let mut time = strings.format(key, &[("hours", &hours), ("minutes", &minutes)]);
        if slice.state != SliceState::Ready {
            time = strings.format(View3dText::OldValue, &[("value", &time)]);
        }
        text = format!("{text}\n{time}");
    }
    text
}

/// The issue among `rows` that says why `point` of `model` is tinted: outside the build volume of
/// the size `plate`.
pub(super) fn past_the_line(
    rows: &[Issue],
    model: ObjectId,
    point: DVec3,
    plate: DVec3,
) -> Option<&Issue> {
    let beside = point.truncate().cmplt(glam::DVec2::splat(-PAST_MM)).any()
        || point.truncate().cmpgt(plate.truncate() + PAST_MM).any();
    let kind = if point.z > plate.z + PAST_MM {
        IssueKind::Height
    } else if beside {
        IssueKind::Bounds
    } else {
        return None;
    };
    rows.iter()
        .find(|issue| issue.kind == kind && issue.model == Some(model))
}

/// The part of the picture `view` that the bar of an issue may take: all of it, or what is under
/// its top `taken` points, where the bar of a tool is.
fn free_of(view: Rect, taken: f32) -> Rect {
    view.with_min_y((view.top() + taken).min(view.bottom()))
}

/// Where the bar of the size `size` stands in the view `view`, off every one of `keep_off`: under
/// the box on the screen, else above it or beside it; then the same places of what it keeps off;
/// then the bottom or a corner of the view. It stays inside the view, and lies over the box only
/// where no place is off it.
fn bar_place(view: Rect, around: Option<Rect>, keep_off: &[Rect], size: Vec2) -> Pos2 {
    let last = (view.max - size).max(view.min);
    let inside = |at: Pos2| at.clamp(view.min, last);
    let bottom = inside(egui::pos2(view.center().x - size.x / 2.0, last.y - GAP));
    let beside = |of: Rect| {
        let middle = of.center() - size / 2.0;
        [
            egui::pos2(middle.x, of.bottom() + GAP),
            egui::pos2(middle.x, of.top() - GAP - size.y),
            egui::pos2(of.right() + GAP, middle.y),
            egui::pos2(of.left() - GAP - size.x, middle.y),
        ]
    };
    let places: Vec<Pos2> = around
        .iter()
        .chain(keep_off)
        .flat_map(|&of| beside(of))
        .chain([bottom, egui::pos2(view.left(), last.y), last, view.min])
        .map(inside)
        .collect();
    let off = |at: Pos2, of: &Rect| !Rect::from_min_size(at, size).intersects(*of);
    let clear = |at: &&Pos2| keep_off.iter().all(|of| off(**at, of));
    places
        .iter()
        .filter(clear)
        .find(|&&at| around.is_none_or(|around| off(at, &around)))
        .or_else(|| places.iter().find(clear))
        .copied()
        .unwrap_or(bottom)
}

/// The box on the screen round the corners of `bounds`; none when a corner is behind the camera.
fn on_screen(sight: &Sight, bounds: Box3) -> Option<Rect> {
    let mut around = Rect::NOTHING;
    for corner in bounds.corners() {
        let at = sight.camera.project(corner, sight.viewport())?;
        around.extend_with(sight.rect.min + egui::vec2(at.x as f32, at.y as f32));
    }
    Some(around)
}

/// The issue a ray meets and how far along the ray that is, millimetres.
type Met = Option<(String, f64)>;

/// What the view keeps for the issues it shows.
#[derive(Default)]
pub(super) struct IssueMarks {
    surfaces: Arc<SurfaceCache>,
    /// The place of a click and what its ray meets, being worked out.
    casting: Option<(Pos2, Task<Met>)>,
    /// What the ray of the newest click met, until the click acts.
    met: Met,
    /// The size of the bar as it was drawn last, in points.
    bar: Vec2,
}

impl IssueMarks {
    /// Casts the ray of a click at `pos` on the findings of `rows`; `false` when they have none
    /// to meet.
    pub(super) fn click(
        &mut self,
        cx: &PanelContext<'_>,
        sight: Sight,
        pos: Pos2,
        rows: &[Issue],
    ) -> bool {
        self.met = None;
        let targets: Vec<(String, Target)> = rows
            .iter()
            .filter_map(|issue| {
                let shape = issue.shape.as_ref()?;
                let target = Target {
                    model: issue.model?,
                    mesh: Arc::clone(&shape.mesh),
                    placement: shape.to_world,
                };
                Some((issue.key.clone(), target))
            })
            .collect();
        if targets.is_empty() {
            return false;
        }
        let ray = sight.camera.ray(sight.point(pos), sight.viewport());
        let surfaces = Arc::clone(&self.surfaces);
        let cut = sight.cut;
        let task = cx
            .pool()
            .submit(Queue::Interface, "view.issue_cast", move |task| {
                let met = targets.iter().filter_map(|(key, target)| {
                    let target = std::slice::from_ref(target);
                    let met = cast(target, (ray.origin, ray.dir), cut, &surfaces, task)?;
                    Some((key, (met.at - ray.origin).dot(ray.dir.normalize())))
                });
                met.min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(key, away)| (key.clone(), away))
            });
        self.casting = Some((pos, task));
        true
    }

    /// The place of a click whose ray is cast; `under` then says what the click chooses.
    pub(super) fn answer(&mut self) -> Option<Pos2> {
        let (pos, task) = self.casting.as_mut()?;
        let pos = *pos;
        self.met = match task.try_take()? {
            TaskEnd::Done(met) => met,
            TaskEnd::Panicked(error) => {
                tracing::error!(%error, "casting a ray at the issues failed");
                None
            }
            TaskEnd::Cancelled => None,
        };
        self.casting = None;
        Some(pos)
    }

    /// The key of the issue that a click chooses, `hit` being what the picture shows under the
    /// pointer: the finding its ray met, also behind a model, since its mark shows through it, else
    /// the issue that says why the place is tinted. A support under the pointer goes first.
    pub(super) fn under(
        &mut self,
        hit: Option<&Hit>,
        rows: &[Issue],
        plate: DVec3,
    ) -> Option<String> {
        if hit.is_some_and(|hit| hit.support) {
            return None;
        }
        if let Some((key, _)) = self.met.take() {
            return Some(key);
        }
        let hit = hit?;
        past_the_line(rows, hit.model?, hit.point, plate).map(|issue| issue.key.clone())
    }

    /// Whether a click waits for its ray.
    pub(super) fn waits(&self) -> bool {
        self.casting.is_some()
    }

    /// The bar of the chosen `issue`, whose box is `bounds`: its name and size, the buttons that
    /// mend it, the arrows to the issues before and after it and the button that closes it. It
    /// keeps off the top `taken` points of the view, the view cube and what lies `over` the
    /// picture: the handles of a tool and the legend of the colours.
    pub(super) fn bar(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        sight: Sight,
        issue: &Issue,
        bounds: Box3,
        (taken, over): (f32, [Option<Rect>; 2]),
    ) {
        let view = free_of(sight.rect, taken);
        let keep_off: Vec<Rect> = std::iter::once(cube::area(sight.rect))
            .chain(over.into_iter().flatten())
            .collect();
        let at = bar_place(view, on_screen(&sight, bounds), &keep_off, self.bar);
        // The bar takes the clicks on it, which would else reach the model behind it.
        let builder = egui::UiBuilder::new()
            .max_rect(Rect::from_min_max(at, sight.rect.max.max(at)))
            .layout(egui::Layout::top_down(egui::Align::Min))
            .sense(egui::Sense::click_and_drag());
        let drawn = ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(sight.rect);
            let frame = egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let kind = cx.strings().text(kind_name(issue.kind));
                    ui.strong(kind);
                    ui.label(size_text(&issue.size));
                    issue_buttons(ui, cx, issue, kind);
                    step_arrow(ui, cx, false, true);
                    step_arrow(ui, cx, true, true);
                    close_button(ui, cx);
                });
            });
            frame.response.rect.size()
        });
        if drawn.inner != self.bar {
            self.bar = drawn.inner;
            ui.ctx().request_repaint();
        }
    }
}
