// SPDX-License-Identifier: AGPL-3.0-only
//! The slice held for each plate: whether it still fits the plate, the layer looked at, and the
//! commands that make the slice and save it as a print file.

mod body;
mod input;
mod measure;
mod run;
mod save;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use glam::{DAffine3, DVec3};
use vulcan_geom::Mesh;
use vulcan_graph::eval::Evaluator;
use vulcan_graph::scene::{self, EDIT_SUPPORTS, PLATE};
use vulcan_graph::{
    Document, KindId, Message, ObjectId, ParamDef, ParamName, ParamType, ParamValues, Value,
    built_in_name as name,
};
use vulcan_io::MeshStore;
use vulcan_profile::file_endings;
use vulcan_resin::checks::{LayerFigure, PullVolume};
use vulcan_resin::estimate::{layer_timings, resin_ml};
use vulcan_resin::print::{Format, Layers, PrintSettings, layer_png, narrowed, states_movement};
use vulcan_support::EditState;
use vulcan_task::{Pool, Queue, Task, TaskEnd};

/// How far the body of a slice is, which [`Engine::body_state`](crate::engine::Engine) gives.
pub use self::body::BodyState;
/// Reading a layer as the plate is seen from above and measuring on it.
pub use self::measure::{Measured, distance_mm, seen_greys, wall_mm};
/// What a print cures, as meshes, which [`Engine::sliced_body`](crate::engine::Engine) gives.
pub use vulcan_resin::body::Body as SlicedBody;
/// The borders of the pieces of a [`SeenLayer`] and what is measured on them.
pub use vulcan_resin::checks::{Cured, PieceOutline, borders, cure, outlines, triangles};
/// A picture of the plate as a print file shows it.
pub use vulcan_resin::print::Moves;
pub use vulcan_resin::print::Picture as PreviewPicture;
/// How a print file gives parts of a layer different times.
pub use vulcan_resin::print::{SAME_TIME_S, TimesWay};
/// What the pixels of a [`SeenLayer`] are made of.
pub use vulcan_resin::raster::{LayerRuns, Run};
/// What the layer fixes changed on a [`SeenLayer`].
pub use vulcan_resin::repair::{LayerRepair, PixelRun};

pub(crate) use self::input::{
    Facts, beside_plate, cuts_of, failed_step, layers_of, mesh_of, own_time_s, part_times,
    plate_models, repairs, skin_to_cut, smooth_below_mm, strays,
};
use self::input::{Input, Prepared, Unplanned};
use self::run::Looked;
use crate::control::Picture;
use crate::engine::Engine;
use crate::plate::{names_left_out, names_not_used};
use crate::problems::{gaps_closed, lost_support, message, named, peels_hard, run_on, strayed};
use crate::profiles::{command_id, schema};
use crate::steps::register_messages;
use crate::{
    CommandDef, Fix, JobId, JobState, Jobs, KeyChord, Mod, Problem, Registrar, RegistryError,
};

/// The layer pictures kept for looking back and forth.
const PICTURES_KEPT: usize = 8;
/// The most layers beside the one looked at that are held for comparing it with them.
const NEAR_KEPT: usize = 7;
/// The most dots along the longer side of the picture of all layers.
const ALL_LAYERS_SIDE: u32 = 1024;

const RUN: &str = "slice.run";
const SAVE: &str = "slice.save";

const NOTHING: &str = "slice.nothing";
/// The message of what needs a resin on a plate without one.
pub(crate) const NO_RESIN: &str = "slice.no_resin";
const NO_LAYER_HEIGHT: &str = "slice.no_layer_height";
const BROKEN: &str = "slice.broken";
const BUSY: &str = "slice.busy";
const OUTSIDE: &str = "slice.outside";
const UNREADABLE: &str = "slice.unreadable";
const LAYER_RANGE: &str = "slice.layer_range";
const MISSING: &str = "slice.missing";
pub(crate) const NO_SLICE: &str = "slice.no_slice";
const WRONG_ENDING: &str = "slice.wrong_ending";
const NO_ENDING: &str = "slice.no_ending";
/// The message of what needs a printer on a plate without one.
pub(crate) const NO_MACHINE: &str = "slice.no_machine";
const LOST_EDIT: &str = "slice.lost_edit";
const LOST_EDITS: &str = "slice.lost_edits";
const OUT_OF_DATE: &str = "slice.out_of_date";
const PENDING: &str = "slice.pending";
const STILL_RUNNING: &str = "slice.still_running";
const MOVED: &str = "slice.moved";
const CHANGED: &str = "slice.changed";
const ADDED: &str = "slice.added";
const REMOVED: &str = "slice.removed";
const HIDDEN: &str = "slice.hidden";
const TOOL: &str = "slice.tool";
const LAYER_HEIGHT: &str = "slice.layer_height";
const ANTI_ALIASING: &str = "slice.anti_aliasing";
const MACHINE: &str = "slice.machine";
const RESIN: &str = "slice.resin";
const REPAIRS: &str = "slice.repairs";
const TIMES: &str = "slice.times";
const KEEPS_RESIN_TIME: &str = "slice.keeps_resin_time";
const FILL_IN: &str = "slice.fill_in";
const AGAIN: &str = "slice.again";
const START: &str = "slice.start";
const SHOW: &str = "slice.show";

const TEXTS: [(&str, &str); 35] = [
    (TOOL, "{name} now shapes another model"),
    (NOTHING, "Nothing to slice. Add a model in Prepare."),
    (NO_RESIN, "Choose a resin first."),
    (NO_LAYER_HEIGHT, "{resin} has no layer height."),
    (BROKEN, "{name} has a failed step. Open Issues."),
    (BUSY, "{name} is not ready yet. Try again shortly."),
    (
        OUTSIDE,
        "{name} is partly outside the build volume. Move or scale it.",
    ),
    (UNREADABLE, "The mesh of {name} cannot be read."),
    (
        LAYER_RANGE,
        "Layer height {height} mm is out of range. Use {min} to {max} mm.",
    ),
    (MISSING, "{resin} has no {settings}."),
    (NO_SLICE, "There is no slice yet."),
    (WRONG_ENDING, "This printer reads .{ending} files."),
    (
        NO_ENDING,
        "No file ending set. Add one to the printer profile.",
    ),
    (NO_MACHINE, "Choose a printer first."),
    (LOST_EDIT, "1 hand edit lost its place. Save anyway?"),
    (
        LOST_EDITS,
        "{count} hand edits lost their place. Save anyway?",
    ),
    (OUT_OF_DATE, "The slice is out of date."),
    (STILL_RUNNING, "The plate is still being sliced."),
    (PENDING, "{name} is not ready yet"),
    (MOVED, "{name} was moved"),
    (CHANGED, "{name} was changed"),
    (ADDED, "{name} was added"),
    (REMOVED, "{name} was removed"),
    (HIDDEN, "{name} was hidden"),
    (LAYER_HEIGHT, "the layer height was changed"),
    (ANTI_ALIASING, "the anti-aliasing was changed"),
    (MACHINE, "the printer was changed"),
    (RESIN, "the resin was changed"),
    (REPAIRS, "the layer fixes were changed"),
    (TIMES, "the exposure times were changed"),
    (
        KEEPS_RESIN_TIME,
        "This printer can use two times in a layer. The model {model} keeps the resin's time.",
    ),
    (FILL_IN, "Fill in"),
    (AGAIN, "Slice again"),
    (START, "Slice now"),
    (SHOW, "Show"),
];

