// SPDX-License-Identifier: AGPL-3.0-only
//! What commands read from the evaluated shapes, and the problems found in them.

use std::sync::Arc;

use glam::DAffine3;
use vulcan_geom::Box3;
use vulcan_graph::{Bodies, Message, ObjectId, ParamValues};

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
}
