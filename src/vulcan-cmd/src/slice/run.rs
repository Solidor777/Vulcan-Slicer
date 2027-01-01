// SPDX-License-Identifier: AGPL-3.0-only
//! Cutting, drawing and packing the layers of a plate: all of them as a job, or one to look at.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use vulcan_geom::outlines::{CutPlan, Outlines};
use vulcan_graph::{ObjectId, ParamValues};
use vulcan_resin::checks::{Cured, Grip, LayerFigure, cure};
use vulcan_resin::print::{LayerFile, PackedLayer, PrintError, pack};
use vulcan_resin::raster::{LayerRuns, Rings, Screen, draw, later_picture};
use vulcan_resin::repair::{LayerRepair, Repaired, Repairer, apply, apply_later};
use vulcan_task::{Cancelled, Queue, TaskContext};

use super::input::{Prepared, Unplanned};
use super::save::preview_pictures;
use super::{
    ALL_LAYERS_SIDE, AllLayers, LayerGaps, LayerPath, Made, NOTHING, RepairSum, Running, SeenLayer,
    SharedSlices, Stand, Written, darker_parts, lock, plate_in, square_greys,
};
use crate::command::plain;
use crate::problems::message;
use crate::{CommandError, JobFinish, JobKind, JobWork};

/// How many layers are drawn on the workers before the fixes read them in order; it bounds the
/// drawn layers held at once.
const BATCH: usize = 64;

/// What drawing a layer to look at gives: the plate it was drawn from and the picture.
pub(super) type Looked = Result<(Arc<Prepared>, SeenLayer), Unplanned>;

/// Draws layer `layer` of `prepared`, which is layer `number` of the file, changed as `repair`
/// says.
pub(super) fn look(
    prepared: Arc<Prepared>,
    layer: u32,
    number: u32,
    repair: LayerRepair,
    task: &TaskContext,
) -> Looked {
    let plan = prepared.plan(task)?;
    task.check()?;
    let DrawnLayer {
        runs,
        mut later,
        models,
        ..
    } = drawn(&prepared, &plan, layer);
    if number < prepared.key.split_from {
        later.clear();
    }
    let runs = apply(&runs, &repair);
    let later = apply_later(&later, &repair);
    let [across, along] = pixel_mm(&prepared);
    let pixel_mm2 = across * along;
    let seen = SeenLayer {
        index: layer,
        z_mm: (f64::from(layer) + 0.5) * prepared.layer_mm,
        area_mm2: runs.area_px() * pixel_mm2,
        runs,
        later,
        models,
        repair,
        old: false,
    };
    Ok((prepared, seen))
}

/// The width and depth of one pixel of the screen, millimetres.
pub(super) fn pixel_mm(prepared: &Prepared) -> [f64; 2] {
    let [width, depth] = prepared.screen.size_mm;
    let [across, along] = prepared.screen.pixels;
    [width / f64::from(across), depth / f64::from(along)]
}

/// For each model that stands on the plate by itself, what it and the models attached to it cover
/// of a layer, mm^2.
type Areas = BTreeMap<ObjectId, f64>;

/// One layer as its shapes make it.
pub(super) struct DrawnLayer {
    /// All the pixels of the layer.
    pub(super) runs: LayerRuns,
    /// The later pictures, each the pixels of `runs` that are lit longer; none on a layer with
    /// one time.
    later: Vec<LayerRuns>,
    /// The models that have an outline on the layer.
    models: BTreeSet<ObjectId>,
    /// The gaps closed in the outlines of each model.
    gaps: BTreeMap<ObjectId, usize>,
    /// Left empty where one model stands on the plate, whose area is that of the layer.
    areas: Areas,
}