/// Why something cannot be done, with what helps.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    /// The reason, in one sentence.
    pub why: Message,
    /// The button that leads out of it, when there is one.
    pub fix: Option<Fix>,
}

/// Where the slice of a plate stands.
#[derive(Debug, Clone, PartialEq)]
pub enum SliceState {
    /// There is no slice.
    Nothing,
    /// The plate is being sliced.
    Running,
    /// Slicing ended before it was done.
    Stopped {
        /// What stopped it; none when a person did.
        why: Option<Message>,
    },
    /// The slice fits the plate.
    Ready,
    /// The plate has changed since it was sliced.
    OutOfDate {
        /// The first thing that differs.
        why: Message,
    },
}

/// What the layer fixes changed in a slice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RepairSum {
    /// The loose specks removed.
    pub specks: u32,
    /// The loose pieces joined to what lies under them.
    pub joins: u32,
    /// The empty layers left out of the print file.
    pub skipped: u32,
    /// The lowest layer a fix changed or left out, counted from 0; none when none was.
    pub first: Option<u32>,
}

/// What a person is shown about the slice of a plate.
#[derive(Debug, Clone, PartialEq)]
pub struct SliceInfo {
    /// Where the slice stands.
    pub state: SliceState,
    /// How many layers the slice has, or would have.
    pub layers: u32,
    /// The height of one layer, millimetres.
    pub layer_mm: f64,
    /// The layers that are sliced.
    pub done: Vec<Range<u32>>,
    /// The job that slices, while one does.
    pub job: Option<JobId>,
    /// The visible models that stand wholly beside the plate, which a slice leaves out.
    pub beside: usize,
    /// Why the plate cannot be sliced.
    pub cannot_slice: Option<Refusal>,
    /// Why no print file can be saved.
    pub cannot_save: Option<Refusal>,
    /// What printing the slice takes.
    pub numbers: Option<SliceNumbers>,
    /// The ending of the print files of the plate's machine, without the point.
    pub ending: Option<String>,
    /// Whether print files for the plate's machine have been compared with those of its maker's
    /// program. False when parts have different times.
    pub tried: bool,
    /// The exposures of a normal layer with the values in use now, in the order they are lit:
    /// the first picture, which lights everything, then each later one. With [`TimesWay::Grey`]
    /// a layer is lit once: the first is that exposure, and each after it a shorter time, shortest
    /// first, with the parts drawn darker to get it.
    pub exposures: Vec<ExposureOf>,
    /// How the files of the plate's machine give parts of a layer different times.
    pub way: TimesWay,
    /// The exposures of the layers that Preview shows, as `exposures` gives them. For a slice
    /// that is out of date they are those its file was written with.
    pub slice_exposures: Vec<ExposureOf>,
    /// The names of the models in `slice_exposures`, also of one that has been deleted since.
    pub slice_names: BTreeMap<ObjectId, String>,
    /// The way that goes with `slice_exposures`.
    pub slice_way: TimesWay,
    /// The models that cannot have their own time and get the resin's.
    pub lost_times: Vec<ObjectId>,
    /// The models whose own time comes out the same as another part's, the file holding too few
    /// greys.
    pub same_times: Vec<ObjectId>,
    /// Whether the supports' own time comes out the same as another part's for that reason.
    pub supports_same: bool,
    /// The resin settings in use that the machine's files cannot hold as they are, in the order of
    /// the settings.
    pub left_out: Vec<ParamName>,
    /// The resin settings the files have no place for, which are not shown; empty until the plate
    /// has a printer and a resin.
    pub not_used: Vec<ParamName>,
    /// The gaps of broken meshes that slicing closed.
    pub gaps: Vec<LayerGaps>,
    /// How each model that stands on the plate by itself is held on it in the last slice; empty
    /// where one does.
    pub stands: Arc<Vec<Stand>>,
    /// What each layer of the last slice cures, from the bottom up, as the fixes left it.
    pub figures: Arc<Vec<LayerFigure>>,
    /// The height of one layer of `figures`, millimetres. It differs from `layer_mm` from a change
    /// of the layer height until the plate is sliced again.
    pub figures_layer_mm: f64,
    /// Where the plate is pulled, cell by cell, in the last slice.
    pub volume: Option<Arc<PullVolume>>,
    /// What the layer fixes changed in the last slice.
    pub repaired: RepairSum,
    /// How long each layer of `figures` takes with the values in use now; none for a layer that
    /// is left out of the print file. Empty while a needed value is missing.
    pub times: Arc<Vec<Option<LayerTime>>>,
    /// The pictures of the plate that the print file of the last slice carries, as they were when
    /// it was sliced.
    pub pictures: Arc<Vec<PreviewPicture>>,
}

/// What one model that stands on the plate, with the models attached to it and its supports,
/// covers of the layers of a slice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stand {
    /// The model that stands on the plate.
    pub model: ObjectId,
    /// What it covers of the first layer, mm^2.
    pub contact_mm2: f64,
    /// What it covers of the layer of which it covers most, mm^2.
    pub largest_mm2: f64,
}

/// One time of a normal layer, and what [`SliceInfo::exposures`] says it is for.
#[derive(Debug, Clone, PartialEq)]
pub struct ExposureOf {
    /// How long it lasts, seconds.
    pub seconds: f64,
    /// Whether it lights supports.
    pub supports: bool,
    /// The models it lights.
    pub models: Vec<ObjectId>,
}

/// How long one layer takes.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerTime {
    /// The whole of the layer, its exposure with the rests and moves, seconds.
    pub time_s: f64,
    /// How long its first picture is lit, seconds.
    pub exposure_s: f64,
    /// The time each later picture adds, seconds, in the order they are lit.
    pub added_s: Vec<f64>,
    /// Where less time is drawn darker, each shorter time that parts of this layer get, seconds,
    /// shortest first.
    pub darker_s: Vec<f64>,
    /// How the plate moves and rests around the exposure, as it goes into the print file; none for
    /// a kind of file that states no movement.
    pub moves: Option<Moves>,
}

/// What some of the layers of a slice take.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrintPart {
    /// About how long they take to print, seconds; none while a needed value is missing.
    pub time_s: Option<f64>,
    /// The resin they cure, millilitres.
    pub resin_ml: f64,
}

impl SliceInfo {
    /// What the layers up to and with layer `layer` of `figures`, counted from 0, take, and then
    /// what the layers above it take.
    pub fn parts(&self, layer: u32) -> [PrintPart; 2] {
        let at = self.figures.len().min(layer as usize + 1);
        let part = |range: Range<usize>| {
            let times = self
                .times
                .get(range.clone())
                .filter(|_| !self.times.is_empty());
            let area_mm2: f64 = self.figures[range].iter().map(|f| f.area_mm2).sum();
            PrintPart {
                // A sum over no layers is -0.0; adding 0.0 makes it 0.
                time_s: times
                    .map(|times| times.iter().flatten().map(|of| of.time_s).sum::<f64>() + 0.0),
                resin_ml: area_mm2 * self.figures_layer_mm / 1000.0 + 0.0,
            }
        };
        [part(0..at), part(at..self.figures.len())]
    }
}

/// One picture of all the layers of a slice: in how many of them each square of the screen is
/// cured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllLayers {
    /// Squares across and along.
    pub size: [u32; 2],
    /// For each square, row by row as the plate is seen from above with its far edge first, the
    /// share of the layers of the print file that cure it: 0 for none, 255 for all.
    pub share: Vec<u8>,
    /// The box round all that the layers of the print file cure: its first corner and the one past
    /// it, printer pixels from the top left as the plate is seen from above. None where they cure
    /// nothing.
    pub lit: Option<[[u32; 2]; 2]>,
}

