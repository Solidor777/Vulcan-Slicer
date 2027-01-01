// SPDX-License-Identifier: AGPL-3.0-only
//! The layer picture: the pixels the printer lights at the layer looked at, with zoom and pan,
//! the issues and repairs marked on them and the comparison with other layers.

use std::sync::Arc;
use std::time::Duration;

use egui::{Color32, CursorIcon, Key, Modifiers, Pos2, Rect, Sense, Stroke, Vec2};
use vulcan_cmd::plate::machine;
use vulcan_cmd::slice::{
    LayerRuns, SeenLayer, SliceInfo, TimesWay, darker_parts, seen_greys as read,
};
use vulcan_cmd::{
    IssueKind, IssueList, LayerFilter, LayerHeights, LayerView, ParamValues, Registrar,
    RegistryError,
};
use vulcan_graph::{Value, built_in_name as name};
use vulcan_profile::MachineValues;
use vulcan_task::{Queue, Task, TaskEnd};

use self::compare::{Compare, With};
use self::marks::Marks;
use self::measure::Measure;
use self::outlines::Traced;
use super::lit_seconds;
use super::summary::{TimeLeft, grouped, state_line};
use crate::graph::name_of;
use crate::lists::issues::kind_colour;
use crate::panel_context::follow_focus;
use crate::properties::slice_step;
use crate::shell_mod::command_id;
use crate::strings::define_texts;
use crate::theme::{self, Role};
use crate::view3d::Shot;
use crate::{PanelContext, PanelView, units};

mod compare;
mod filters;
mod marks;
mod measure;
mod outlines;
mod rulers;

pub(crate) use self::measure::tag as measure_tag;

/// Registers the commands of the layer picture.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    compare::register(registrar)?;
    outlines::register(registrar)?;
    filters::register(registrar)?;
    measure::register(registrar)
}

define_texts! {
    enum LayerText {
        CopyPicture => "preview.copy_layer_picture" = "Copy picture",
        CopyPictureHelp => "preview.copy_layer_picture_help"
            = "Puts this picture on the clipboard, ready to paste.",
        /// Placeholders: `number`, `count`.
        Heading => "preview.layer_of" = "Layer {number} of {count}",
        /// Placeholders: `height`, `area`, `width`, `depth`, `zoom`.
        Measures => "preview.measures"
            = "Z {height} mm   {area} mm²   {width} × {depth} mm   {zoom} %",
        MeasuresHelp => "preview.measures_help"
            = "How high above the plate this layer ends, the area that hardens, the width and depth of what hardens, and how large the picture is drawn: at 100 % one printer pixel is one dot on your screen.",
        /// Placeholders: `x`, `y`, `grey`.
        Place => "preview.place" = "X {x}  Y {y} mm   grey {grey}",
        Fit => "preview.fit" = "Fit",
        FitHelp => "preview.fit_help" = "Shows the whole layer.",
        /// Placeholders: `seconds`.
        ExposureFirst => "preview.exposure_first" = "{seconds} s everything",
        /// Placeholders: `line`, `seconds`, `parts`.
        ExposureThen => "preview.exposure_then" = "{line}, then {parts} to {seconds} s",
        /// Placeholders: `line`, `seconds`, `parts`.
        ExposureDarker => "preview.exposure_darker" = "{line}, {parts} darker for {seconds} s",
        Supports => "preview.exposure_supports" = "supports",
        /// Placeholders: `count`.
        Models => "preview.exposure_models" = "{count} models",
        /// Placeholders: `models`.
        SupportsAnd => "preview.exposure_supports_and" = "supports and {models}",
        ExposureHelp => "preview.exposure_help"
            = "The layer is lit more than once. Tinted parts get more light.",
        ExposureGreyHelp => "preview.exposure_grey_help"
            = "The layer is lit once. Parts that need less time are drawn darker; tinted parts get more light.",
        Actual => "preview.actual" = "1:1",
        ActualHelp => "preview.actual_help" = "Shows each printer pixel as one dot on your screen.",
        Picture => "preview.picture" = "Layer picture",
        SplitLine => "preview.split_line" = "Split line",
        SplitLineHelp => "preview.split_line_help" = "Drag to move the split.",
    }
}

/// The most screen pixels one printer pixel is shown across.
const MAX_ZOOM: f64 = 64.0;
/// The zoom from which the pixel grid is drawn, screen pixels per printer pixel.
const GRID_ZOOM: f64 = 4.0;
/// How fast the wheel zooms: the natural logarithm of the factor per point scrolled.
const WHEEL_ZOOM: f32 = 0.004;
/// The zoom factor of one press of + or -.
const KEY_ZOOM: f64 = 1.25;
/// How far one press of an arrow key pans, points.
const KEY_PAN: f32 = 40.0;
/// The least height of the picture, points.
const LEAST_HEIGHT: f32 = 80.0;
/// What an old layer is multiplied with, a grey.
const OLD_TINT: u8 = 110;
/// How long the picture of another layer than the one asked for stays bright, seconds. While the
/// slider moves and pictures keep up, each is replaced sooner, so nothing flickers.
const DIM_AFTER_S: f64 = 0.25;
/// How wide the split line is grabbed, points.
const SPLIT_GRAB: f32 = 9.0;
/// The room left round the issue the picture moves to, as a share of the issue.
const ISSUE_ROOM: f64 = 0.25;

/// The part of a layer that fills the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Part {
    /// Where the picture's first dot starts, printer pixels from the layer's first.
    from: [f64; 2],
    /// Screen pixels per printer pixel across.
    zoom: f64,
    /// How much longer than wide one printer pixel is.
    tall: f64,
    /// The picture's size, screen pixels.
    size: [u32; 2],
    /// Whether the machine's screen is mirrored, which the picture turns back.
    mirrored: bool,
    /// How the picture is turned on the screen.
    turn: Turn,
}