/// Draws layer `layer`.
pub(super) fn drawn(prepared: &Prepared, plan: &CutPlan, layer: u32) -> DrawnLayer {
    vulcan_prof::scope!(crate::CMD, "slice.draw");
    let cuts = cuts_of(prepared, plan, layer);
    let mut gaps: BTreeMap<ObjectId, usize> = BTreeMap::new();
    for cut in &cuts {
        let mut here: BTreeMap<ObjectId, usize> = BTreeMap::new();
        for gap in &cut.closed_gaps {
            *here
                .entry(prepared.owners[gap.solid][gap.place])
                .or_default() += 1;
        }
        for (model, count) in here {
            let most = gaps.entry(model).or_default();
            *most = count.max(*most);
        }
    }
    let mut areas = Areas::new();
    let several = prepared
        .stands_on
        .values()
        .any(|on| Some(on) != prepared.stands_on.values().next());
    if several {
        for cut in &cuts {
            for (owners, area_mm2) in prepared.owners.iter().zip(&cut.areas_mm2) {
                for model in owners {
                    let on = prepared.stands_on[model];
                    *areas.entry(on).or_default() += area_mm2 / f64::from(prepared.cuts);
                }
            }
        }
    }
    let models = cuts
        .iter()
        .flat_map(|cut| &cut.ring_parts)
        .map(|part| part.map(|number| number as usize))
        .filter(|&[solid, place]| !prepared.supports[solid][place])
        .map(|[solid, place]| prepared.owners[solid][place])
        .collect();
    let runs = picture(prepared, &cuts);
    let later = later_pictures(prepared, &cuts, layer, &runs);
    DrawnLayer {
        runs,
        later,
        models,
        gaps,
        areas,
    }
}

/// The outlines of the cuts of layer `layer`.
fn cuts_of(prepared: &Prepared, plan: &CutPlan, layer: u32) -> Vec<Outlines> {
    let first = (layer * prepared.cuts) as usize;
    (first..first + prepared.cuts as usize)
        .map(|cut| plan.outlines(cut))
        .collect()
}

/// All the pixels of layer `layer`, without its later pictures and figures.
pub(super) fn whole_layer(prepared: &Prepared, plan: &CutPlan, layer: u32) -> LayerRuns {
    vulcan_prof::scope!(crate::CMD, "slice.draw");
    picture(prepared, &cuts_of(prepared, plan, layer))
}

/// The pixels inside the outlines of `cuts`, the cuts of one layer.
fn picture(prepared: &Prepared, cuts: &[Outlines]) -> LayerRuns {
    let rings: Vec<Rings<'_>> = cuts
        .iter()
        .map(|cut| Rings {
            points: &cut.points,
            ring_ends: &cut.ring_ends,
        })
        .collect();
    draw(&rings, &prepared.screen, &prepared.edges)
}

/// The later pictures of layer `layer`, whose cuts are `cuts` and whose pixels are `whole`.
fn later_pictures(
    prepared: &Prepared,
    cuts: &[Outlines],
    layer: u32,
    whole: &LayerRuns,
) -> Vec<LayerRuns> {
    let ranks = &prepared.key.ranks;
    if ranks.is_empty() || layer < prepared.key.split_from {
        return Vec::new();
    }
    // The places that `keep` is true for, told whether one is a support and its rank, alone.
    let alone = |keep: &dyn Fn(bool, u8) -> bool| {
        let kept: Vec<Outlines> = cuts
            .iter()
            .map(|cut| {
                cut.only(|solid, place| keep(prepared.supports[solid][place], ranks[solid][place]))
            })
            .collect();
        picture(prepared, &kept)
    };
    let models = alone(&|support, _| !support);
    (1..)
        .take(prepared.exposures.later_pictures())
        .map(|k: u8| {
            let models_more = alone(&|support, rank| !support && rank >= k);
            let supports_more = alone(&|support, rank| support && rank >= k);
            later_picture(whole, &models, &models_more, &supports_more)
        })
        .collect()
}