/// What printing a slice takes, with the values in use now.
#[derive(Debug, Clone, PartialEq)]
pub struct SliceNumbers {
    /// About how long the print takes, seconds; none while a needed value is missing.
    pub time_s: Option<f64>,
    /// Whether `time_s` leaves the printer's own moves out: the file holds none, so the print takes
    /// at least that long.
    pub at_least: bool,
    /// The resin the layers cure, millilitres.
    pub resin_ml: f64,
    /// The weight of that resin, grams; none without a density.
    pub weight_g: Option<f64>,
    /// What that resin costs, in the currency of its price per litre; none without a price.
    pub price: Option<f64>,
    /// What the layers pull on the film.
    pub peel: Option<Peel>,
}

/// What the layers of a slice pull on the film. The forces are of the whole plate, because the film
/// pulls on everything at once, and are not calibrated for any printer.
#[derive(Debug, Clone, PartialEq)]
pub struct Peel {
    /// The layer that pulls hardest, counted from 0; the lowest of several that pull alike.
    pub layer: u32,
    /// What that layer pulls, newtons.
    pub force_n: f64,
    /// The layers that pull harder than the machine's limit, counted from 0.
    pub over: Vec<Range<u32>>,
    /// The hardest pull the machine is to see, newtons; none where it states no limit.
    pub limit_n: Option<f64>,
}

/// The picture of one exposure of a layer, else the layer, counted from 0, and how many exposures
/// it has, which is not enough for the one asked for.
pub(crate) type ExposurePicture = Result<Picture, (u32, usize)>;

/// The whole hours and minutes of a print of `seconds`, to the nearest minute and at least one.
pub fn hours_and_minutes(seconds: f64) -> (u64, u64) {
    let total = (seconds / 60.0).round().max(1.0) as u64;
    (total / 60, total % 60)
}

/// `runs`, whose pixels are `pixel_mm` wide and deep, as pixels that are as wide as deep, with
/// `longest_side` of them along the longer side of the layer. A pixel takes the brightest one
/// under it.
fn squared(runs: &LayerRuns, pixel_mm: [f64; 2], longest_side: u32) -> LayerRuns {
    let (size, greys) = square_greys(runs, pixel_mm, longest_side);
    let dots = greys.into_iter().map(|grey| Run { length: 1, grey });
    LayerRuns::from_runs(size[0], size[1], dots)
}

/// The size and the greys, row by row, of what [`squared`] gives.
fn square_greys(runs: &LayerRuns, pixel_mm: [f64; 2], longest_side: u32) -> ([u32; 2], Vec<u8>) {
    let size_mm = [
        f64::from(runs.width()) * pixel_mm[0],
        f64::from(runs.height()) * pixel_mm[1],
    ];
    let dot_mm = size_mm[0].max(size_mm[1]) / f64::from(longest_side);
    let size = size_mm.map(|side| (side / dot_mm).round().max(1.0) as u32);
    let step = pixel_mm.map(|pixel| dot_mm / pixel);
    (size, runs.picture([0.0, 0.0], step, size))
}

/// The peel of the layers of `figures`, from the bottom, on a machine with the limit `limit_n`,
/// newtons; none without layers.
fn peel(figures: &[LayerFigure], limit_n: Option<f64>) -> Option<Peel> {
    let (mut layer, mut force_n) = (0, figures.first()?.pull_n);
    let mut over: Vec<Range<u32>> = Vec::new();
    for (at, pull_n) in (0..).zip(figures.iter().map(|figure| figure.pull_n)) {
        if pull_n > force_n {
            (layer, force_n) = (at, pull_n);
        }
        if limit_n.is_some_and(|limit_n| pull_n > limit_n) {
            match over.last_mut() {
                Some(range) if range.end == at => range.end += 1,
                _ => over.push(at..at + 1),
            }
        }
    }
    Some(Peel {
        layer,
        force_n,
        over,
        limit_n,
    })
}

/// The gaps closed in the outlines of one model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerGaps {
    /// The model.
    pub model: ObjectId,
    /// The most gaps closed in one layer.
    pub count: usize,
    /// From the lowest layer with a gap to past the highest, counted from 0.
    pub layers: Range<u32>,
}

/// The picture of one layer.
#[derive(Debug, Clone, PartialEq)]
pub struct SeenLayer {
    /// The layer, counted from 0.
    pub index: u32,
    /// The height of the middle of the layer, millimetres.
    pub z_mm: f64,
    /// The lit area, a grey pixel counting as its share, square millimetres.
    pub area_mm2: f64,
    /// The pixels.
    pub runs: LayerRuns,
    /// The later pictures, each the pixels of `runs` that are lit longer; none on a layer with
    /// one time. With [`TimesWay::Grey`] they are not lit: they shade the one picture.
    pub later: Vec<LayerRuns>,
    /// The models that have an outline on this layer.
    pub models: BTreeSet<ObjectId>,
    /// What the layer fixes of the slice changed on this layer; nothing before the plate is
    /// sliced.
    pub repair: LayerRepair,
    /// Whether the plate has changed since what the picture shows.
    pub old: bool,
}

/// Where less time is drawn darker, whether the layer with the pictures `runs` and `later` has
/// parts of each shorter time, shortest first: those that the next later picture leaves.
pub fn darker_parts<'a>(
    runs: &'a LayerRuns,
    later: &'a [LayerRuns],
) -> impl Iterator<Item = bool> + 'a {
    std::iter::once(runs)
        .chain(later)
        .zip(later)
        .map(|(outer, inner)| outer.lit_px() > inner.lit_px())
}

/// What draws the preview pictures of a print file.
pub trait PlatePictures: Send + Sync {
    /// The plate of `plate_mm` millimetres with `bodies`, each with its placement and colour, as
    /// `size` dots of red, green, blue and opacity, row by row from the top; none when it cannot
    /// be drawn.
    fn draw(
        &self,
        bodies: &[(Arc<Mesh>, DAffine3, [f32; 3])],
        plate_mm: DVec3,
        size: [u32; 2],
    ) -> Option<Vec<u8>>;
}

/// A file of layers, deleted for good when nothing uses it any more: it is large, and slicing makes
/// it again.
struct LayerPath(PathBuf);

impl Drop for LayerPath {
    fn drop(&mut self) {
        // The folder of the run may be gone already, and the file with it.
        if let Err(error) = std::fs::remove_file(&self.0)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "a file of layers stays until the run ends");
        }
    }
}

/// A finished slice.
struct Made {
    prepared: Arc<Prepared>,
    layers: Layers,
    gaps: Vec<LayerGaps>,
    stands: Arc<Vec<Stand>>,
    /// What each layer cures, from the bottom, skipped layers too.
    figures: Arc<Vec<LayerFigure>>,
    /// Where the plate is pulled.
    volume: Arc<PullVolume>,
    /// For each layer, as [`darker_parts`] tells of its pictures; empty where no layer is shaded.
    darker: Vec<Vec<bool>>,
    /// What the fixes changed, by layer.
    repairs: BTreeMap<u32, LayerRepair>,
    repaired: RepairSum,
    all_layers: Arc<AllLayers>,
    pictures: Arc<Vec<PreviewPicture>>,
    /// What the print file saved last was written with, and before the first save what the plate
    /// held at the start of the slicing.
    written: Mutex<Written>,
    /// Keeps the file of `layers`.
    _file: LayerPath,
}

