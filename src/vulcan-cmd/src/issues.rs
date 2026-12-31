// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! One list of all that can spoil the print of a plate: what the checks find in the layers of its
//! models, the models that stand against the edge of the screen or above the printer's height, and
//! the layers that cure nothing. Each issue carries the buttons that mend it.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use glam::{DVec2, DVec3};
use vulcan_geom::Box3;
use vulcan_graph::eval::visible;
use vulcan_graph::scene::PLATE;
use vulcan_graph::{Document, KindId, ObjectId, Value, built_in_name as name};
use vulcan_profile::MachineValues;

use crate::checks::{CheckState, Find, Held, Listed, cup_limit_n, together};
use crate::engine::Engine;
use crate::problems;
use crate::slice::{beside_plate, repairs, strays};
use crate::steps::register_messages;
use crate::{Fix, Mod, Problem, Registrar, RegistryError, plate};

mod commands;
mod fixes;
mod shape;
#[cfg(test)]
pub(crate) mod tests;

pub use shape::IssueShape;

/// The empty pixels of the screen a model has to keep from its edge.
const SPARE_PX: f64 = 5.0;
/// A box past a line by less than this stands on it, mm: more than rounding moves a corner.
pub(crate) const SAME_MM: f64 = 1e-4;
/// What can spoil a print.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum IssueKind {
    /// A piece of a layer that nothing below holds.
    Island,
    /// A part that reaches too far past the layer below.
    Overhang,
    /// Resin closed in on every side.
    Trap,
    /// A hollow open to the film that pulls like a suction cup.
    Cup,
    /// A model against the edge of the screen or over it.
    Bounds,
    /// A model above the printer's height.
    Height,
    /// Layers that cure nothing.
    Empty,
}

impl IssueKind {
    /// The colour that marks the kind, as red, green and blue from 0 to 1. The colours are
    /// UVtools', but for empty layers, which it gives none.
    pub fn colour(self) -> [f32; 3] {
        let colour: [u8; 3] = match self {
            IssueKind::Island => [255, 255, 0],
            IssueKind::Overhang => [255, 105, 180],
            IssueKind::Trap => [255, 165, 0],
            IssueKind::Cup => [180, 235, 255],
            IssueKind::Bounds | IssueKind::Height => [255, 60, 60],
            IssueKind::Empty => [160, 160, 160],
        };
        colour.map(|channel| f32::from(channel) / 255.0)
    }

    /// The word for the kind in an issue's key and in what outside programs read.
    pub(crate) fn word(self) -> &'static str {
        match self {
            IssueKind::Island => "island",
            IssueKind::Overhang => "overhang",
            IssueKind::Trap => "trap",
            IssueKind::Cup => "cup",
            IssueKind::Bounds => "bounds",
            IssueKind::Height => "height",
            IssueKind::Empty => "empty",
        }
    }
}

/// How large an issue is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IssueSize {
    /// Square millimetres.
    AreaMm2(f64),
    /// Cubic millimetres.
    VolumeMm3(f64),
    /// Newtons.
    ForceN(f64),
    /// Millimetres.
    LengthMm(f64),
    /// A number of layers.
    Layers(u32),
}

/// One thing that can spoil the print.
#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    /// Names the issue for as long as it stays in its place on its model: the kind, the model and
    /// the place in imported coordinates rounded to tenths of a millimetre, so that two issues
    /// close together keep their own names when one is mended. A model against the edge has its
    /// place on the plate instead, and empty layers their first layer. A key that another issue
    /// has already is numbered from 2 on.
    pub key: String,
    /// What it is.
    pub kind: IssueKind,
    /// The model it is on; none for empty layers.
    pub model: Option<ObjectId>,
    /// The layers it is on, counted from 0 at the plate; none for a model against the edge.
    pub layers: Option<Range<u32>>,
    /// The layer of the print that shows it best, counted from 0: where a cup pulls hardest, else
    /// the first it is on. It counts the layers of the models, those the slice leaves out too, as
    /// `layers` does, at the layer height of the check. [`LayerHeights::shown`] gives the layer a
    /// view shows.
    pub layer: Option<u32>,
    /// A place of it, world millimetres.
    pub at: DVec3,
    /// How large it is.
    pub size: IssueSize,
    /// Whether it is a suction cup that pulls harder than the printer's limit.
    pub strong: bool,
    /// The box around it, world millimetres.
    pub around: Box3,
    /// Its own shape; none where the box says all.
    pub shape: Option<Arc<IssueShape>>,
    /// Whether the person has hidden it.
    pub hidden: bool,
    /// What a person can do about it, each as one button.
    pub fixes: Vec<Fix>,
}

