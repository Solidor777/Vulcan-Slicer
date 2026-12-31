// SPDX-License-Identifier: AGPL-3.0-only
//! What a step type provides, and the registry of step types.

use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Spot;
use vulcan_geom::anchor::AnchorState;
use vulcan_geom::surface::SurfaceCache;
use vulcan_io::MeshStore;
use vulcan_task::{Cancelled, TaskContext};

use crate::eval::SavedSupports;
use crate::scene::{FOLD, MODEL, colour_def, def, link_def, node_def, numbers_def, text_def};
use crate::{
    Bodies, BodyRole, Catalog, CatalogError, ChoiceOption, KindId, KindSchema, Message,
    OPTIONS_GROUP, ParamGroup, ParamName, ParamSchema, ParamType, ParamValues, QualifiedName, Unit,
    Value,
};

/// One kind of step.
pub trait StepType: Send + Sync {
    /// The kind id, its name, and the settings of its own.
    fn schema(&self) -> &KindSchema;
    /// Raised when the same settings would give another result.
    fn version(&self) -> u32;
    /// The inputs, the first of which is named `input`.
    fn inputs(&self) -> &[InputDef];
    /// What the step's result is.
    fn makes(&self) -> Carries;
    /// What the step does.
    fn work(&self) -> Work<'_>;
}

/// The sorts of work a step can do.
pub enum Work<'a> {
    /// Turns settings and a frame into a matrix; runs at once and is never stored.
    Placement(&'a dyn PlacementStep),
    /// Makes bodies; runs on the workers and its result is stored.
    Shape(&'a dyn ShapeStep),
    /// Runs when a person asks for it; the evaluator leaves it alone.
    OnCommand,
}

/// A step that makes bodies.
pub trait ShapeStep: Send + Sync {
    /// The part of the placement the result depends on with these settings.
    fn reads(&self, settings: &ParamValues) -> PlacementUse;
    /// Makes the result.
    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError>;
    /// Whether the project keeps the supports this step gives, so that they are not made again
    /// when the project is opened, or by a newer version of the step until a person asks.
    fn saves(&self) -> bool {
        false
    }
}

/// A step that only places.
pub trait PlacementStep: Send + Sync {
    /// The plate-to-plate matrix, applied to every body and to the frame. `frame` takes imported
    /// coordinates to the plate before this step.
    fn matrix(&self, settings: &ParamValues, frame: DAffine3) -> DAffine3;
}

/// What a link from one step to another carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carries {
    /// Meshes placed on the plate, as [`Bodies`].
    Bodies,
    /// A plate with what stands on it.
    Plate,
    /// The layers of a slice.
    Layers,
}

/// One input of a step.
#[derive(Debug, Clone, PartialEq)]
pub struct InputDef {
    /// The name of the setting that holds the link.
    pub name: ParamName,
    /// What the person reads.
    pub label: String,
    /// Whether the step cannot run without it.
    pub needed: bool,
    /// What the link into it carries.
    pub carries: Carries,
    /// What the link leads to.
    pub from: InputFrom,
}

/// What the link of an input leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputFrom {
    /// A step, whose result is taken.
    Step,
    /// A model, taken as it stands before its supports, where it stands relative to the model
    /// that holds the step.
    Model,
}

/// The part of the placement a shape step depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementUse {
    /// None of it.
    Nothing,
    /// Only the size: see [`StepCall::size`].
    Size,
    /// The size and the way up: see [`StepCall::up`].
    SizeAndUp,
    /// Turn, scale and height, but not the sideways position.
    TurnScaleHeight,
    /// All of it.
    Everything,
}

/// What a shape step is given.
pub struct StepCall<'a> {
    /// The settings of the step.
    pub settings: &'a ParamValues,
    /// The results of the inputs, in the order of [`StepType::inputs`].
    pub inputs: &'a [Option<Arc<Bodies>>],
    /// Plate millimetres per unit of each imported axis at the end of the model's steps. (1, 1, 1)
    /// for a step that reads neither [`PlacementUse::Size`] nor [`PlacementUse::SizeAndUp`].
    pub size: DVec3,
    /// The upward direction of the plate at the end of the model's steps, in imported coordinates
    /// times [`size`](StepCall::size), of length 1. +Z for a step that does not read
    /// [`PlacementUse::SizeAndUp`].
    pub up: DVec3,
    /// Where meshes are read from.
    pub meshes: &'a MeshStore,
    /// The search trees of meshes, each built once for as long as its mesh lives.
    pub surfaces: &'a SurfaceCache,
    /// Progress, cancel and parallel loops.
    pub context: &'a TaskContext,
    /// Supports made earlier for these settings and inputs, which the step builds its bodies from
    /// instead of making them again. Only a step that [saves](ShapeStep::saves) is given any.
    pub saved: Option<&'a SavedSupports>,
}

/// What a shape step returns.
#[derive(Debug, Clone, PartialEq)]
pub struct StepOutput {
    /// The bodies handed to the next step.
    pub bodies: Bodies,
    /// One line about the result.
    pub facts: String,
    /// What the person should know about the result.
    pub warnings: Vec<Message>,
    /// How the places the settings name on the surface fared.
    pub places: Vec<PlaceFound>,
}

/// How one place on the surface that a setting names fared.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaceFound {
    /// The number of the setting's item.
    pub item: u32,
    /// How it fared.
    pub state: AnchorState,
    /// Where the place was found.
    pub to: Option<Spot>,
}

/// Why a shape step has no result.
#[derive(Debug, Clone, PartialEq)]
pub enum StepError {
    /// The result is no longer wanted.
    Cancelled,
    /// The step cannot do its work.
    Failed(Message),
    /// The step cannot do its work, and can show where.
    FailedAt {
        /// Why.
        why: Message,
        /// Lines in the input's own coordinates, millimetres.
        marks: Vec<[Vec3; 2]>,
    },
}