/// What a print file is written with, which Preview shows of a slice that is out of date.
#[derive(Clone)]
struct Written {
    /// The settings, before they are fitted to the form of the file.
    settings: PrintSettings,
    /// Whether every value the times are worked out from is there.
    complete: bool,
    /// As [`SliceInfo::exposures`] gives them.
    exposures: Vec<ExposureOf>,
}

impl Written {
    /// `settings` with what else `now` holds for them.
    fn of(settings: &PrintSettings, now: &Input) -> Written {
        Written {
            settings: settings.clone(),
            complete: now.incomplete.is_none(),
            exposures: now.times.exposures.clone(),
        }
    }
}

/// A slice on its way.
struct Running {
    /// Its job, once started.
    job: Option<JobId>,
    prepared: Arc<Prepared>,
    /// The layers written so far, from the bottom.
    done: Arc<AtomicU32>,
}

/// The layer looked at, and the pictures kept.
#[derive(Default)]
struct Look {
    /// The layer asked for that is not shown yet.
    wanted: Option<(Arc<Prepared>, u32)>,
    task: Option<Task<Looked>>,
    /// The pictures drawn last, newest at the back.
    pictures: VecDeque<(Arc<Prepared>, Arc<SeenLayer>)>,
    /// The picture to show, with what it was drawn from.
    seen: Option<(Arc<Prepared>, Arc<SeenLayer>)>,
    /// The layers beside the one shown that are asked for, counted from it.
    offsets: Vec<i32>,
    /// The pictures of those layers that are drawn.
    near: Vec<(Arc<Prepared>, Arc<SeenLayer>)>,
    near_task: Option<Task<Looked>>,
}

/// A hand edit of a model on a plate that was not done in full.
#[derive(Clone, Copy, Debug)]
pub struct LostEdit {
    /// The model.
    pub model: ObjectId,
    /// The Edit supports step that holds the edit.
    pub step: ObjectId,
    /// The edit's number in that step.
    pub item: u32,
    /// How many of its parts were not done.
    pub parts: u32,
    /// Where it was to be done, in world millimetres.
    pub at: Option<DVec3>,
}

/// The hand edits of `models` that lost their place.
fn lost_edits<'a>(
    document: &Document,
    evaluator: &Evaluator,
    models: impl Iterator<Item = &'a ObjectId>,
) -> Vec<LostEdit> {
    let mut lost = Vec::new();
    for &model in models {
        for step in scene::steps_of(document, model) {
            let Some(object) = document.object(step) else {
                continue;
            };
            if object.kind().to_string() != EDIT_SUPPORTS
                || object.value(&name("on")) == Some(&Value::Bool(false))
            {
                continue;
            }
            let Ok(Some(supports)) = evaluator.supports(model, Some(step)) else {
                continue;
            };
            let edits = match object.value(&name("edits")) {
                Some(Value::Items(edits)) => edits.as_slice(),
                _ => &[],
            };
            for result in &supports.set.edits {
                let EditState::Lost { lost: parts, .. } = result.state else {
                    continue;
                };
                // A support the edit took along shows where; else the edit's own first spot does.
                let taken = result.dropped.first().map(|spot| spot.at);
                let spot = taken.or_else(|| {
                    let item = edits.iter().find(|item| item.number == result.edit)?;
                    let value =
                        ["spot", "first", "spots"].iter().find_map(|&setting| {
                            match item.values.get(&name(setting))? {
                                Value::List(spots) => spots.first(),
                                spot => Some(spot),
                            }
                        })?;
                    match value {
                        &Value::Spot { at, .. } => Some(at),
                        _ => None,
                    }
                });
                // A spot comes to the plate by the model's frame and then the lift.
                let lift = DVec3::Z * f64::from(supports.set.base.lift_mm);
                let at = spot.map(|at| evaluator.frames().end(model).transform_point3(at) + lift);
                lost.push(LostEdit {
                    model,
                    step,
                    item: result.edit,
                    parts,
                    at,
                });
            }
        }
    }
    lost
}

/// What is held for one plate.
struct PlateSlice {
    /// What the plate holds now.
    now: Input,
    made: Option<Arc<Made>>,
    /// The slice `made` took the place of, until `poll` hands it to a worker to drop.
    replaced: Option<Arc<Made>>,
    /// The run a command has just made, before its job has a number.
    starting: Option<Running>,
    run: Option<Running>,
    /// Set when the last run ended early, with what stopped it.
    stopped: Option<Option<Message>>,
    look: Look,
    /// The last name of each model seen on the plate, for what is said of one that has left.
    names: BTreeMap<ObjectId, String>,
    /// The hand edits of the models on the plate that lost their place.
    lost: Vec<LostEdit>,
    /// The body of the slice, while the view asks for it.
    body: Option<body::Held>,
}

/// The slices of the open project.
pub(crate) struct Slices {
    /// The folder of the files of layers.
    folder: PathBuf,
    meshes: Arc<MeshStore>,
    pictures: Option<Arc<dyn PlatePictures>>,
    /// The number of the file of layers started last.
    files: u64,
    plates: BTreeMap<ObjectId, PlateSlice>,
}

/// The slices, shared by the commands and the engine.
pub(crate) type SharedSlices = Arc<Mutex<Slices>>;