impl Issue {
    /// Whether the place `at_mm` on the plate, mm, is part of the issue on `layer`.
    pub fn holds(&self, layer: u32, at_mm: DVec2) -> bool {
        self.shape
            .as_ref()
            .is_some_and(|shape| shape.holds(layer, at_mm))
    }
}

/// The heights of the layers that issues count in and that the views show. The two differ while
/// the last slice is out of date after a change of the layer height.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LayerHeights {
    /// The layer height of the check, millimetres; 0 while there is none.
    pub counted_mm: f64,
    /// The layer height of what the layer views show, millimetres; 0 while there is none.
    pub shown_mm: f64,
}

impl LayerHeights {
    /// The layer a view shows for layer `layer` of an issue: the one at the height of its middle.
    pub fn shown(self, layer: u32) -> u32 {
        if self.counted_mm > 0.0 && self.shown_mm > 0.0 {
            ((f64::from(layer) + 0.5) * self.counted_mm / self.shown_mm) as u32
        } else {
            layer
        }
    }

    /// The layers a view shows for the layers `layers` of an issue.
    pub fn shown_range(self, layers: &Range<u32>) -> Range<u32> {
        self.shown(layers.start)..self.shown(layers.end - 1) + 1
    }

    /// The layer of an issue on `layers` that the shown layer `layer` stands for; none where the
    /// shown layer shows none of them.
    pub fn counted(self, layer: u32, layers: &Range<u32>) -> Option<u32> {
        let back = LayerHeights {
            counted_mm: self.shown_mm,
            shown_mm: self.counted_mm,
        };
        self.shown_range(layers)
            .contains(&layer)
            .then(|| back.shown(layer).clamp(layers.start, layers.end - 1))
    }
}

/// The issues of one plate.
#[derive(Debug, Clone, PartialEq)]
pub struct IssueList {
    /// Whether the findings in the layers are those of the models as they are.
    pub state: CheckState,
    /// The issues, from the lowest layer up, then by kind. Those on no layer come first.
    pub issues: Vec<Issue>,
    /// The models of the plate that are not checked because a step of theirs failed.
    pub unchecked: Vec<ObjectId>,
}

impl Engine {
    /// The layer heights of the issues and of the layer views of `plate`.
    pub fn layer_heights(&self, plate: ObjectId) -> LayerHeights {
        let document = self.session().editor().document();
        LayerHeights {
            counted_mm: plate::print_settings(document, plate).map_or(0.0, |print| print.layer_mm),
            shown_mm: self.shown_layer_mm(plate),
        }
    }

    /// What can spoil the print of `plate`. While its models are being checked, the findings in
    /// the layers are those found last.
    pub fn issues(&self, plate: ObjectId) -> Arc<IssueList> {
        let mut lists = self.checks.lists();
        let listed = lists
            .entry(plate)
            .or_insert_with(|| self.list_issues(plate));
        Arc::clone(&listed.list)
    }