/// How the picture is turned and flipped against the layer. It changes the view only.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Turn {
    /// A quarter clockwise.
    turned: bool,
    /// Left to right, after the turn.
    flipped: bool,
}

impl Turn {
    fn of(view: LayerView) -> Turn {
        Turn {
            turned: view.turned,
            flipped: view.flipped,
        }
    }

    /// A step along the layer as a step on the screen.
    fn screen(self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [x, y] = if self.turned { [-y, x] } else { [x, y] };
        [if self.flipped { -x } else { x }, y]
    }

    /// A step on the screen as a step along the layer.
    fn layer(self, [x, y]: [f64; 2]) -> [f64; 2] {
        let x = if self.flipped { -x } else { x };
        if self.turned { [y, -x] } else { [x, y] }
    }

    /// Width and height on the screen as along the layer, and the other way round.
    fn sides<T>(self, [width, height]: [T; 2]) -> [T; 2] {
        if self.turned {
            [height, width]
        } else {
            [width, height]
        }
    }

    /// The dots of a picture of `size` along the layer, row by row, as the screen shows them,
    /// with its size there.
    fn image(self, dots: Vec<Color32>, size: [u32; 2]) -> (Vec<Color32>, [u32; 2]) {
        if self == Turn::default() {
            return (dots, size);
        }
        let shown = self.sides(size);
        let turned = (0..shown[1])
            .flat_map(|row| (0..shown[0]).map(move |column| [column, row]))
            .map(|at| {
                let off =
                    [0, 1].map(|axis| f64::from(at[axis]) + 0.5 - f64::from(shown[axis]) / 2.0);
                let off = self.layer(off);
                let [column, row] =
                    [0, 1].map(|axis| (off[axis] + f64::from(size[axis]) / 2.0) as usize);
                dots[row * size[0] as usize + column]
            })
            .collect();
        (turned, shown)
    }
}

/// Where the places of a layer stand on the screen.
#[derive(Debug, Clone, Copy)]
struct Frame {
    part: Part,
    /// The picture on the screen, points.
    rect: Rect,
    /// Screen pixels per point.
    ppp: f64,
}

impl Frame {
    /// Where `place`, in pixels of the layer as the plate is seen from above, is on the screen.
    fn at(self, place: [f64; 2]) -> Pos2 {
        let scale = scales(self.part.zoom, self.part.tall);
        let off = [0, 1].map(|axis| {
            (place[axis] - self.part.from[axis]) * scale[axis]
                - f64::from(self.part.size[axis]) / 2.0
        });
        let [x, y] = self
            .part
            .turn
            .screen(off)
            .map(|off| (off / self.ppp) as f32);
        self.rect.min + self.half() + egui::vec2(x, y)
    }

    /// The place of the layer under the screen point `at`.
    fn place(self, at: Pos2) -> [f64; 2] {
        let off = at - (self.rect.min + self.half());
        let off = self
            .part
            .turn
            .layer([off.x, off.y].map(|off| f64::from(off) * self.ppp));
        let scale = scales(self.part.zoom, self.part.tall);
        [0, 1].map(|axis| {
            self.part.from[axis] + (off[axis] + f64::from(self.part.size[axis]) / 2.0) / scale[axis]
        })
    }

    /// From the picture's corner to the middle of its dots, points.
    fn half(self) -> Vec2 {
        let [x, y] = self
            .part
            .turn
            .sides(self.part.size)
            .map(|side| (f64::from(side) / 2.0 / self.ppp) as f32);
        egui::vec2(x, y)
    }
}

/// Screen pixels per printer pixel across and down, at the zoom `zoom` across, for pixels `tall`
/// times as long as wide.
fn scales(zoom: f64, tall: f64) -> [f64; 2] {
    [zoom, zoom * tall]
}

/// The grey bytes of `part` of a layer, row by row, as the plate is seen from above.
fn greys(runs: &LayerRuns, part: Part) -> Vec<u8> {
    let step = scales(part.zoom, part.tall).map(f64::recip);
    read(runs, part.mirrored, part.from, step, part.size)
}

/// The colours a theme gives the dots of the layer picture. Uncured stays black and cured
/// white under every theme.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Inks {
    /// What only a layer below cures, what only one above does and what all of them do.
    below: Color32,
    above: Color32,
    shared: Color32,
    /// The pixels the fixes removed and added.
    removed: Color32,
    added: Color32,
    /// The tint of the pixels lit more than once.
    longer: Color32,
    /// The mark of each kind of issue, in the order of [`IssueKind::ALL`].
    issues: [Color32; IssueKind::ALL.len()],
}

impl Inks {
    /// The colours of the theme whose colour of a role `colour` gives.
    fn new(colour: impl Fn(Role) -> Color32) -> Inks {
        Inks {
            below: colour(Role::Below),
            above: colour(Role::Above),
            shared: colour(Role::Shared),
            removed: colour(Role::Removed),
            added: colour(Role::Added),
            longer: colour(Role::Longer),
            issues: IssueKind::ALL.map(|kind| colour(theme::issue_role(kind))),
        }
    }

    /// The mark of an issue of the kind `kind`.
    fn issue(&self, kind: IssueKind) -> Color32 {
        self.issues[kind as usize]
    }
}