/// The slices, also after a thread stopped on a fault while it held them.
pub(crate) fn lock(slices: &SharedSlices) -> MutexGuard<'_, Slices> {
    slices.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PlateSlice {
    fn new(now: Input) -> PlateSlice {
        PlateSlice {
            names: now.names.clone(),
            now,
            made: None,
            replaced: None,
            starting: None,
            run: None,
            stopped: None,
            look: Look::default(),
            lost: Vec::new(),
            body: None,
        }
    }

    fn state(&self) -> SliceState {
        if self.run.is_some() {
            return SliceState::Running;
        }
        let differs = self.made.as_ref().map(|made| self.stale(&made.prepared));
        match (differs, &self.stopped) {
            (Some(None), _) => SliceState::Ready,
            (_, Some(why)) => SliceState::Stopped { why: why.clone() },
            (Some(Some(why)), None) => SliceState::OutOfDate { why },
            (None, None) => SliceState::Nothing,
        }
    }

    /// The first thing by which the plate differs from what `of` was made from.
    fn difference(&self, of: &Prepared) -> Option<Message> {
        input::difference(&of.key, &self.now, &self.names)
    }

    /// Why a slice made from `of` is not up to date: the first difference, or else a new model that
    /// is still being worked out.
    fn stale(&self, of: &Prepared) -> Option<Message> {
        self.difference(of).or_else(|| {
            input::awaited(&of.key, &self.now, &self.names).map(|name| named(PENDING, name))
        })
    }

    /// The finished slice, when it fits the plate.
    fn current(&self) -> Option<&Arc<Made>> {
        self.made
            .as_ref()
            .filter(|made| self.stale(&made.prepared).is_none())
    }

    /// Takes in what the plate holds now. What was made ready from the same is kept, with its
    /// cutting plan.
    fn take_in(&mut self, mut now: Input) {
        if let Ok(ready) = &mut now.ready {
            let held = [
                self.run.as_ref().map(|run| &run.prepared),
                self.made.as_ref().map(|made| &made.prepared),
                self.now.ready.as_ref().ok(),
            ];
            if let Some(same) = held.into_iter().flatten().find(|of| of.key == ready.key) {
                *ready = Arc::clone(same);
            }
        }
        self.names.extend(now.names.clone());
        self.now = now;
        // A picture holds what it was drawn from, with its cutting plan.
        let current = [
            self.run.as_ref().map(|run| &run.prepared),
            self.made.as_ref().map(|made| &made.prepared),
            self.now.ready.as_ref().ok(),
        ];
        let fits = |of: &Arc<Prepared>| current.iter().flatten().any(|held| held.key == of.key);
        self.look.pictures.retain(|(of, _)| fits(of));
        self.look.near.retain(|(of, _)| fits(of));
    }

    fn cannot_save(&self, plate: ObjectId) -> Option<Refusal> {
        // Only a plate with a machine has an ending, filled in or not.
        if self.now.ending.is_none() {
            let why = message(NO_MACHINE);
            return Some(Refusal { why, fix: None });
        }
        if let Some(broken) = &self.now.broken {
            return Some(broken.clone());
        }
        let refusal = |why, fix| Some(Refusal { why, fix });
        if self.run.is_some() {
            return refusal(message(STILL_RUNNING), None);
        }
        let Some(made) = &self.made else {
            return refusal(message(NO_SLICE), Some(run_on(START, RUN, plate)));
        };
        if self.difference(&made.prepared).is_some() {
            return refusal(message(OUT_OF_DATE), Some(run_on(AGAIN, RUN, plate)));
        }
        if let Some(name) = input::awaited(&made.prepared.key, &self.now, &self.names) {
            return refusal(named(BUSY, name), None);
        }
        if self.now.ending.as_deref() == Some("") {
            return refusal(message(NO_ENDING), None);
        }
        self.now.incomplete.clone()
    }

    /// What the last slice was written with, when it is out of date.
    fn written_out_of_date(&self) -> Option<Written> {
        let made = self.made.as_ref()?;
        self.stale(&made.prepared)?;
        let written = made.written.lock().unwrap_or_else(PoisonError::into_inner);
        Some(written.clone())
    }

    /// What printing the last slice takes, and how long each of its layers takes.
    fn numbers(&self) -> (Option<SliceNumbers>, Vec<Option<LayerTime>>) {
        let (Some(made), Some(settings)) = (&self.made, &self.now.print) else {
            return (None, Vec::new());
        };
        let ml = resin_ml(&made.layers.facts, made.prepared.layer_mm);
        // A slice out of date shows what its file holds.
        let (print, complete, exposures) = match self.written_out_of_date() {
            Some(written) => (written.settings, written.complete, written.exposures),
            None => (
                settings.clone(),
                self.now.incomplete.is_none(),
                self.now.times.exposures.clone(),
            ),
        };
        let complete = complete.then(|| narrowed(&print).settings);
        let file_times = complete
            .as_ref()
            .map(|of| layer_timings(of, &made.layers.rows));
        let times = match (&complete, &file_times) {
            (Some(of), Some(file_times)) => {
                // The layers of the file are those of the plate without the skipped ones.
                let mut in_file = (0..).zip(file_times);
                (0..made.figures.len() as u32)
                    .map(|layer| {
                        let skipped = made
                            .repairs
                            .get(&layer)
                            .is_some_and(|repair| repair.skipped);
                        let (index, timing) = (!skipped).then(|| in_file.next()).flatten()?;
                        let darker = made.darker.get(layer as usize).into_iter().flatten();
                        let darker_s = exposures
                            .iter()
                            .skip(1)
                            .zip(darker)
                            .filter(|&(_, &there)| there)
                            .map(|(of, _)| of.seconds)
                            .collect();
                        Some(LayerTime {
                            darker_s,
                            time_s: timing.time_s,
                            exposure_s: of.exposure_of_layer_s(index),
                            added_s: timing.added_s.clone(),
                            moves: states_movement(&of.file).then(|| *of.moves_of_layer(index)),
                        })
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        let numbers = SliceNumbers {
            time_s: file_times.map(|layers| layers.iter().map(|layer| layer.time_s).sum()),
            at_least: print.file.format == Format::Sl1,
            resin_ml: ml,
            weight_g: (settings.density_g_ml > 0.0).then_some(ml * settings.density_g_ml),
            price: self.now.price_per_litre.map(|price| ml / 1000.0 * price),
            peel: peel(&made.figures, self.now.peel_limit_n),
        };
        (Some(numbers), times)
    }

    /// What a layer is looked at in: what is being sliced, else what was sliced, unless slicing
    /// was stopped, else the plate as it is.
    fn looked_at(&self) -> Option<Arc<Prepared>> {
        if let Some(run) = &self.run {
            return Some(Arc::clone(&run.prepared));
        }
        match (self.state(), &self.made) {
            (SliceState::Ready | SliceState::OutOfDate { .. }, Some(made)) => {
                Some(Arc::clone(&made.prepared))
            }
            _ => self.now.ready.clone().ok(),
        }
    }

    /// What the fixes of the slice changed on layer `layer` as `of` draws it.
    fn repair_of(&self, of: &Prepared, layer: u32) -> LayerRepair {
        let made = self.made.as_ref();
        made.filter(|made| made.prepared.key == of.key)
            .and_then(|made| made.repairs.get(&layer))
            .cloned()
            .unwrap_or_default()
    }

    /// The number that layer `layer` of the plate, as `of` draws it, has in the file: the layers
    /// the slice leaves out under it do not count.
    fn number_of(&self, of: &Prepared, layer: u32) -> u32 {
        let made = self.made.as_ref();
        let left_out = made
            .filter(|made| made.prepared.key == of.key)
            .map_or(0, |made| {
                let below = made.repairs.range(..layer);
                below.filter(|(_, repair)| repair.skipped).count() as u32
            });
        layer - left_out
    }

    /// Whether the picture `seen`, drawn from `of`, is what drawing its layer gives now.
    fn drawn_now(&self, of: &Prepared, seen: &SeenLayer) -> bool {
        // A layer left out below moves this one down in the file, where it may have one time.
        let later = if self.number_of(of, seen.index) < of.key.split_from {
            0
        } else {
            of.exposures.later_pictures()
        };
        seen.later.len() == later && seen.repair == self.repair_of(of, seen.index)
    }

    /// Marks the picture shown as old once the plate differs from what it was drawn from.
    fn mark_seen(&mut self) {
        let Some((prepared, _)) = &self.look.seen else {
            return;
        };
        let old = self.difference(prepared).is_some();
        if let Some((_, seen)) = &mut self.look.seen
            && seen.old != old
        {
            Arc::make_mut(seen).old = old;
        }
    }

    /// Shows the wanted picture when it is kept, else starts to draw it.
    fn draw_wanted(&mut self, pool: &Pool) {
        let Some((prepared, layer)) = &self.look.wanted else {
            return;
        };
        // A picture drawn before the slice was made lacks what its fixes changed.
        let kept = self.look.pictures.iter().find(|(of, seen)| {
            of.key == prepared.key && seen.index == *layer && self.drawn_now(of, seen)
        });
        if let Some((of, seen)) = kept {
            self.look.seen = Some((Arc::clone(of), Arc::clone(seen)));
            self.look.wanted = None;
            self.mark_seen();
            return;
        }
        if self.look.task.is_some() {
            return;
        }
        let (prepared, layer) = (Arc::clone(prepared), *layer);
        let repair = self.repair_of(&prepared, layer);
        let number = self.number_of(&prepared, layer);
        self.look.task = Some(pool.submit(Queue::LivePreview, "slice.look", move |task| {
            run::look(prepared, layer, number, repair, task)
        }));
    }

    /// The layer `offset` layers from the one shown; none below the plate or above the top.
    fn beside(&self, offset: i32) -> Option<u32> {
        let (prepared, seen) = self.look.seen.as_ref()?;
        let layer = seen.index.checked_add_signed(offset)?;
        (layer < prepared.layers).then_some(layer)
    }

    /// The picture of layer `layer` among `pictures`, drawn as the one shown is.
    fn drawn_as_seen<'a>(
        &self,
        mut pictures: impl Iterator<Item = &'a (Arc<Prepared>, Arc<SeenLayer>)>,
        layer: u32,
    ) -> Option<&'a (Arc<Prepared>, Arc<SeenLayer>)> {
        let (prepared, _) = self.look.seen.as_ref()?;
        pictures.find(|(of, seen)| {
            of.key == prepared.key && seen.index == layer && self.drawn_now(of, seen)
        })
    }

    /// Keeps the pictures of the layers asked for beside the one shown, and starts to draw the
    /// first that is missing. The layer shown comes first.
    fn draw_near(&mut self, pool: &Pool) {
        let wanted: Vec<u32> = self
            .look
            .offsets
            .iter()
            .filter_map(|&offset| self.beside(offset))
            .collect();
        let near: Vec<_> = wanted
            .iter()
            .filter_map(|&layer| {
                let held = self.drawn_as_seen(self.look.near.iter(), layer);
                held.or_else(|| self.drawn_as_seen(self.look.pictures.iter(), layer))
                    .map(|(of, seen)| (Arc::clone(of), Arc::clone(seen)))
            })
            .collect();
        self.look.near = near;
        if self.look.task.is_some() || self.look.near_task.is_some() {
            return;
        }
        let missing = wanted
            .into_iter()
            .find(|&layer| self.drawn_as_seen(self.look.near.iter(), layer).is_none());
        let (Some(layer), Some((prepared, _))) = (missing, &self.look.seen) else {
            return;
        };
        let repair = self.repair_of(prepared, layer);
        let number = self.number_of(prepared, layer);
        let prepared = Arc::clone(prepared);
        self.look.near_task = Some(pool.submit(Queue::LivePreview, "slice.look", move |task| {
            run::look(prepared, layer, number, repair, task)
        }));
    }

    /// Takes in a picture of a layer beside the one shown. True when the task had ended.
    fn take_near(&mut self, pool: &Pool) -> bool {
        let Some(end) = self.look.near_task.as_mut().and_then(Task::try_take) else {
            return false;
        };
        self.look.near_task = None;
        match end {
            TaskEnd::Done(Ok((prepared, seen))) => {
                self.look.near.push((prepared, Arc::new(seen)));
            }
            TaskEnd::Done(Err(Unplanned::Unreadable(error))) => {
                tracing::warn!(%error, "a layer could not be drawn");
                self.look.offsets.clear();
            }
            TaskEnd::Done(Err(Unplanned::Stopped)) | TaskEnd::Cancelled => {}
            TaskEnd::Panicked(text) => {
                tracing::error!(%text, "drawing a layer panicked");
                self.look.offsets.clear();
            }
        }
        self.draw_near(pool);
        true
    }

    /// Takes in a picture that has been drawn. True when the task had ended.
    fn take_picture(&mut self, pool: &Pool) -> bool {
        let Some(end) = self.look.task.as_mut().and_then(Task::try_take) else {
            return false;
        };
        self.look.task = None;
        match end {
            TaskEnd::Done(Ok((prepared, seen))) => {
                let seen = Arc::new(seen);
                // Shown though another layer may be wanted by now: the picture goes on changing
                // while the layers are dragged through.
                if self.look.wanted.is_some() {
                    self.look.seen = Some((Arc::clone(&prepared), Arc::clone(&seen)));
                    self.mark_seen();
                }
                self.look.pictures.push_back((prepared, seen));
                if self.look.pictures.len() > PICTURES_KEPT {
                    self.look.pictures.pop_front();
                }
            }
            TaskEnd::Done(Err(Unplanned::Unreadable(error))) => {
                tracing::warn!(%error, "a layer could not be drawn");
                self.look.wanted = None;
            }
            TaskEnd::Done(Err(Unplanned::Stopped)) | TaskEnd::Cancelled => self.look.wanted = None,
            TaskEnd::Panicked(text) => {
                tracing::error!(%text, "drawing a layer panicked");
                self.look.wanted = None;
            }
        }
        self.draw_wanted(pool);
        self.draw_near(pool);
        true
    }
}

impl Slices {
    /// No slices yet, with their files to go into `folder`.
    pub(crate) fn new(
        folder: PathBuf,
        meshes: Arc<MeshStore>,
        pictures: Option<Arc<dyn PlatePictures>>,
    ) -> SharedSlices {
        Arc::new(Mutex::new(Slices {
            folder,
            meshes,
            pictures,
            files: 0,
            plates: BTreeMap::new(),
        }))
    }

    /// Forgets every slice, for another project. Returns the jobs that slice the old one.
    pub(crate) fn clear(&mut self) -> Vec<JobId> {
        std::mem::take(&mut self.plates)
            .into_values()
            .filter_map(|plate| plate.run?.job)
            .collect()
    }

    /// Reads what every plate holds now. A run of a plate that has changed since it started
    /// stops; its job is returned to be cancelled.
    pub(crate) fn refresh(
        &mut self,
        document: &Document,
        evaluator: &Evaluator,
        facts: Facts<'_>,
        tools: &BTreeSet<ObjectId>,
    ) -> Vec<JobId> {
        let kind = KindId::parse(PLATE).expect("a built-in kind id is valid");
        let mut cancelled = Vec::new();
        let mut before = std::mem::take(&mut self.plates);
        for plate in document.objects_of_kind(&kind) {
            let id = plate.id();
            let now = input::read(document, evaluator, id, facts, &self.meshes, tools);
            let mut held = match before.remove(&id) {
                Some(mut held) => {
                    held.take_in(now);
                    held
                }
                None => PlateSlice::new(now),
            };
            held.lost = lost_edits(document, evaluator, held.now.names.keys());
            let why = held
                .run
                .as_ref()
                .and_then(|run| held.difference(&run.prepared));
            if let Some(why) = why {
                cancelled.extend(held.run.take().and_then(|run| run.job));
                held.stopped = Some(Some(why));
            }
            held.mark_seen();
            self.plates.insert(id, held);
        }
        cancelled.extend(before.into_values().filter_map(|plate| plate.run?.job));
        cancelled
    }

    /// Takes the run a command has just made as that of `job`. Returns the job of the run it
    /// replaces.
    pub(crate) fn started(&mut self, job: JobId) -> Option<JobId> {
        let held = self
            .plates
            .values_mut()
            .find(|held| held.starting.is_some())?;
        let mut run = held.starting.take()?;
        run.job = Some(job);
        held.stopped = None;
        held.run.replace(run)?.job
    }

    /// Takes in the runs whose job ended without a slice, and the pictures drawn. True when
    /// something changed.
    pub(crate) fn poll(&mut self, jobs: &Jobs, pool: &Pool) -> bool {
        let mut changed = false;
        for held in self.plates.values_mut() {
            if let Some(job) = held.run.as_ref().and_then(|run| run.job) {
                let state = jobs
                    .iter()
                    .find(|info| info.id == job)
                    .map(|info| &info.state);
                if state != Some(&JobState::Running) {
                    held.run = None;
                    held.stopped = Some(match state {
                        Some(JobState::Failed(why)) => Some(why.clone()),
                        _ => None,
                    });
                    changed = true;
                }
            }
            if let Some(old) = held.replaced.take() {
                // Its file of layers is large, and deleting it takes longer than a frame.
                pool.discard(old);
            }
            changed |= held.take_picture(pool);
            changed |= held.take_near(pool);
            changed |= held.poll_body(pool);
        }
        changed
    }

    /// Draws layer `layer` of `plate`, counted from 0, as a PNG picture whose longer side is
    /// `longest_side` dots; a layer above the top gives the top one. What is drawn is what
    /// [`Engine::look_at`] would show, apart from the view. `exposure` picks one picture of the
    /// layer: none the whole of it, 0 the first, `k` the later picture `k`.
    pub(crate) fn draw_picture(
        &self,
        pool: &Pool,
        plate: ObjectId,
        layer: u32,
        exposure: Option<u8>,
        longest_side: u32,
    ) -> Result<Task<Option<ExposurePicture>>, Message> {
        let (prepared, layer, number, repair) = self.to_draw(plate, layer)?;
        Ok(
            pool.submit(Queue::LivePreview, "slice.picture", move |task| {
                let (prepared, seen) = run::look(prepared, layer, number, repair, task).ok()?;
                // Where less time is drawn darker, the layer is lit once.
                let once = !prepared.exposures.shades.is_empty();
                // A file that lights a layer again leaves an empty picture out.
                let again = prepared.exposures.way == TimesWay::Again;
                let later: Vec<&LayerRuns> = seen
                    .later
                    .iter()
                    .filter(|picture| !once && (!again || picture.lit_px() > 0))
                    .collect();
                let runs = match exposure {
                    None | Some(0) => &seen.runs,
                    Some(k) => match later.get(usize::from(k) - 1) {
                        Some(&picture) => picture,
                        None => return Some(Err((layer, 1 + later.len()))),
                    },
                };
                let square = squared(runs, run::pixel_mm(&prepared), longest_side);
                let png = layer_png(&square, longest_side);
                // The PNG format puts the width and the height at these places.
                let side = |at: usize| {
                    u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]])
                };
                Some(Ok(Picture {
                    width: side(16),
                    height: side(20),
                    png,
                }))
            }),
        )
    }

    /// Measures on layer `layer` of `plate`, counted from 0: the distance from `from` to `to`, or
    /// without `to` the width of the wall at `from`. The places are millimetres on the plate as it
    /// is seen from above, from its front left corner.
    pub(crate) fn measure(
        &self,
        pool: &Pool,
        plate: ObjectId,
        layer: u32,
        from: [f64; 2],
        to: Option<[f64; 2]>,
    ) -> Result<Task<Option<Measured>>, Message> {
        let (prepared, layer, number, repair) = self.to_draw(plate, layer)?;
        Ok(
            pool.submit(Queue::LivePreview, "slice.measure", move |task| {
                vulcan_prof::scope!(crate::CMD, "slice.measure");
                let pixel_mm = run::pixel_mm(&prepared);
                let rows = f64::from(prepared.screen.pixels[1]);
                let pixel = |[x, y]: [f64; 2]| [x / pixel_mm[0], rows - y / pixel_mm[1]];
                if let Some(to) = to {
                    let distance = distance_mm(pixel(from), pixel(to), pixel_mm);
                    return Some(Measured::Distance(distance));
                }
                let mirrored = prepared.screen.mirrored;
                let (_, seen) = run::look(prepared, layer, number, repair, task).ok()?;
                let wall = wall_mm(&seen.runs, mirrored, pixel(from), pixel_mm);
                Some(Measured::Wall(wall))
            }),
        )
    }

    /// What draws layer `layer` of `plate`, or the top one above the top: the plate, the layer,
    /// its number in the file and what the fixes changed on it.
    fn to_draw(
        &self,
        plate: ObjectId,
        layer: u32,
    ) -> Result<(Arc<Prepared>, u32, u32, LayerRepair), Message> {
        let held = self.plates.get(&plate).ok_or_else(|| message(NOTHING))?;
        let prepared = held.looked_at().filter(|of| of.layers > 0).ok_or_else(|| {
            let refusal = held.now.ready.as_ref().err();
            refusal.map_or_else(|| message(NOTHING), |refusal| refusal.why.clone())
        })?;
        let layer = layer.min(prepared.layers - 1);
        let repair = held.repair_of(&prepared, layer);
        let number = held.number_of(&prepared, layer);
        Ok((prepared, layer, number, repair))
    }

    /// The models that stand where they cannot be printed, and the gaps and hard peels of the
    /// slices that fit their plates, as problems.
    pub(crate) fn problems(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        for (&plate, held) in &self.plates {
            for (model, name_of, stray) in &held.now.strays {
                problems.push(strayed(plate, *model, name_of, *stray));
            }
            for lost in &held.lost {
                let name_of = held.names.get(&lost.model).map_or("", String::as_str);
                problems.push(lost_support(
                    lost.model, name_of, lost.step, lost.item, lost.parts, lost.at,
                ));
            }
            let Some(made) = held.current() else {
                continue;
            };
            for gaps in &made.gaps {
                let name_of = held.names.get(&gaps.model).map_or("", String::as_str);
                let layers = gaps.layers.clone();
                problems.push(gaps_closed(gaps.model, name_of, gaps.count, layers));
            }
            if let Some(limit_n) = held.now.peel_limit_n
                && let Some(peel) = peel(&made.figures, Some(limit_n))
                && !peel.over.is_empty()
            {
                problems.push(peels_hard(peel.layer, peel.force_n, limit_n));
            }
        }
        problems
    }

    fn info(&self, plate: ObjectId) -> SliceInfo {
        let Some(held) = self.plates.get(&plate) else {
            return SliceInfo {
                state: SliceState::Nothing,
                layers: 0,
                layer_mm: 0.0,
                done: Vec::new(),
                job: None,
                beside: 0,
                cannot_slice: None,
                cannot_save: None,
                numbers: None,
                ending: None,
                tried: false,
                exposures: Vec::new(),
                way: TimesWay::One,
                slice_exposures: Vec::new(),
                slice_names: BTreeMap::new(),
                slice_way: TimesWay::One,
                lost_times: Vec::new(),
                same_times: Vec::new(),
                supports_same: false,
                left_out: Vec::new(),
                not_used: Vec::new(),
                gaps: Vec::new(),
                stands: Arc::default(),
                figures: Arc::default(),
                figures_layer_mm: 0.0,
                volume: None,
                repaired: RepairSum::default(),
                times: Arc::default(),
                pictures: Arc::default(),
            };
        };
        let state = held.state();
        let looked = held.looked_at();
        // Whether the layer on show is one of the last slice.
        let shows_made = held
            .made
            .as_ref()
            .zip(looked.as_ref())
            .is_some_and(|(made, of)| Arc::ptr_eq(&made.prepared, of));
        let way = held
            .now
            .print
            .as_ref()
            .map_or(TimesWay::One, |print| print.exposures.way);
        let written = held.written_out_of_date().filter(|_| shows_made);
        let (slice_exposures, slice_way) = match written {
            Some(written) => (written.exposures, written.settings.exposures.way),
            None => (held.now.times.exposures.clone(), way),
        };
        let (layers, layer_mm) = looked.map_or((0, 0.0), |of| (of.layers, of.layer_mm));
        let done = match (&held.run, &state) {
            (Some(run), _) => run.done.load(Ordering::Relaxed),
            (None, SliceState::Ready | SliceState::OutOfDate { .. }) => layers,
            _ => 0,
        };
        let slice_names = slice_exposures
            .iter()
            .flat_map(|exposure| &exposure.models)
            .filter_map(|id| Some((*id, held.names.get(id)?.clone())))
            .collect();
        let mut left_out = held
            .now
            .print
            .as_ref()
            .map_or_else(Vec::new, names_left_out);
        if held.now.times.supports_same {
            left_out.insert(0, name("support_exposure"));
        }
        let not_used = held
            .now
            .print
            .as_ref()
            .map_or_else(Vec::new, names_not_used);
        let (numbers, times) = held.numbers();
        SliceInfo {
            layers,
            layer_mm,
            done: Some(0..done)
                .filter(|done| !done.is_empty())
                .into_iter()
                .collect(),
            job: held.run.as_ref().and_then(|run| run.job),
            beside: held.now.beside.len(),
            cannot_slice: held
                .now
                .ready
                .as_ref()
                .err()
                .map(|refusal| (**refusal).clone()),
            cannot_save: held.cannot_save(plate),
            numbers,
            ending: held.now.ending.clone(),
            tried: held.now.tried,
            exposures: held.now.times.exposures.clone(),
            way,
            slice_exposures,
            slice_way,
            lost_times: held.now.times.lost.clone(),
            same_times: held.now.times.same.clone(),
            supports_same: held.now.times.supports_same,
            slice_names,
            left_out,
            not_used,
            gaps: held
                .current()
                .map_or_else(Vec::new, |made| made.gaps.clone()),
            stands: held
                .made
                .as_ref()
                .map_or_else(Arc::default, |made| Arc::clone(&made.stands)),
            figures: held
                .made
                .as_ref()
                .map_or_else(Arc::default, |made| Arc::clone(&made.figures)),
            volume: held.made.as_ref().map(|made| Arc::clone(&made.volume)),
            figures_layer_mm: held
                .made
                .as_ref()
                .map_or(0.0, |made| made.prepared.layer_mm),
            repaired: held
                .made
                .as_ref()
                .map_or_else(RepairSum::default, |made| made.repaired),
            times: Arc::new(times),
            pictures: held
                .made
                .as_ref()
                .map_or_else(Arc::default, |made| Arc::clone(&made.pictures)),
            state,
        }
    }
}