/// The job that slices the plate the run names.
pub(super) fn start(slices: &SharedSlices, params: &ParamValues) -> Result<JobWork, CommandError> {
    let mut held = lock(slices);
    let nothing = || CommandError::Failed(message(NOTHING));
    let plate = plate_in(&held, params).ok_or_else(nothing)?;
    held.files += 1;
    let path = held.folder.join(format!("plate-{}.layers", held.files));
    let plate_slice = held.plates.get_mut(&plate).ok_or_else(nothing)?;
    let prepared = match &plate_slice.now.ready {
        Ok(prepared) => Arc::clone(prepared),
        Err(refusal) => return Err(CommandError::Failed(refusal.why.clone())),
    };
    let done = Arc::new(AtomicU32::new(0));
    // What the pictures of the print file are drawn from, as saving draws them.
    let bodies = plate_slice.now.bodies.clone();
    let plate_mm = plate_slice.now.plate_mm;
    let settings = plate_slice.now.print.clone().ok_or_else(nothing)?;
    let written = Written::of(&settings, &plate_slice.now);
    let pictures = held.pictures.clone();
    let meshes = Arc::clone(&held.meshes);
    let plate_slice = held.plates.get_mut(&plate).ok_or_else(nothing)?;
    plate_slice.starting = Some(Running {
        job: None,
        prepared: Arc::clone(&prepared),
        done: Arc::clone(&done),
    });
    let slices = Arc::clone(slices);
    Ok(JobWork {
        kind: JobKind::Export,
        queue: Queue::Slicing,
        parts: Vec::new(),
        work: Box::new(move |_, task| {
            let mut made = slice(prepared, written, path, &done, task)?;
            if let Some(pictures) = &pictures {
                made.pictures = Arc::new(preview_pictures(
                    Some(&**pictures),
                    &bodies,
                    plate_mm,
                    &settings.file,
                    &meshes,
                )?);
            }
            let finish: JobFinish = Box::new(move |_| {
                let mut held = lock(&slices);
                if let Some(plate) = held.plates.get_mut(&plate)
                    && plate
                        .run
                        .as_ref()
                        .is_some_and(|run| Arc::ptr_eq(&run.done, &done))
                {
                    plate.run = None;
                    plate.replaced = plate.made.replace(Arc::new(made));
                }
                Ok(())
            });
            Ok(finish)
        }),
    })
}

/// One layer as a worker hands it to the file.
struct Drawn {
    /// None for a layer that is left out of the file.
    packed: Option<PackedLayer>,
    gaps: BTreeMap<ObjectId, usize>,
    areas: Areas,
    figure: LayerFigure,
    cured: Cured,
    /// As [`Made::darker`] holds it for the layer.
    darker: Vec<bool>,
}

/// As [`Made::darker`] holds it for a layer of `prepared` with the pictures `runs` and `later`.
fn darker(prepared: &Prepared, runs: &LayerRuns, later: &[LayerRuns]) -> Vec<bool> {
    if prepared.exposures.shades.is_empty() {
        return Vec::new();
    }
    darker_parts(runs, later).collect()
}

/// How many of the layers of a slice cure each square of the screen, counted as they are drawn.
struct Coverage {
    size: [u32; 2],
    counts: Vec<AtomicU32>,
    /// The longer side of the squares, in squares.
    side: u32,
    /// The box round what the layers cure, as the screen draws it: left, top, right and bottom.
    lit: [AtomicU32; 4],
}

impl Coverage {
    fn new(prepared: &Prepared) -> Coverage {
        let [across, along] = prepared.screen.pixels;
        let side = across.max(along).min(ALL_LAYERS_SIDE);
        let blank = LayerRuns::from_runs(across, along, []);
        let (size, _) = square_greys(&blank, pixel_mm(prepared), side);
        let squares = size[0] as usize * size[1] as usize;
        Coverage {
            size,
            counts: std::iter::repeat_with(AtomicU32::default)
                .take(squares)
                .collect(),
            side,
            lit: [u32::MAX, u32::MAX, 0, 0].map(AtomicU32::new),
        }
    }