/// All that a picture of a layer is made from.
#[derive(Clone)]
struct Scene {
    seen: Arc<SeenLayer>,
    /// The layers compared with that are drawn, each with its offset from `seen`.
    near: Vec<(i32, Arc<SeenLayer>)>,
    compare: Compare,
    /// The first dot column right of the split line.
    split: u32,
    /// How many layers the plate has.
    layers: u32,
    issues: Arc<IssueList>,
    /// The key of the chosen issue.
    chosen: Option<String>,
    pixel_mm: [f64; 2],
    heights: LayerHeights,
    part: Part,
    /// Which outlines are drawn.
    outlines: [bool; 8],
    filter: LayerFilter,
    /// Whether the map is drawn.
    map: bool,
    inks: Inks,
}

impl Scene {
    fn marks(&self) -> Marks<'_> {
        Marks {
            issues: &self.issues,
            chosen: self.chosen.as_deref(),
            pixel_mm: self.pixel_mm,
            heights: self.heights,
        }
    }

    /// Whether this gives the same picture as `other`.
    fn same(&self, other: &Scene) -> bool {
        Arc::ptr_eq(&self.seen, &other.seen)
            && self.near.len() == other.near.len()
            && self
                .near
                .iter()
                .zip(&other.near)
                .all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(&a.1, &b.1))
            && self.compare == other.compare
            && self.split == other.split
            && self.layers == other.layers
            && Arc::ptr_eq(&self.issues, &other.issues)
            && self.chosen == other.chosen
            && self.pixel_mm == other.pixel_mm
            && self.heights == other.heights
            && self.part == other.part
            && self.outlines == other.outlines
            && self.filter == other.filter
            && self.map == other.map
            && self.inks == other.inks
    }

    /// The greys shown for `seen`, whose own are `grey`.
    fn shown(&self, seen: &SeenLayer, grey: &[u8]) -> Vec<Color32> {
        let filtered = (self.filter != LayerFilter::None)
            .then(|| filters::filtered(seen, self.part, self.filter, self.pixel_mm));
        let shown = filtered.as_deref().unwrap_or(grey);
        let mut dots: Vec<Color32> = shown.iter().map(|&grey| Color32::from_gray(grey)).collect();
        marks::later(&mut dots, seen, self.part, &self.inks);
        dots
    }

    /// The colours of the dots, row by row as the screen shows them: the greys of the layer, then
    /// the comparison, then what the fixes changed, then the issues. Right of a split line, the
    /// other layer of the split.
    fn colours(&self) -> Vec<Color32> {
        let grey = greys(&self.seen.runs, self.part);
        let mut dots = self.shown(&self.seen, &grey);
        let others: Vec<(i32, Vec<u8>)> = self
            .near
            .iter()
            .filter(|_| self.compare.with != With::Split)
            .map(|(offset, layer)| (*offset, greys(&layer.runs, self.part)))
            .collect();
        self.compare.colour(&mut dots, &grey, &others, &self.inks);
        marks::repairs(&mut dots, &self.seen, self.part, &self.inks);
        self.marks()
            .colour(&mut dots, &grey, &self.seen, self.part, &self.inks);
        let (mut dots, size) = self.part.turn.image(dots, self.part.size);
        if self.compare.with != With::Split {
            return dots;
        }
        let width = size[0] as usize;
        let split = (self.split as usize).min(width);
        let other = self.near.first().map(|(_, layer)| {
            let grey = greys(&layer.runs, self.part);
            let mut dots = self.shown(layer, &grey);
            marks::repairs(&mut dots, layer, self.part, &self.inks);
            self.marks()
                .colour(&mut dots, &grey, layer, self.part, &self.inks);
            self.part.turn.image(dots, self.part.size).0
        });
        // Below the plate and above the top there is nothing; a layer still being drawn leaves
        // this one in its place.
        let past_the_end = self.compare.offsets().first().is_some_and(|&offset| {
            let layer = self.seen.index.checked_add_signed(offset);
            layer.is_none_or(|layer| layer >= self.layers)
        });
        if let Some(other) = other {
            for (row, other) in dots.chunks_exact_mut(width).zip(other.chunks_exact(width)) {
                row[split..].copy_from_slice(&other[split..]);
            }
        } else if past_the_end {
            for row in dots.chunks_exact_mut(width) {
                row[split..].fill(Color32::BLACK);
            }
        }
        dots
    }

    /// The layer shown at the dot column `x`.
    fn layer_at(&self, x: f64) -> Option<&Arc<SeenLayer>> {
        if self.compare.with == With::Split && x >= f64::from(self.split) {
            return self.near.first().map(|(_, layer)| layer);
        }
        Some(&self.seen)
    }
}

/// Where the person has zoomed and panned to.
#[derive(Debug, Clone, Copy)]
struct Look {
    /// Screen pixels per printer pixel across.
    zoom: f64,
    /// The printer pixel in the middle of the picture.
    centre: [f64; 2],
}

impl Look {
    /// The part of a layer that fills a picture of `dots` screen pixels.
    fn part(self, dots: [f64; 2], tall: f64, mirrored: bool) -> Part {
        let scale = scales(self.zoom, tall);
        Part {
            from: [0, 1].map(|axis| self.centre[axis] - dots[axis] / 2.0 / scale[axis]),
            zoom: self.zoom,
            tall,
            size: dots.map(|side| side as u32),
            mirrored,
            turn: Turn::default(),
        }
    }

    /// Zooms by `factor` within `range`, keeping still what is `off` screen pixels from the middle.
    fn zoom_by(&mut self, factor: f64, off: [f64; 2], range: [f64; 2], tall: f64) {
        let zoom = (self.zoom * factor).clamp(range[0], range[1]);
        let (old, new) = (scales(self.zoom, tall), scales(zoom, tall));
        for (axis, centre) in self.centre.iter_mut().enumerate() {
            *centre += off[axis] / old[axis] - off[axis] / new[axis];
        }
        self.zoom = zoom;
    }