impl Engine {
    /// The hand edits of the models on the plates that lost their place.
    pub fn lost_edits(&self) -> Vec<LostEdit> {
        let slices = lock(&self.slices);
        let plates = slices.plates.values();
        plates.flat_map(|held| held.lost.iter().copied()).collect()
    }

    /// The layer height of what the layer views of `plate` show, millimetres; 0 while there is
    /// nothing to show.
    pub(crate) fn shown_layer_mm(&self, plate: ObjectId) -> f64 {
        let slices = lock(&self.slices);
        let looked = slices.plates.get(&plate).and_then(PlateSlice::looked_at);
        looked.map_or(0.0, |of| of.layer_mm)
    }

    /// What is known about the slice of `plate`.
    pub fn slice(&self, plate: ObjectId) -> SliceInfo {
        lock(&self.slices).info(plate)
    }

    /// The picture of all layers of the last slice of `plate`; none before it is sliced.
    pub fn all_layers(&self, plate: ObjectId) -> Option<Arc<AllLayers>> {
        let slices = lock(&self.slices);
        let made = slices.plates.get(&plate)?.made.as_ref()?;
        Some(Arc::clone(&made.all_layers))
    }

    /// Asks for the picture of layer `layer` of `plate`, counted from 0; a layer above the top
    /// gives the top one. `pump` takes it in when it is drawn.
    pub fn look_at(&mut self, plate: ObjectId, layer: u32) {
        let mut slices = lock(&self.slices);
        let Some(held) = slices.plates.get_mut(&plate) else {
            return;
        };
        held.look.wanted = held.looked_at().filter(|of| of.layers > 0).map(|of| {
            let layer = layer.min(of.layers - 1);
            (of, layer)
        });
        held.draw_wanted(&self.pool);
        held.draw_near(&self.pool);
    }