    fn list_issues(&self, plate: ObjectId) -> Listed {
        vulcan_prof::scope!(crate::CMD, "issues.list");
        let document = self.session().editor().document();
        let Some(machine) = plate::machine(document, plate) else {
            let list = IssueList {
                state: CheckState::NoPrinter,
                issues: Vec::new(),
                unchecked: Vec::new(),
            };
            return Listed {
                list: Arc::new(list),
                models: Vec::new(),
            };
        };
        let cup_limit_n = cup_limit_n(&machine);
        let machine = MachineValues::of(&machine);
        let on = Value::Ref(Some(plate));
        // The models that print, those with a failed step still among them.
        let mut models: Vec<(ObjectId, &Held)> = self
            .checks
            .models()
            .filter(|&(model, _)| {
                let object = document.object(model);
                object.and_then(|object| object.value(&name("plate"))) == Some(&on)
                    && visible(document, model)
                    && !self
                        .world_box(model)
                        .is_some_and(|bounds| beside_plate(bounds, machine.size_mm))
            })
            .collect();
        let unchecked = models
            .extract_if(.., |(_, held)| held.broken)
            .map(|(model, _)| model)
            .collect();
        let mut issues = Vec::new();
        let skips_empty = repairs(plate::slice_step(document, plate)).skip_empty;
        for &(model, held) in &models {
            // An island whose gap the slice leaves out of the file is held in the print.
            let closed = |find: &Find| {
                skips_empty
                    && find
                        .over_empty
                        .clone()
                        .is_some_and(|mut empty| empty.all(|layer| !lit(&models, layer as usize)))
            };
            self.found_in_layers(plate, model, held, cup_limit_n, &closed, &mut issues);
            self.out_of_room(plate, model, held, &machine, &mut issues);
        }
        let state = together(models.iter().map(|(_, held)| held.state));
        // Where the slice leaves empty layers out, the print has none.
        if state == CheckState::Ready && !skips_empty {
            self.empty_layers(plate, &models, &mut issues);
        }
        issues.sort_by(|a, b| {
            let lowest = |issue: &Issue| issue.layers.as_ref().map(|layers| layers.start);
            (lowest(a), a.kind, &a.key).cmp(&(lowest(b), b.kind, &b.key))
        });
        number_repeats(&mut issues);
        let hidden = hidden_keys(document, plate);
        for issue in &mut issues {
            issue.hidden = hidden.contains(issue.key.as_str());
        }
        let list = IssueList {
            state,
            issues,
            unchecked,
        };
        Listed {
            list: Arc::new(list),
            models: models.into_iter().map(|(model, _)| model).collect(),
        }
    }

    /// One line for each model that has issues, with a button that goes to the first of them.
    /// Hidden issues are not counted, nor the islands and overhangs of a model without supports,
    /// which are to be expected until it has them, and what a model over the edge of the build
    /// volume says of its room, which its own line says. Before them, one line while layers are
    /// still being checked.
    pub(crate) fn issue_problems(&self) -> Vec<Problem> {
        let document = self.session().editor().document();
        let kind = KindId::parse(PLATE).expect("a built-in kind id is valid");
        let supported: BTreeSet<ObjectId> = self
            .checks
            .models()
            .filter(|(_, held)| held.supported)
            .map(|(model, _)| model)
            .collect();
        let mut found = Vec::new();
        for plate in document.objects_of_kind(&kind) {
            let list = self.issues(plate.id());
            if matches!(list.state, CheckState::Checking { .. }) {
                found.push(problems::checking());
            }
            let volume = plate::machine(document, plate.id())
                .map(|machine| MachineValues::of(&machine).size_mm);
            let sticks_out = |model| {
                let room = volume.zip(self.world_box(model));
                room.is_some_and(|(volume, bounds)| strays(bounds, volume)[1].is_some())
            };
            // Each model's number of counted issues, with the key of the first.
            let mut counted: BTreeMap<ObjectId, (usize, &str)> = BTreeMap::new();
            for issue in list.issues.iter().filter(|issue| !issue.hidden) {
                let loose = matches!(issue.kind, IssueKind::Island | IssueKind::Overhang);
                let room = matches!(issue.kind, IssueKind::Bounds | IssueKind::Height);
                if let Some(model) = issue.model
                    && !(loose && !supported.contains(&model))
                    && !(room && sticks_out(model))
                {
                    counted.entry(model).or_insert((0, &issue.key)).0 += 1;
                }
            }
            found.extend(counted.into_iter().filter_map(|(model, (count, first))| {
                let title = problems::title(document.object(model)?);
                Some(problems::has_issues(model, &title, count, first))
            }));
        }
        found
    }