    /// Moves what is shown by `by` screen pixels.
    fn pan(&mut self, by: [f64; 2], tall: f64) {
        let scale = scales(self.zoom, tall);
        for (axis, centre) in self.centre.iter_mut().enumerate() {
            *centre += by[axis] / scale[axis];
        }
    }
}

/// A texture with what it shows, and what was worked out with it.
struct Drawn {
    of: Scene,
    texture: egui::TextureHandle,
    map: Option<egui::TextureHandle>,
    triangles: Vec<[[f64; 2]; 3]>,
}

/// What a worker makes of a [`Scene`].
struct Made {
    image: egui::ColorImage,
    map: Option<egui::ColorImage>,
    /// The borders of the layer, while an outline is drawn.
    traced: Option<Arc<Traced>>,
    triangles: Vec<[[f64; 2]; 3]>,
}

/// A picture being made on a worker.
struct Drawing {
    of: Scene,
    task: Task<Made>,
}

/// Makes the pictures of `scene`, with the borders `traced` where they are of its layer.
fn make(scene: &Scene, traced: Option<Arc<Traced>>) -> Made {
    vulcan_prof::scope!(crate::prof::UI, "layer_picture");
    let part = scene.part;
    let size = part.turn.sides(part.size).map(|side| side as usize);
    let image = egui::ColorImage::new(size, scene.colours());
    let map = scene
        .map
        .then(|| rulers::map_image(&scene.seen, part.mirrored, part.tall, part.turn));
    let traced = scene.outlines.contains(&true).then(|| {
        traced
            .filter(|traced| Arc::ptr_eq(&traced.of, &scene.seen))
            .unwrap_or_else(|| {
                Arc::new(Traced::new(
                    Arc::clone(&scene.seen),
                    part.mirrored,
                    scene.pixel_mm,
                ))
            })
    });
    let triangles = traced
        .as_ref()
        .filter(|_| scene.outlines[vulcan_cmd::LayerOutline::Triangles as usize])
        .map_or_else(Vec::new, |traced| traced.triangles(part));
    Made {
        image,
        map,
        traced,
        triangles,
    }
}

/// The view of the layer picture.
pub(super) struct LayerPanel {
    /// None while the whole layer is fitted into the picture.
    look: Option<Look>,
    left: TimeLeft,
    drawn: Option<Drawn>,
    drawing: Option<Drawing>,
    /// Where the split line stands, as a share of the picture's width.
    split: f32,
    /// The key of the chosen issue the picture has moved to.
    moved_to: Option<String>,
    /// The layer and the offsets the layers compared with were last asked for.
    asked: Option<(Arc<SeenLayer>, Vec<i32>)>,
    /// The borders of the layer outlined last.
    traced: Option<Arc<Traced>>,
    measure: Measure,
    /// The height the rows under the picture took last, points.
    below: Option<f32>,
    /// The picture of another layer than the one asked for, and since when it is shown.
    behind: Option<(f64, Arc<SeenLayer>)>,
    /// A copy of the picture on its way to the clipboard.
    copying: Option<Shot>,
}

impl Default for LayerPanel {
    fn default() -> LayerPanel {
        LayerPanel {
            look: None,
            left: TimeLeft::default(),
            drawn: None,
            drawing: None,
            split: 0.5,
            moved_to: None,
            asked: None,
            traced: None,
            measure: Measure::default(),
            below: None,
            behind: None,
            copying: None,
        }
    }
}

impl PanelView for LayerPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        theme::panel(ui, |ui| self.show(ui, cx));
    }
}