    /// The last picture of a layer of `plate` that was asked for and is drawn.
    pub fn seen_layer(&self, plate: ObjectId) -> Option<Arc<SeenLayer>> {
        let slices = lock(&self.slices);
        let (_, seen) = slices.plates.get(&plate)?.look.seen.as_ref()?;
        Some(Arc::clone(seen))
    }

    /// Asks for the pictures of the layers `offsets` layers above the one of
    /// [`Engine::seen_layer`] of `plate`, below it where negative; the first seven are kept. They
    /// follow the layer looked at until other offsets are asked for, and none ends it.
    pub fn look_near(&mut self, plate: ObjectId, offsets: &[i32]) {
        let mut slices = lock(&self.slices);
        let Some(held) = slices.plates.get_mut(&plate) else {
            return;
        };
        held.look.offsets = offsets.iter().copied().take(NEAR_KEPT).collect();
        held.draw_near(&self.pool);
    }

    /// The picture of the layer `offset` layers from the one of [`Engine::seen_layer`], when
    /// [`Engine::look_near`] asked for it and it is drawn.
    pub fn seen_near(&self, plate: ObjectId, offset: i32) -> Option<Arc<SeenLayer>> {
        let slices = lock(&self.slices);
        let held = slices.plates.get(&plate)?;
        let layer = held.beside(offset)?;
        let (_, seen) = held.drawn_as_seen(held.look.near.iter(), layer)?;
        Some(Arc::clone(seen))
    }
}