impl From<Cancelled> for StepError {
    fn from(_: Cancelled) -> StepError {
        StepError::Cancelled
    }
}

/// The step types the program knows.
#[derive(Clone, Default)]
pub struct StepTypes {
    steps: Vec<Arc<dyn StepType>>,
}

impl StepTypes {
    /// No step types.
    pub fn new() -> StepTypes {
        StepTypes::default()
    }

    /// Adds a step type.
    pub fn add(&mut self, step: Arc<dyn StepType>) {
        self.steps.push(step);
    }

    /// The step type of `kind`.
    pub fn get(&self, kind: &KindId) -> Option<&Arc<dyn StepType>> {
        self.steps.iter().find(|step| step.schema().id == *kind)
    }

    /// All step types, in the order they were added.
    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn StepType>> {
        self.steps.iter()
    }

    /// Adds the record kind of every step type: its own settings, the settings all steps share,
    /// and one link per input. A type that groups its settings keeps its groups, followed by the
    /// options group with the rest.
    pub fn add_kinds(&self, catalog: &mut Catalog) -> Result<(), CatalogError> {
        for step in &self.steps {
            let own = step.schema();
            let mut shared = common_defs(step.version());
            // Any kind: a link may lead to a step of a kind this program does not know.
            shared.extend(step.inputs().iter().map(|input| {
                let (kinds, help): (&[&str], _) = match input.from {
                    InputFrom::Step => (&[], "The step this one takes its input from."),
                    InputFrom::Model => (&[MODEL], "The model this step reads."),
                };
                link_def(input.name.as_str(), &input.label, kinds, help)
            }));
            let mut groups = own.params.groups().to_vec();
            if !groups.is_empty() {
                groups.push(ParamGroup {
                    id: QualifiedName::parse(OPTIONS_GROUP)
                        .expect("the options group id is a qualified name"),
                    label: "Options".to_owned(),
                    params: shared.iter().map(|def| def.name.clone()).collect(),
                });
            }
            let mut defs = own.params.defs().to_vec();
            defs.extend(shared);
            let mut params = ParamSchema::new(defs)
                .expect("a step's settings do not clash with the shared ones");
            if !groups.is_empty() {
                params = params
                    .with_groups(groups)
                    .expect("the groups hold every setting once");
            }
            catalog.add_kind(KindSchema {
                id: own.id.clone(),
                label: own.label.clone(),
                params,
            })?;
        }
        Ok(())
    }
}

/// The settings every step has.
fn common_defs(version: u32) -> Vec<crate::ParamDef> {
    let flag = |name: &str, label: &str, value: bool, help: &str| {
        def(name, label, ParamType::Bool, Some(Value::Bool(value)), help)
    };
    let meshes = ParamType::List {
        item: Box::new(ParamType::Mesh),
        min_len: 0,
        max_len: usize::MAX,
    };
    let role = |role: BodyRole, label: &str| ChoiceOption {
        id: role.id().to_owned(),
        label: label.to_owned(),
    };
    let roles = ParamType::List {
        item: Box::new(ParamType::Choice {
            options: vec![
                role(BodyRole::Part, "Part"),
                role(BodyRole::Cavity, "Cavity"),
                role(BodyRole::Infill, "Infill"),
                role(BodyRole::Support, "Support"),
            ],
        }),
        min_len: 0,
        max_len: usize::MAX,
    };
    let skins = ParamType::List {
        item: Box::new(ParamType::Text {
            multiline: false,
            max_chars: usize::MAX,
        }),
        min_len: 0,
        max_len: usize::MAX,
    };
    vec![
        text_def("label", "Name", 255, "What the step is called."),
        colour_def(),
        flag("on", "On", true, "A step that is off passes its input on."),
        link_def("fold", "Fold", &[FOLD], "The folded run it belongs to."),
        node_def(),
        def(
            "version",
            "Type version",
            ParamType::Int {
                min: 0,
                max: i64::from(u32::MAX),
            },
            Some(Value::Int(i64::from(version))),
            "The version of the step type that made it.",
        ),
        flag("frozen", "Frozen", false, "A frozen step keeps its result."),
        def(
            "kept_meshes",
            "Kept meshes",
            meshes,
            Some(Value::List(Vec::new())),
            "The meshes of the kept result.",
        ),
        numbers_def(
            "kept_frames",
            "Kept frames",
            usize::MAX,
            "The matrices of the kept result, 12 numbers each.",
        ),
        text_def("kept_key", "Kept key", 255, "The key of the kept result."),
        def(
            "kept_roles",
            "Kept roles",
            roles,
            Some(Value::List(Vec::new())),
            "What each mesh of the kept result is for.",
        ),
        def(
            "kept_skins",
            "Kept skins",
            skins,
            Some(Value::List(Vec::new())),
            "The skin of each mesh of the kept result; empty for none.",
        ),
        def(
            "kept_spare",
            "Kept spare pieces",
            ParamType::Int {
                min: 0,
                max: i64::MAX,
            },
            Some(Value::Int(0)),
            "How many of the kept meshes, from the end, are spare pieces.",
        ),
        text_def(
            "kept_facts",
            "Kept facts",
            usize::MAX,
            "The line about the kept result.",
        ),
        def(
            "kept_time",
            "Kept time",
            ParamType::Number {
                unit: Unit::Second,
                min: 0.0,
                max: f64::MAX,
            },
            Some(Value::Number {
                value: 0.0,
                unit: Unit::Second,
            }),
            "How long the run that made the kept result took; 0 when not known.",
        ),
    ]
}