impl LayerPanel {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let info = cx.slice();
        state_line(ui, cx, &info, &mut self.left);
        // A picture kept from before the plate was emptied is not shown.
        let Some(seen) = cx.seen_layer().filter(|_| info.layers > 0) else {
            return;
        };
        // The layer the slider stands on, whose picture may still be on its way.
        let wanted = cx.session().view_state().layer.min(info.layers - 1);
        let strings = cx.strings();
        let number = grouped(u64::from(wanted) + 1);
        let count = grouped(u64::from(info.layers));
        let args = [("number", number.as_str()), ("count", &count)];
        ui.strong(strings.format(LayerText::Heading, &args));
        let two_rows = 2.0 * (ui.spacing().interact_size.y + ui.spacing().item_spacing.y);
        let below = self.below.unwrap_or(two_rows).max(two_rows);
        let height = (ui.available_height() - below).max(LEAST_HEIGHT);
        let size = egui::vec2(ui.available_width(), height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let (zoom, hovered, dimmed) = self.picture(ui, cx, rect, response, &seen, info.layers);
        // The layer is looked at through its middle; its number counts up to its top.
        let number = f64::from(seen.index);
        let height = units::number(seen.z_mm * (number + 1.0) / (number + 0.5));
        let area = grouped(seen.area_mm2.round() as u64);
        let pixel_mm = pixel_mm(cx);
        let bounds = seen.runs.lit_bounds().map_or([0.0; 2], |[first, past]| {
            [0, 1].map(|axis| f64::from(past[axis] - first[axis]) * pixel_mm[axis])
        });
        let [width, depth] = bounds.map(|side| format!("{side:.2}"));
        let zoom = format!("{:.0}", zoom * 100.0);
        let args = [
            ("height", height.as_str()),
            ("area", &area),
            ("width", &width),
            ("depth", &depth),
            ("zoom", &zoom),
        ];
        let mut line = strings.format(LayerText::Measures, &args);
        if let Some(([x, y], grey)) = hovered {
            let (x, y, grey) = (format!("{x:.2}"), format!("{y:.2}"), grey.to_string());
            let args = [("x", x.as_str()), ("y", &y), ("grey", &grey)];
            line = format!("{}   {line}", strings.format(LayerText::Place, &args));
        }
        let strings = cx.strings().clone();
        let top = ui.cursor().top();
        // The measures are those of the layer of the picture.
        let line = egui::RichText::new(line);
        let line = if dimmed { line.weak() } else { line };
        ui.add(egui::Label::new(line).truncate())
            .on_hover_text(strings.text(LayerText::MeasuresHelp));
        if let Some(line) = exposure_line(cx, &info, &seen) {
            let line = egui::RichText::new(line);
            let line = if dimmed { line.weak() } else { line };
            let help = if info.slice_way == TimesWay::Grey {
                LayerText::ExposureGreyHelp
            } else {
                LayerText::ExposureHelp
            };
            ui.add(egui::Label::new(line).truncate())
                .on_hover_text(strings.text(help));
        }
        ui.horizontal_wrapped(|ui| {
            let fit = ui
                .button(strings.text(LayerText::Fit))
                .on_hover_text(strings.text(LayerText::FitHelp));
            if fit.clicked() {
                self.look = None;
                ui.ctx().request_repaint();
            }
            let actual = ui
                .button(strings.text(LayerText::Actual))
                .on_hover_text(strings.text(LayerText::ActualHelp));
            if actual.clicked() {
                let centre = self.look.map_or_else(|| middle(&seen), |look| look.centre);
                self.look = Some(Look { zoom: 1.0, centre });
                ui.ctx().request_repaint();
            }
            compare::menu(ui, cx);
            outlines::menu(ui, cx);
            filters::menu(ui, cx);
            measure::button(ui, cx);
            let copy = ui
                .button(strings.text(LayerText::CopyPicture))
                .on_hover_text(strings.text(LayerText::CopyPictureHelp));
            if copy.clicked() {
                self.copying = Some(Shot::new(ui.ctx()));
            }
        });
        self.below = Some(ui.cursor().top() - top);
        if let Some(shot) = &mut self.copying
            && let Some(image) = shot.take(ui.ctx(), rect)
        {
            ui.ctx().copy_image(image);
            self.copying = None;
        }
    }