/// Registers the `slice` commands.
pub(crate) struct SliceMod {
    /// The slices of the open project.
    pub(crate) slices: SharedSlices,
}

impl Mod for SliceMod {
    fn namespace(&self) -> &str {
        "slice"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        register_messages(registrar, &TEXTS)?;
        let plate = || {
            let ty = ParamType::Ref {
                kinds: vec![KindId::parse(PLATE).expect("a built-in kind id is valid")],
                optional: true,
            };
            ParamDef {
                name: name("plate"),
                label: "Plate".to_owned(),
                ty,
                default: Some(Value::Ref(None)),
                help: "Empty for the first plate.".to_owned(),
            }
        };
        let chord = |text| KeyChord::parse(text).expect("a built-in shortcut is valid");
        let slices = Arc::clone(&self.slices);
        let command = CommandDef::job(command_id(RUN), "Slice", move |_, params| {
            run::start(&slices, params)
        });
        registrar.command(
            command
                .with_params(schema(vec![plate()]))
                .with_shortcut(chord("Mod+R")),
        )?;
        let path = ParamDef {
            name: name("path"),
            label: "File".to_owned(),
            ty: ParamType::FilePath {
                save: true,
                extensions: file_endings().into_iter().map(str::to_owned).collect(),
            },
            default: None,
            help: "The file. An existing file is overwritten.".to_owned(),
        };
        let lost_edits = ParamDef {
            name: name("lost_edits"),
            label: "Lost hand edits".to_owned(),
            ty: ParamType::Int {
                min: 0,
                max: i64::MAX,
            },
            default: Some(Value::Int(0)),
            help: "How many hand edits of the plate may be left out of the file, as they lost \
                   their place."
                .to_owned(),
        };
        let slices = Arc::clone(&self.slices);
        let command = CommandDef::job(command_id(SAVE), "Save print", move |_, params| {
            save::start(&slices, params)
        });
        registrar.command(
            command
                .with_params(schema(vec![plate(), path, lost_edits]))
                .with_shortcut(chord("Mod+Shift+E")),
        )
    }
}

/// The plate a run of a slice command names, or else the first one.
fn plate_in(slices: &Slices, params: &ParamValues) -> Option<ObjectId> {
    match params.get(&name("plate")) {
        Some(&Value::Ref(Some(plate))) => Some(plate),
        _ => slices.plates.keys().next().copied(),
    }
}
