// SPDX-License-Identifier: AGPL-3.0-only
//! Cutting, drawing and packing the layers of a plate: all of them as a job, or one to look at.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use vulcan_geom::outlines::{CutPlan, Outlines};
use vulcan_graph::{ObjectId, ParamValues};
use vulcan_resin::print::{LayerFile, PackedLayer, PrintError, pack};
use vulcan_resin::raster::{LayerRuns, Rings, draw};
use vulcan_task::{Cancelled, Queue, TaskContext};

use super::input::Prepared;
use super::{
    LayerGaps, LayerPath, Made, NOTHING, Running, SeenLayer, SharedSlices, lock, message, plate_in,
};
use crate::command::plain;
use crate::{CommandError, JobFinish, JobKind, JobWork};

/// What drawing a layer to look at gives: the plate it was drawn from, its plan and the picture.
pub(super) type Looked = Result<(Arc<Prepared>, Arc<CutPlan>, SeenLayer), Cancelled>;

/// Draws layer `layer` of `prepared`, with `plan` when it has been made already.
pub(super) fn look(
    prepared: Arc<Prepared>,
    plan: Option<Arc<CutPlan>>,
    layer: u32,
    task: &TaskContext,
) -> Looked {
    let plan = match plan {
        Some(plan) => plan,
        None => Arc::new(planned(&prepared, task)?),
    };
    task.check()?;
    let (runs, _) = drawn(&prepared, &plan, layer);
    let [width, depth] = prepared.screen.size_mm;
    let [across, along] = prepared.screen.pixels;
    let pixel_mm2 = (width / f64::from(across)) * (depth / f64::from(along));
    let seen = SeenLayer {
        index: layer,
        z_mm: (f64::from(layer) + 0.5) * prepared.layer_mm,
        area_mm2: runs.area_px() * pixel_mm2,
        runs,
        old: false,
    };
    Ok((prepared, plan, seen))
}

fn planned(prepared: &Prepared, task: &TaskContext) -> Result<CutPlan, Cancelled> {
    CutPlan::new(prepared.solids.clone(), &prepared.heights(), task)
}

/// The pixels of layer `layer`, with the gaps closed in the outlines of each model.
fn drawn(
    prepared: &Prepared,
    plan: &CutPlan,
    layer: u32,
) -> (LayerRuns, BTreeMap<ObjectId, usize>) {
    vulcan_prof::scope!(crate::CMD, "slice.draw");
    let first = (layer * prepared.cuts) as usize;
    let cuts: Vec<Outlines> = (first..first + prepared.cuts as usize)
        .map(|cut| plan.outlines(cut))
        .collect();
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
    let rings: Vec<Rings<'_>> = cuts
        .iter()
        .map(|cut| Rings {
            points: &cut.points,
            ring_ends: &cut.ring_ends,
        })
        .collect();
    (draw(&rings, &prepared.screen, &prepared.edges), gaps)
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
            let made = slice(prepared, path, &done, task)?;
            let finish: JobFinish = Box::new(move |_| {
                let mut held = lock(&slices);
                if let Some(plate) = held.plates.get_mut(&plate)
                    && plate
                        .run
                        .as_ref()
                        .is_some_and(|run| Arc::ptr_eq(&run.done, &done))
                {
                    plate.run = None;
                    plate.made = Some(Arc::new(made));
                }
                Ok(())
            });
            Ok(finish)
        }),
    })
}

/// The file of layers as it grows: layers go in from the bottom, early ones wait.
struct Writer {
    file: LayerFile,
    waiting: BTreeMap<u32, (PackedLayer, BTreeMap<ObjectId, usize>)>,
    next: u32,
    fault: Option<PrintError>,
    gaps: BTreeMap<ObjectId, LayerGaps>,
}

impl Writer {
    /// Takes layer `layer` and writes every layer whose turn has come.
    fn take(&mut self, layer: u32, packed: PackedLayer, gaps: BTreeMap<ObjectId, usize>) {
        self.waiting.insert(layer, (packed, gaps));
        while self.fault.is_none()
            && let Some((packed, gaps)) = self.waiting.remove(&self.next)
        {
            self.fault = self.file.add(packed).err();
            for (model, count) in gaps {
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

/// Slices every layer of `prepared` into the file `path`, counting those written in `done`.
fn slice(
    prepared: Arc<Prepared>,
    path: PathBuf,
    done: &AtomicU32,
    task: &TaskContext,
) -> Result<Made, CommandError> {
    let stopped = |_: Cancelled| CommandError::Failed(plain("Slicing was stopped.".to_owned()));
    let failed = |error: PrintError| CommandError::Failed(plain(error.to_string()));
    let plan = planned(&prepared, task).map_err(stopped)?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|error| CommandError::Failed(plain(format!("Could not slice: {error}."))))?;
    }
    // Declared before the file, so that the file is closed when the guard moves it away.
    let guard = LayerPath(path.clone());
    let writer = Mutex::new(Writer {
        file: LayerFile::create(&path).map_err(failed)?,
        waiting: BTreeMap::new(),
        next: 0,
        fault: None,
        gaps: BTreeMap::new(),
    });
    let layers: Vec<u32> = (0..prepared.layers).collect();
    task.map_chunks(&layers, 1, |_, chunk| {
        let writing = || writer.lock().unwrap_or_else(PoisonError::into_inner);
        for &layer in chunk {
            if writing().fault.is_some() {
                return;
            }
            let (runs, gaps) = drawn(&prepared, &plan, layer);
            let packed = {
                vulcan_prof::scope!(crate::CMD, "slice.pack");
                pack(layer, &runs, &prepared.screen)
            };
            let mut writer = writing();
            writer.take(layer, packed, gaps);
            done.store(writer.next, Ordering::Relaxed);
            task.set_progress(writer.next as f32 / prepared.layers as f32);
        }
    })
    .map_err(stopped)?;
    let writer = writer.into_inner().unwrap_or_else(PoisonError::into_inner);
    if let Some(fault) = writer.fault {
        return Err(failed(fault));
    }
    Ok(Made {
        layers: writer.file.finish().map_err(failed)?,
        gaps: writer.gaps.into_values().collect(),
        prepared,
        _file: guard,
    })
}