    /// Adds the islands, overhangs, traps and cups of `model`, but for those that `closed` marks.
    fn found_in_layers(
        &self,
        plate: ObjectId,
        model: ObjectId,
        held: &Held,
        cup_limit_n: Option<f64>,
        closed: &dyn Fn(&Find) -> bool,
        issues: &mut Vec<Issue>,
    ) {
        let document = self.session().editor().document();
        let to_world = self.evaluator.frames().end(model);
        // What an earlier shape held has no buttons: pressed again, they would act twice.
        let rechecked = matches!(held.state, CheckState::Checking { .. });
        for find in held.found.finds.iter().filter(|find| !closed(find)) {
            let mut shape = find.shape.clone();
            shape.to_world = to_world;
            let layer_mm = held.wanted.map_or(0.0, |wanted| wanted.layer_mm);
            let around = find.around(to_world);
            let at = to_world.transform_point3(find.at);
            let size = match find.kind {
                IssueKind::Trap => IssueSize::VolumeMm3(find.amount),
                IssueKind::Cup => IssueSize::ForceN(find.amount),
                _ => IssueSize::AreaMm2(find.amount),
            };
            issues.push(Issue {
                key: key(find.kind, model, find.at),
                kind: find.kind,
                model: Some(model),
                layers: Some(find.layers.clone()),
                layer: Some(find.layer),
                at,
                size,
                strong: find.kind == IssueKind::Cup
                    && cup_limit_n.is_some_and(|limit_n| find.amount > limit_n),
                around: around.unwrap_or(Box3 { min: at, max: at }),
                shape: Some(Arc::new(shape)),
                hidden: false,
                fixes: if rechecked {
                    Vec::new()
                } else {
                    fixes::layer_fixes(document, plate, model, to_world, layer_mm, find)
                },
            });
        }
    }

    /// Adds what the box of `model` says: that it stands against the edge of the screen, or above
    /// the printer's height.
    fn out_of_room(
        &self,
        plate: ObjectId,
        model: ObjectId,
        held: &Held,
        machine: &MachineValues,
        issues: &mut Vec<Issue>,
    ) {
        let Some(bounds) = self.world_box(model) else {
            return;
        };
        let to_imported = self.evaluator.frames().end(model).inverse();
        let spare = screen_margin_mm(machine);
        let past = [0, 1]
            .into_iter()
            .flat_map(|axis| {
                [
                    spare[axis] - bounds.min[axis],
                    bounds.max[axis] - (machine.size_mm[axis] - spare[axis]),
                ]
            })
            .fold(0.0, f64::max);
        // Whether the box can stand inside the screen as it is, and whether it can print at all.
        let level_fits = [0, 1].into_iter().all(|axis| {
            bounds.max[axis] - bounds.min[axis]
                <= machine.size_mm[axis] - 2.0 * spare[axis] + SAME_MM
        });
        let low_enough = bounds.max.z - bounds.min.z <= machine.size_mm.z + SAME_MM;
        let scale = || fixes::scale_to_fit(model);
        let issue = |kind: IssueKind, layers: Option<Range<u32>>, size, around: Box3, fixes| {
            let at = (around.min + around.max) / 2.0;
            // A model against the edge is named by where it stands, so that a hidden one is
            // listed again once it is moved.
            let named_at = if kind == IssueKind::Bounds {
                at * 10.0
            } else {
                to_imported.transform_point3(at)
            };
            Issue {
                key: key(kind, model, named_at),
                kind,
                model: Some(model),
                layer: layers.as_ref().map(|layers| layers.start),
                layers,
                at,
                size,
                strong: false,
                around,
                shape: None,
                hidden: false,
                fixes,
            }
        };
        if past > SAME_MM {
            let fixes = fixes::bounds_fixes(plate, model, level_fits, low_enough);
            let size = IssueSize::LengthMm(past);
            issues.push(issue(IssueKind::Bounds, None, size, bounds, fixes));
        }
        let above = Box3 {
            min: bounds.min.with_z(machine.size_mm.z),
            max: bounds.max,
        };
        // Without a layer height there are no layers to count.
        if held.state == CheckState::NoResin {
            let over = bounds.max.z - machine.size_mm.z;
            if over > SAME_MM {
                let size = IssueSize::LengthMm(over);
                issues.push(issue(IssueKind::Height, None, size, above, vec![scale()]));
            }
            return;
        }
        let Some(layer_mm) = held.wanted.map(|wanted| wanted.layer_mm) else {
            return;
        };
        // The layers that print, and those whose middle is below the top.
        let prints = (machine.size_mm.z / layer_mm + 1e-6).floor() as u32;
        let top = (bounds.max.z / layer_mm - 0.5).ceil().max(0.0) as u32;
        if top > prints {
            let size = IssueSize::Layers(top - prints);
            let layers = Some(prints..top);
            issues.push(issue(IssueKind::Height, layers, size, above, vec![scale()]));
        }
    }

