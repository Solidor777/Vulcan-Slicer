// SPDX-License-Identifier: AGPL-3.0-only
//! What commands read from the evaluated shapes, and the problems found in them.

use std::sync::Arc;

use glam::DAffine3;
use vulcan_geom::Box3;
use vulcan_graph::eval::ShapeKey;
use vulcan_graph::{Bodies, Message, ObjectId, ParamName, ParamValues};

use crate::CommandId;

/// What commands read from the evaluated shapes.
pub trait Shapes {
    /// The box around the model as it is shown, in world millimetres, or `None` when it has no
    /// shape.
    fn world_box(&self, model: ObjectId) -> Option<Box3>;
    /// The frame a graph node starts from.
    fn start_frame(&self, node: ObjectId) -> DAffine3;
    /// The frame of the model's shape before the step runs.
    fn frame_before(&self, model: ObjectId, step: ObjectId) -> DAffine3;
    /// The frame of the model's shape after its last step.
    fn end_frame(&self, model: ObjectId) -> DAffine3;
    /// The frame a graph node passes on.
    fn passed_frame(&self, node: ObjectId) -> DAffine3;
    /// The settings that keep the step's present result, or why it cannot be kept.
    fn kept(&self, model: ObjectId, step: ObjectId) -> Result<ParamValues, Message>;
    /// The key of the model's final bodies without their placement, or `None` when it can have no
    /// result.
    fn shape_key(&self, model: ObjectId) -> Option<ShapeKey>;
    /// The bodies of the model at `step`, or at its last step with `None`, or why there are none.
    fn bodies(&self, model: ObjectId, step: Option<ObjectId>) -> Result<Arc<Bodies>, Message>;
}

/// One thing wrong with the project, as a person is told about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    /// What is wrong, in one sentence.
    pub text: Message,
    /// The model it concerns, when it concerns one.
    pub model: Option<ObjectId>,
    /// The step it concerns, when it concerns one.
    pub step: Option<ObjectId>,
    /// What a person can do about it, each as one button.
    pub fixes: Vec<Fix>,
}

/// One button that does something about a problem or a refusal.
#[derive(Debug, Clone, PartialEq)]
pub struct Fix {
    /// The button's words.
    pub label: Message,
    /// What pressing it does.
    pub act: FixAct,
}

/// What a [`Fix`] does.
#[derive(Debug, Clone, PartialEq)]
pub enum FixAct {
    /// Runs a command.
    Run {
        /// The command.
        command: CommandId,
        /// Its settings.
        params: ParamValues,
    },
    /// Selects a model, or one of its steps.
    Select {
        /// The model.
        model: ObjectId,
        /// The step, when the trouble is in one.
        step: Option<ObjectId>,
    },
    /// Leads to a value that has to be filled in.
    FillIn {
        /// The setting of the Slice step.
        setting: ParamName,
    },
    /// Shows a layer of the slice, counted from 0.
    ShowLayer(u32),
}