    /// Whether the picture drawn has been that of another layer than `wanted` for too long to
    /// pass for it.
    fn dimmed(&mut self, ctx: &egui::Context, wanted: u32) -> bool {
        let shown = self.drawn.as_ref().map(|drawn| &drawn.of.seen);
        let Some(shown) = shown.filter(|shown| shown.index != wanted) else {
            self.behind = None;
            return false;
        };
        let now = ctx.input(|input| input.time);
        let since = match &self.behind {
            Some((since, of)) if Arc::ptr_eq(of, shown) => *since,
            _ => {
                self.behind = Some((now, Arc::clone(shown)));
                now
            }
        };
        let left = since + DIM_AFTER_S - now;
        if left > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
        }
        left <= 0.0
    }

    /// Asks for the layers compared with and gives those that are drawn, each with its offset.
    fn near(
        &mut self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        seen: &Arc<SeenLayer>,
        offsets: Vec<i32>,
    ) -> Vec<(i32, Arc<SeenLayer>)> {
        let near = offsets
            .iter()
            .filter_map(|&offset| Some((offset, cx.seen_near(offset)?)))
            .collect();
        cx.look_near(offsets.clone());
        let same = self
            .asked
            .as_ref()
            .is_some_and(|(of, asked)| Arc::ptr_eq(of, seen) && *asked == offsets);
        if !same {
            // A picture that was kept is there at once, without a task to wake the window.
            ctx.request_repaint();
            self.asked = Some((Arc::clone(seen), offsets));
        }
        near
    }

    /// Takes the wheel, drags and keys, then draws the part of the layer they lead to. Gives the
    /// zoom, the place in millimetres and the grey under the pointer, and whether the picture is
    /// dimmed because it is of another layer than the slider's.
    fn picture(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut PanelContext<'_>,
        rect: Rect,
        response: egui::Response,
        seen: &Arc<SeenLayer>,
        layers: u32,
    ) -> (f64, Option<([f64; 2], u8)>, bool) {
        let response = response.accessible_name(cx.strings().text(LayerText::Picture));
        let ppp = f64::from(ui.ctx().pixels_per_point());
        let dots =
            [rect.width(), rect.height()].map(|side| (f64::from(side) * ppp).round().max(1.0));
        let layer = [seen.runs.width(), seen.runs.height()].map(f64::from);
        let mirrored = screen_of(cx).is_some_and(|machine| machine.mirrored);
        let pixel_mm = pixel_mm(cx);
        let tall = pixel_mm[1] / pixel_mm[0];
        let view = cx.session().layer_view();
        let turn = Turn::of(view);
        // The picture's sides as they lie along the layer.
        let along = turn.sides(dots);
        let fit = (along[0] / layer[0]).min(along[1] / (layer[1] * tall));
        let range = [fit.min(1.0), fit.max(MAX_ZOOM)];
        let fitted = Look {
            zoom: fit,
            centre: middle(seen),
        };
        let issues = cx.issues();
        let chosen = cx.session().issue().map(str::to_owned);
        let heights = cx.layer_heights();
        if chosen.is_none() {
            self.moved_to = None;
        } else if chosen != self.moved_to
            && let Some(issue) = issues
                .issues
                .iter()
                .find(|issue| Some(&issue.key) == chosen.as_ref())
        {
            let marks = Marks {
                issues: &issues,
                chosen: chosen.as_deref(),
                pixel_mm,
                heights,
            };
            let [first, past] = marks.box_px(issue, seen.runs.height());
            let [wide, long] = [0, 1].map(|axis| (past[axis] - first[axis]) * (1.0 + ISSUE_ROOM));
            let zoom = (along[0] / wide).min(along[1] / (long * tall));
            self.look = Some(Look {
                zoom: zoom.clamp(range[0], range[1]),
                centre: [0, 1].map(|axis| (first[axis] + past[axis]) / 2.0),
            });
            self.moved_to.clone_from(&chosen);
        }
        let mut look = self.look.unwrap_or(fitted);
        let mut moved = false;
        // Steps on the screen as steps along the layer, in screen pixels.
        let screen = |by: Vec2| turn.layer([by.x, by.y].map(|by| f64::from(by) * ppp));
        let off = |at: Pos2| screen(at - rect.center());

        if response.hovered() {
            let (scroll, pinch, at) = ui.input(|input| {
                let at = input.pointer.latest_pos();
                (input.smooth_scroll_delta().y, input.zoom_delta(), at)
            });
            let factor = (scroll * WHEEL_ZOOM).exp() * pinch;
            if let Some(at) = at.filter(|_| factor != 1.0) {
                look.zoom_by(f64::from(factor), off(at), range, tall);
                moved = true;
            }
        }
        if response.dragged() {
            look.pan(screen(-response.drag_delta()), tall);
            moved = true;
        }
        if response.clicked() || response.drag_started() || cx.take_focus_request() {
            response.request_focus();
        }
        follow_focus(&response);
        if !view.measuring {
            self.measure = Measure::default();
        } else if (response.has_focus() || response.hovered())
            && !cx.keys_blocked()
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            cx.run_command(command_id("preview.measure"), ParamValues::default(), None);
        }
        if response.has_focus() && !cx.keys_blocked() {
            // The arrows pan here and do not move the focus to another widget, and Escape ends
            // the measuring before it takes the focus away.
            let filter = egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: view.measuring,
                ..egui::EventFilter::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
            let (by, zoom) = ui.input_mut(|input| {
                let mut pressed = |key| input.consume_key(Modifiers::NONE, key);
                let mut by = Vec2::ZERO;
                for (key, step) in [
                    (Key::ArrowLeft, egui::vec2(-KEY_PAN, 0.0)),
                    (Key::ArrowRight, egui::vec2(KEY_PAN, 0.0)),
                    (Key::ArrowUp, egui::vec2(0.0, -KEY_PAN)),
                    (Key::ArrowDown, egui::vec2(0.0, KEY_PAN)),
                ] {
                    if pressed(key) {
                        by += step;
                    }
                }
                let mut zoom = 1.0;
                if pressed(Key::Plus) || pressed(Key::Equals) {
                    zoom *= KEY_ZOOM;
                }
                if pressed(Key::Minus) {
                    zoom /= KEY_ZOOM;
                }
                (by, zoom)
            });
            if by != Vec2::ZERO || zoom != 1.0 {
                look.pan(screen(by), tall);
                look.zoom_by(zoom, [0.0; 2], range, tall);
                moved = true;
            }
        }
        if moved {
            for (centre, side) in look.centre.iter_mut().zip(layer) {
                *centre = centre.clamp(0.0, side);
            }
            self.look = Some(look);
        }

        let mut part = Part {
            turn,
            ..look.part(along, tall, mirrored)
        };
        // The map moves the picture before it is drawn.
        let dragged = view
            .map
            .then(|| self.map(ui, cx, rect, response.id, turn, layer));
        if let Some(dragged) = dragged.flatten() {
            look.centre = dragged;
            self.look = Some(look);
            part = Part {
                turn,
                ..look.part(along, tall, mirrored)
            };
        }
        let scale = scales(part.zoom, tall);
        let frame = Frame { part, rect, ppp };
        let compare = Compare::of(view);
        let near = self.near(ui.ctx(), cx, seen, compare.offsets());
        let split_line = (compare.with == With::Split).then(|| {
            let x = rect.left() + rect.width() * self.split;
            let grab = Rect::from_center_size(
                egui::pos2(x, rect.center().y),
                egui::vec2(SPLIT_GRAB, rect.height()),
            );
            let line = ui
                .interact(grab, response.id.with("split"), Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal)
                .on_hover_text(cx.strings().text(LayerText::SplitLineHelp))
                .accessible_name(cx.strings().text(LayerText::SplitLine));
            if let Some(at) = line.interact_pointer_pos() {
                self.split = ((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            }
            rect.left() + rect.width() * self.split
        });
        let scene = Scene {
            seen: Arc::clone(seen),
            near,
            compare,
            split: (f64::from(self.split) * dots[0]).round() as u32,
            layers,
            issues,
            chosen,
            pixel_mm,
            heights,
            part,
            outlines: view.outlines,
            filter: view.filter,
            map: view.map,
            inks: Inks::new(|role| theme::colour(ui.ctx(), role)),
        };
        if response.clicked()
            && view.measuring
            && let Some(at) = response.interact_pointer_pos()
        {
            self.measure.click(frame.place(at));
        } else if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            let place = frame.place(at);
            let marks = scene.marks();
            let found = scene
                .layer_at(f64::from(at.x - rect.left()) * ppp)
                .and_then(|layer| marks.at(layer, place, mirrored));
            if let Some(issue) = found.filter(|issue| scene.chosen.as_ref() != Some(&issue.key)) {
                let key = ParamValues::from([(name("key"), Value::Text(issue.key.clone()))]);
                cx.run_command(command_id("issue.go_to"), key, None);
            }
        }
        self.draw_texture(ui.ctx(), cx, &scene);
        let wanted = cx.session().view_state().layer.min(layers - 1);
        let dimmed = self.dimmed(ui.ctx(), wanted);
        let painter = ui.painter_at(rect);
        let themed = |role| theme::colour(painter.ctx(), role);
        let grid = themed(Role::Grid);
        // Where a printer pixel's near corner is on the screen.
        let at = |x: f64, y: f64| frame.at([x, y]);
        // The room round the build area is the panel's, and the area itself is uncured.
        let build_area = Rect::from_two_pos(at(0.0, 0.0), at(layer[0], layer[1]));
        painter.rect_filled(rect, 0.0, themed(Role::Panel));
        painter.rect_filled(build_area.intersect(rect), 0.0, Color32::BLACK);
        // Until the picture of this part comes, the last one is moved and scaled to it. One
        // turned another way cannot be.
        if let Some(drawn) = self
            .drawn
            .as_ref()
            .filter(|drawn| drawn.of.part.turn == turn)
        {
            let shown = drawn.of.part;
            let across_down = scales(shown.zoom, shown.tall);
            let [width, height] =
                [0, 1].map(|axis| f64::from(shown.size[axis]) / across_down[axis]);
            let [x, y] = shown.from;
            let area = Rect::from_two_pos(at(x, y), at(x + width, y + height));
            let whole = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
            let tint = if seen.old || dimmed {
                Color32::from_gray(OLD_TINT)
            } else {
                Color32::WHITE
            };
            painter.with_clip_rect(build_area.intersect(rect)).image(
                drawn.texture.id(),
                area,
                whole,
                tint,
            );
        }
        if part.zoom >= GRID_ZOOM {
            let stroke = Stroke::new(1.0 / ppp as f32, grid.gamma_multiply(0.3));
            let shown = [0, 1].map(|axis| {
                let past = part.from[axis] + f64::from(part.size[axis]) / scale[axis];
                part.from[axis].max(0.0).ceil() as u32..=past.min(layer[axis]).max(0.0) as u32
            });
            for column in shown[0].clone() {
                let x = f64::from(column);
                painter.line_segment([at(x, 0.0), at(x, layer[1])], stroke);
            }
            for row in shown[1].clone() {
                let y = f64::from(row);
                painter.line_segment([at(0.0, y), at(layer[0], y)], stroke);
            }
        }
        if let Some(traced) = self
            .traced
            .as_ref()
            .filter(|traced| Arc::ptr_eq(&traced.of, seen))
        {
            let triangles = self
                .drawn
                .as_ref()
                .map_or(&[][..], |drawn| &drawn.triangles);
            traced.paint(&painter, frame, view.outlines, triangles);
        }
        let lit = seen.runs.lit_bounds().map(|[[x0, y0], [x1, y1]]| {
            let width = seen.runs.width();
            let [x0, x1] = if mirrored {
                [width - x1, width - x0]
            } else {
                [x0, x1]
            };
            [[x0, y0], [x1, y1]]
        });
        let print = cx.all_layers().and_then(|all| all.lit);
        outlines::boxes(&painter, frame, view.outlines, lit, print);
        if let Some(x) = split_line {
            let stroke = Stroke::new(1.0, grid);
            painter.vline(x, rect.y_range(), stroke);
        }
        // Lines from the edges of the picture to the box of the chosen issue.
        let pointed = scene.issues.issues.iter().find(|issue| {
            let here = issue.layers.as_ref();
            Some(&issue.key) == scene.chosen.as_ref()
                && !issue.hidden
                && here.is_none_or(|layers| heights.shown_range(layers).contains(&seen.index))
        });
        if let Some(issue) = pointed {
            let [[x0, y0], [x1, y1]] = scene.marks().box_px(issue, seen.runs.height());
            let around = Rect::from_two_pos(at(x0, y0), at(x1, y1));
            let middle = around.center();
            let colour = marks::line_colour(kind_colour(painter.ctx(), issue.kind));
            let stroke = Stroke::new(1.0, colour);
            for [from, to] in [
                [egui::pos2(rect.left(), middle.y), around.left_center()],
                [around.right_center(), egui::pos2(rect.right(), middle.y)],
                [egui::pos2(middle.x, rect.top()), around.center_top()],
                [around.center_bottom(), egui::pos2(middle.x, rect.bottom())],
            ] {
                painter.line_segment([from, to], stroke);
            }
        }
        // The edge of the build area, which black pixels alone do not show.
        let edge = Stroke::new(1.0, grid);
        painter.rect_stroke(build_area, 0.0, edge, egui::StrokeKind::Outside);
        self.measure
            .paint(&painter, frame, &seen.runs, pixel_mm, cx.strings());
        if view.rulers {
            rulers::paint(&painter, frame, layer, pixel_mm);
        }
        if let Some(texture) = self.drawn.as_ref().and_then(|drawn| drawn.map.as_ref())
            && view.map
        {
            let area = rulers::map_place(rect, texture.resolution_vec2() / ppp as f32);
            rulers::paint_map(&painter, area, texture.id(), frame, layer);
        }
        if response.has_focus() {
            let stroke = ui.visuals().widgets.active.bg_stroke;
            painter.rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Inside);
        }
        let hovered = response.hover_pos().and_then(|at| {
            let place = frame.place(at);
            let inside = (0..2).all(|axis| (0.0..layer[axis]).contains(&place[axis]));
            inside.then(|| {
                let pixel = read(
                    &seen.runs,
                    mirrored,
                    place.map(f64::floor),
                    [1.0; 2],
                    [1; 2],
                );
                let [x, y] = place;
                ([x * pixel_mm[0], (layer[1] - y) * pixel_mm[1]], pixel[0])
            })
        });
        (part.zoom, hovered, dimmed)
    }

    /// Takes the drags and clicks on the map, which give the middle of what is to be shown.
    fn map(
        &self,
        ui: &mut egui::Ui,
        cx: &PanelContext<'_>,
        rect: Rect,
        id: egui::Id,
        turn: Turn,
        layer: [f64; 2],
    ) -> Option<[f64; 2]> {
        let texture = self.drawn.as_ref()?.map.as_ref()?;
        let ppp = ui.ctx().pixels_per_point();
        let area = rulers::map_place(rect, texture.resolution_vec2() / ppp);
        let map = ui
            .interact(area, id.with("map"), Sense::click_and_drag())
            .on_hover_text(cx.strings().text(rulers::RulerText::MapHelp))
            .accessible_name(cx.strings().text(rulers::RulerText::Map));
        let at = map.interact_pointer_pos()?;
        Some(rulers::map_to_layer(area, turn, layer, at))
    }

    /// Takes in a picture that is made, and starts the next one when what is wanted differs from
    /// what is drawn.
    fn draw_texture(&mut self, ctx: &egui::Context, cx: &PanelContext<'_>, scene: &Scene) {
        if let Some(mut drawing) = self.drawing.take() {
            match drawing.task.try_take() {
                None => self.drawing = Some(drawing),
                Some(TaskEnd::Done(made)) => {
                    let options = egui::TextureOptions::NEAREST;
                    self.traced = made.traced;
                    self.drawn = Some(Drawn {
                        of: drawing.of,
                        texture: ctx.load_texture("preview.layer", made.image, options),
                        map: made
                            .map
                            .map(|map| ctx.load_texture("preview.map", map, options)),
                        triangles: made.triangles,
                    });
                }
                Some(TaskEnd::Cancelled) => {}
                Some(TaskEnd::Panicked(text)) => {
                    tracing::error!(%text, "making a layer picture panicked");
                }
            }
        }
        let drawn = self.drawn.as_ref();
        if self.drawing.is_some() || drawn.is_some_and(|drawn| drawn.of.same(scene)) {
            return;
        }
        let of = scene.clone();
        let traced = self.traced.clone();
        let task = cx
            .pool()
            .submit(Queue::Interface, "preview.layer", move |_| {
                make(&of, traced)
            });
        self.drawing = Some(Drawing {
            of: scene.clone(),
            task,
        });
    }
}