    /// Adds one issue for each run of layers, below the top of the highest of `models`, in which
    /// none of them cures anything.
    fn empty_layers(&self, plate: ObjectId, models: &[(ObjectId, &Held)], issues: &mut Vec<Issue>) {
        let lit = |layer| lit(models, layer);
        let top = models.iter().map(|(_, held)| held.found.lit.len()).max();
        let top = (0..top.unwrap_or(0)).rfind(|&layer| lit(layer));
        let boxes: Vec<(ObjectId, Box3)> = models
            .iter()
            .filter_map(|&(model, _)| Some((model, self.world_box(model)?)))
            .collect();
        let around = boxes.iter().map(|&(_, bounds)| bounds).reduce(Box3::union);
        let layer_mm = models
            .iter()
            .find_map(|(_, held)| Some(held.wanted?.layer_mm));
        let (Some(top), Some(around), Some(layer_mm)) = (top, around, layer_mm) else {
            return;
        };
        let document = self.session().editor().document();
        let fixes = fixes::empty_fixes(document, plate, &boxes);
        let mut layer = 0;
        while layer < top {
            let start = layer;
            while !lit(layer) {
                layer += 1;
            }
            if layer > start {
                let run = start as u32..layer as u32;
                let around = Box3 {
                    min: around.min.with_z(f64::from(run.start) * layer_mm),
                    max: around.max.with_z(f64::from(run.end) * layer_mm),
                };
                issues.push(Issue {
                    key: format!("{}:{}", IssueKind::Empty.word(), run.start),
                    kind: IssueKind::Empty,
                    model: None,
                    size: IssueSize::Layers(run.end - run.start),
                    layer: Some(run.start),
                    layers: Some(run),
                    at: (around.min + around.max) / 2.0,
                    strong: false,
                    around,
                    shape: None,
                    hidden: false,
                    fixes: fixes.clone(),
                });
            }
            layer += 1;
        }
    }
}

/// Whether one of `models` cures something on `layer`.
fn lit(models: &[(ObjectId, &Held)], layer: usize) -> bool {
    models
        .iter()
        .any(|(_, held)| held.found.lit.get(layer) == Some(&true))
}

/// The keys of the issues of `plate` that the person has hidden.
pub(crate) fn hidden_keys(document: &Document, plate: ObjectId) -> BTreeSet<&str> {
    let held = document
        .object(plate)
        .and_then(|plate| plate.value(&name("hidden")));
    let Some(Value::List(keys)) = held else {
        return BTreeSet::new();
    };
    keys.iter()
        .filter_map(|key| match key {
            Value::Text(key) => Some(key.as_str()),
            _ => None,
        })
        .collect()
}

/// Numbers the keys of `issues` that repeat, from 2 on, so that each names one issue.
fn number_repeats(issues: &mut [Issue]) {
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for issue in issues {
        let count = seen.entry(issue.key.clone()).or_default();
        *count += 1;
        if *count > 1 {
            issue.key = format!("{}:{count}", issue.key);
        }
    }
}

/// The key of an issue of `kind` on `model` at the place `at`, mm, each of its numbers in tenths.
fn key(kind: IssueKind, model: ObjectId, at: DVec3) -> String {
    let [x, y, z] = at.to_array().map(|along| (along * 10.0).round() as i64);
    format!("{}:{model}:{x}:{y}:{z}", kind.word())
}

/// The room a model keeps from the edge of the screen of `machine`, mm along its width and its
/// depth.
pub(crate) fn screen_margin_mm(machine: &MachineValues) -> [f64; 2] {
    [0, 1].map(|axis| SPARE_PX * machine.size_mm[axis] / f64::from(machine.pixels[axis]))
}

/// Registers the words of the buttons of the issues.
pub(crate) struct IssueMod;

impl Mod for IssueMod {
    fn namespace(&self) -> &str {
        "issue"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        register_messages(registrar, &fixes::TEXTS)?;
        commands::register(registrar)
    }
}