    /// Counts the squares that the layer `runs` of `prepared` cures.
    fn add(&self, prepared: &Prepared, runs: &LayerRuns) {
        vulcan_prof::scope!(crate::CMD, "slice.cover");
        if let Some([[x0, y0], [x1, y1]]) = runs.lit_bounds() {
            let [left, top, right, bottom] = &self.lit;
            left.fetch_min(x0, Ordering::Relaxed);
            top.fetch_min(y0, Ordering::Relaxed);
            right.fetch_max(x1, Ordering::Relaxed);
            bottom.fetch_max(y1, Ordering::Relaxed);
        }
        let (_, greys) = square_greys(runs, pixel_mm(prepared), self.side);
        for (count, grey) in self.counts.iter().zip(greys) {
            if grey > 0 {
                count.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// The picture of `layers` layers, turned back where the screen is mirrored.
    fn picture(self, layers: u32, screen: &Screen) -> AllLayers {
        let mirrored = screen.mirrored;
        let [mut left, top, mut right, bottom] = self.lit.map(AtomicU32::into_inner);
        let cures = left < right;
        if mirrored && cures {
            [left, right] = [screen.pixels[0] - right, screen.pixels[0] - left];
        }
        let layers = u64::from(layers.max(1));
        let mut share: Vec<u8> = self
            .counts
            .into_iter()
            .map(|count| {
                let count = u64::from(count.into_inner());
                ((count * 255 + layers / 2) / layers) as u8
            })
            .collect();
        if mirrored {
            for row in share.chunks_exact_mut(self.size[0] as usize) {
                row.reverse();
            }
        }
        AllLayers {
            size: self.size,
            share,
            lit: cures.then_some([[left, top], [right, bottom]]),
        }
    }
}

/// The file of layers as it grows: layers go in from the bottom, early ones wait.
struct Writer {
    file: LayerFile,
    waiting: BTreeMap<u32, Drawn>,
    next: u32,
    fault: Option<PrintError>,
    gaps: BTreeMap<ObjectId, LayerGaps>,
    stands: BTreeMap<ObjectId, Stand>,
    /// The figure of each layer taken in.
    figures: Vec<LayerFigure>,
    /// Where the layers taken in are pulled.
    grip: Grip,
    /// As [`Made::darker`] holds it, for each layer taken in.
    darker: Vec<Vec<bool>>,
}

impl Writer {
    /// Takes layer `layer` and writes every layer whose turn has come.
    fn take(&mut self, layer: u32, drawn: Drawn) {
        self.waiting.insert(layer, drawn);
        while self.fault.is_none()
            && let Some(drawn) = self.waiting.remove(&self.next)
        {
            self.fault = drawn.packed.and_then(|packed| self.file.add(packed).err());
            self.figures.push(drawn.figure);
            self.darker.push(drawn.darker);
            {
                vulcan_prof::scope!(crate::CMD, "slice.grip");
                self.grip.push(drawn.cured);
            }
            for (model, area_mm2) in drawn.areas {
                let held = self.stands.entry(model).or_insert(Stand {
                    model,
                    contact_mm2: 0.0,
                    largest_mm2: 0.0,
                });
                if self.next == 0 {
                    held.contact_mm2 = area_mm2;
                }
                held.largest_mm2 = held.largest_mm2.max(area_mm2);
            }
            for (model, count) in drawn.gaps {
                let held = self.gaps.entry(model).or_insert(LayerGaps {
                    model,
                    count,
                    layers: self.next..self.next + 1,
                });
                held.count = held.count.max(count);
                held.layers.end = self.next + 1;
            }
            self.next += 1;
        }
    }
}

/// What `runs`, a layer of `prepared`, cures.
fn measure(prepared: &Prepared, runs: &LayerRuns) -> Cured {
    cure(runs, prepared.screen.pixels, pixel_mm(prepared))
}

fn figure(prepared: &Prepared, runs: &LayerRuns) -> (LayerFigure, Cured) {
    vulcan_prof::scope!(crate::CMD, "slice.measure");
    let cured = measure(prepared, runs);
    (cured.figure(), cured)
}

fn packed(prepared: &Prepared, runs: &LayerRuns, later: &[LayerRuns]) -> PackedLayer {
    vulcan_prof::scope!(crate::CMD, "slice.pack");
    let exposures = &prepared.exposures;
    pack(runs, later, exposures, &prepared.screen, &prepared.file)
}

/// Draws every layer and writes it, each on the worker that drew it.
fn write_as_drawn(
    prepared: &Prepared,
    plan: &CutPlan,
    writer: &Mutex<Writer>,
    coverage: &Coverage,
    done: &AtomicU32,
    task: &TaskContext,
) -> Result<(), Cancelled> {
    let layers: Vec<u32> = (0..prepared.layers).collect();
    task.map_chunks(&layers, 1, |_, chunk| {
        let writing = || writer.lock().unwrap_or_else(PoisonError::into_inner);
        for &layer in chunk {
            if writing().fault.is_some() {
                return;
            }
            let DrawnLayer {
                runs,
                later,
                gaps,
                areas,
                ..
            } = drawn(prepared, plan, layer);
            let darker = darker(prepared, &runs, &later);
            let (figure, cured) = figure(prepared, &runs);
            let packed = Some(packed(prepared, &runs, &later));
            coverage.add(prepared, &runs);
            let mut writer = writing();
            let drawn = Drawn {
                packed,
                gaps,
                areas,
                figure,
                cured,
                darker,
            };
            writer.take(layer, drawn);
            done.store(writer.next, Ordering::Relaxed);
            task.set_progress(writer.next as f32 / prepared.layers as f32);
        }
    })?;
    Ok(())
}

/// Draws the layers in batches, mends them in order from the bottom and writes what is left of
/// them. Gives what was changed, by layer.
fn write_repaired(
    prepared: &Prepared,
    plan: &CutPlan,
    writer: &Mutex<Writer>,
    coverage: &Coverage,
    done: &AtomicU32,
    task: &TaskContext,
) -> Result<BTreeMap<u32, LayerRepair>, Cancelled> {
    let settings = prepared.key.repairs;
    // Only joining and removing read the pieces of a layer.
    let reads_pieces = settings.speck_mm2 > 0.0 || settings.join_layers > 0;
    let mut repairer = Repairer::new(settings);
    let mut repairs = BTreeMap::new();
    // The closed gaps and the areas of the layers the repairer holds, from the lowest up.
    let mut held_gaps = VecDeque::new();
    // The number in the file of the next layer that is written.
    let mut index = 0;
    let mut write = |ready: Vec<Repaired>,
                     held_gaps: &mut VecDeque<(BTreeMap<ObjectId, usize>, Areas)>|
     -> Result<(), Cancelled> {
        let numbered: Vec<(Option<u32>, Repaired)> = ready
            .into_iter()
            .map(|mut layer| {
                let number = (!layer.repair.skipped).then_some(index);
                index += u32::from(number.is_some());
                if number.is_some_and(|number| number < prepared.key.split_from) {
                    layer.later.clear();
                }
                (number, layer)
            })
            .collect();
        let made: Vec<((LayerFigure, Cured), Option<PackedLayer>)> = task
            .map_chunks(&numbered, 1, |_, chunk| {
                let made = chunk.iter().map(|(number, layer)| {
                    let packed = number.map(|_| packed(prepared, &layer.runs, &layer.later));
                    if number.is_some() {
                        coverage.add(prepared, &layer.runs);
                    }
                    (figure(prepared, &layer.runs), packed)
                });
                made.collect::<Vec<_>>()
            })?
            .into_iter()
            .flatten()
            .collect();
        let mut writer = writer.lock().unwrap_or_else(PoisonError::into_inner);
        for ((_, layer), ((figure, cured), packed)) in numbered.into_iter().zip(made) {
            let (gaps, areas) = held_gaps.pop_front().unwrap_or_default();
            let drawn = Drawn {
                packed,
                gaps,
                areas,
                figure,
                cured,
                darker: darker(prepared, &layer.runs, &layer.later),
            };
            writer.take(layer.layer, drawn);
            if layer.repair != LayerRepair::default() {
                repairs.insert(layer.layer, layer.repair);
            }
        }
        done.store(writer.next, Ordering::Relaxed);
        task.set_progress(writer.next as f32 / prepared.layers as f32);
        Ok(())
    };
    let layers: Vec<u32> = (0..prepared.layers).collect();
    for batch in layers.chunks(BATCH) {
        if writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fault
            .is_some()
        {
            break;
        }
        let cured: Vec<_> = task
            .map_chunks(batch, 1, |_, chunk| {
                let cured = chunk.iter().map(|&layer| {
                    let DrawnLayer {
                        runs,
                        later,
                        gaps,
                        areas,
                        ..
                    } = drawn(prepared, plan, layer);
                    let pieces = reads_pieces.then(|| measure(prepared, &runs));
                    (runs, later, pieces, (gaps, areas))
                });
                cured.collect::<Vec<_>>()
            })?
            .into_iter()
            .flatten()
            .collect();
        let mut ready = Vec::new();
        for (runs, later, pieces, gaps) in cured {
            task.check()?;
            held_gaps.push_back(gaps);
            vulcan_prof::scope!(crate::CMD, "slice.repair");
            ready.extend(repairer.push(runs, pieces, later));
        }
        write(ready, &mut held_gaps)?;
    }
    write(repairer.finish(), &mut held_gaps)?;
    Ok(repairs)
}

/// What the changes `repairs`, by layer, add up to.
fn sum(repairs: &BTreeMap<u32, LayerRepair>) -> RepairSum {
    RepairSum {
        specks: repairs.values().map(|repair| repair.specks).sum(),
        joins: repairs.values().map(|repair| repair.joins).sum(),
        skipped: repairs.values().filter(|repair| repair.skipped).count() as u32,
        first: repairs.keys().next().copied(),
    }
}

/// Slices every layer of `prepared` into the file `path`, counting those written in `done`.
fn slice(
    prepared: Arc<Prepared>,
    written: Written,
    path: PathBuf,
    done: &AtomicU32,
    task: &TaskContext,
) -> Result<Made, CommandError> {
    let stopped = |_: Cancelled| CommandError::Failed(plain("Slicing was stopped.".to_owned()));
    let failed = |error: PrintError| CommandError::Failed(plain(error.to_string()));
    let plan = prepared.plan(task).map_err(|unplanned| match unplanned {
        Unplanned::Stopped => stopped(Cancelled),
        Unplanned::Unreadable(error) => {
            CommandError::Failed(plain(format!("Could not slice: {error}.")))
        }
    })?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|error| CommandError::Failed(plain(format!("Could not slice: {error}."))))?;
    }
    // Declared before the file, so that the file is closed when the guard deletes it.
    let guard = LayerPath(path.clone());
    let writer = Mutex::new(Writer {
        file: LayerFile::create(&path).map_err(failed)?,
        waiting: BTreeMap::new(),
        next: 0,
        fault: None,
        gaps: BTreeMap::new(),
        stands: BTreeMap::new(),
        figures: Vec::new(),
        darker: Vec::new(),
        grip: Grip::new(
            prepared.screen.size_mm,
            pixel_mm(&prepared),
            prepared.screen.mirrored,
            prepared.layer_mm,
            prepared.layers,
        ),
    });
    let coverage = Coverage::new(&prepared);
    let repairs = if prepared.key.repairs.is_off() {
        write_as_drawn(&prepared, &plan, &writer, &coverage, done, task).map_err(stopped)?;
        BTreeMap::new()
    } else {
        write_repaired(&prepared, &plan, &writer, &coverage, done, task).map_err(stopped)?
    };
    let writer = writer.into_inner().unwrap_or_else(PoisonError::into_inner);
    if let Some(fault) = writer.fault {
        return Err(failed(fault));
    }
    let repaired = sum(&repairs);
    let printed = prepared.layers - repaired.skipped;
    Ok(Made {
        layers: writer.file.finish().map_err(failed)?,
        gaps: writer.gaps.into_values().collect(),
        stands: Arc::new(writer.stands.into_values().collect()),
        figures: Arc::new(writer.figures),
        volume: Arc::new(writer.grip.finish()),
        darker: writer.darker,
        all_layers: Arc::new(coverage.picture(printed, &prepared.screen)),
        pictures: Arc::default(),
        written: Mutex::new(written),
        repaired,
        repairs,
        prepared,
        _file: guard,
    })
}