/// What lights the layer `seen` and for how long in all, such as "2.0 s everything, then supports
/// to 3.0 s", or, where less time is drawn darker, "3.0 s everything, supports darker for 1.5 s";
/// none for a layer on which every part gets the same time.
fn exposure_line(cx: &PanelContext<'_>, info: &SliceInfo, seen: &SeenLayer) -> Option<String> {
    let strings = cx.strings();
    let (first, later) = info.slice_exposures.split_first()?;
    let greys = info.slice_way == TimesWay::Grey;
    // For each later exposure, whether the layer has parts of it. With greys they are those of its
    // shorter time.
    let there: Vec<bool> = if greys {
        darker_parts(&seen.runs, &seen.later).collect()
    } else {
        let later = seen.later.iter();
        later
            .map(|picture| picture.lit_bounds().is_some())
            .collect()
    };
    // How long each later exposure lights its parts: with greys it states that, else it adds to
    // those before it.
    let lit_for = later.iter().scan(first.seconds, |total, of| {
        *total += of.seconds;
        Some((of, if greys { of.seconds } else { *total }))
    });
    let mut lit = lit_for
        .zip(there)
        .filter_map(|(of, there)| there.then_some(of))
        .peekable();
    lit.peek()?;
    let seconds = lit_seconds(first.seconds);
    let start = strings.format(LayerText::ExposureFirst, &[("seconds", &seconds)]);
    Some(lit.fold(start, |line, (of, seconds)| {
        let here = of.models.iter().copied();
        let here: Vec<_> = here.filter(|model| seen.models.contains(model)).collect();
        let models = match here[..] {
            [] => None,
            [model] => {
                // A slice out of date can hold a model that has been deleted.
                let there = cx.session().editor().document().object(model);
                Some(match info.slice_names.get(&model) {
                    Some(sliced) if there.is_none() => sliced.clone(),
                    _ => name_of(cx.session(), model),
                })
            }
            _ => {
                let count = here.len().to_string();
                Some(strings.format(LayerText::Models, &[("count", &count)]))
            }
        };
        let parts = match models {
            Some(models) if of.supports => {
                strings.format(LayerText::SupportsAnd, &[("models", &models)])
            }
            Some(models) => models,
            None => strings.text(LayerText::Supports).to_owned(),
        };
        let seconds = lit_seconds(seconds);
        let args = [
            ("line", line.as_str()),
            ("seconds", &seconds),
            ("parts", &parts),
        ];
        let text = if greys {
            LayerText::ExposureDarker
        } else {
            LayerText::ExposureThen
        };
        strings.format(text, &args)
    }))
}

/// The screen of the machine of the plate, once it has one.
fn screen_of(cx: &PanelContext<'_>) -> Option<MachineValues> {
    let document = cx.session().editor().document();
    slice_step(document)
        .and_then(|(plate, _)| machine(document, plate))
        .map(|machine| MachineValues::of(&machine))
}

/// The width and depth of a printer pixel, millimetres.
fn pixel_mm(cx: &PanelContext<'_>) -> [f64; 2] {
    screen_of(cx).map_or([1.0; 2], |machine| machine.pixel_mm())
}

/// The printer pixel in the middle of the layer.
fn middle(seen: &SeenLayer) -> [f64; 2] {
    [seen.runs.width(), seen.runs.height()].map(|side| f64::from(side) / 2.0)
}

#[cfg(test)]
mod tests;
