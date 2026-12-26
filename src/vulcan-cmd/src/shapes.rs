// SPDX-License-Identifier: AGPL-3.0-only
//! What commands read from the evaluated shapes, and the problems found in them.

use std::collections::BTreeSet;
use std::sync::Arc;

use glam::DAffine3;
use vulcan_geom::{Box3, Mesh, placed_bounds};
use vulcan_graph::eval::ShapeKey;
use vulcan_graph::{Bodies, BodyPart, Message, ObjectId, ParamName, ParamValues, Supports};

use crate::CommandId;

/// The colour of a model whose `colour` setting reads `text`, as red, green and blue from 0 to 1:
/// the one written as `#rrggbb`, or else the colour of a model that has none.
pub fn model_colour(text: &str) -> [f32; 3] {
    written_colour(text).map_or([0.62, 0.66, 0.72], |colour| {
        colour.map(|channel| f32::from(channel) / 255.0)
    })
}

/// The colour supports are drawn in, as red, green and blue from 0 to 1: a blue of more colour than
/// the grey of a model that has none, so that the two differ in more than lightness.
pub const SUPPORT_COLOUR: [f32; 3] = [0.34, 0.54, 0.72];

/// The colour that `text` writes as `#rrggbb`, as red, green and blue.
pub(crate) fn written_colour(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    let channel = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// What commands read from the evaluated shapes.
pub trait Shapes {
    /// The box around the model as it is shown, in world millimetres, or `None` when it has no
    /// shape.
    fn world_box(&self, model: ObjectId) -> Option<Box3>;
    /// The box around `mesh` after `placement`, or `None` for a mesh without corners.
    fn bounds(&self, mesh: &Arc<Mesh>, placement: &DAffine3) -> Option<Box3> {
        placed_bounds(mesh, placement)
    }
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
    /// Each body that [`bodies`](Shapes::bodies) gives. A mesh that is not in memory is named
    /// and not read, for a worker to read.
    fn parts(&self, model: ObjectId, step: Option<ObjectId>) -> Result<Vec<BodyPart>, Message>;
    /// The description of the supports of those bodies, without reading a mesh; `None` without
    /// supports.
    fn supports(
        &self,
        model: ObjectId,
        step: Option<ObjectId>,
    ) -> Result<Option<Supports>, Message>;
    /// The models that shape another one and are not printed.
    fn tools(&self) -> BTreeSet<ObjectId>;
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
    /// Selects a model, or one of its steps, and turns on the tool that places anew what has lost
    /// its place there.
    Replace {
        /// The model.
        model: ObjectId,
        /// The step, when what is placed is one of its items.
        step: Option<ObjectId>,
        /// The tool, a choice of `view.tool`.
        tool: String,
    },
}
