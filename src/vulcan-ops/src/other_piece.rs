// SPDX-License-Identifier: AGPL-3.0-only
//! The step that takes the spare pieces of the step before it as the model. The model is empty
//! while that step leaves none, as when it is switched off.

use vulcan_graph::scene::OTHER_PIECE;
use vulcan_graph::step::{
    Carries, InputDef, InputFrom, PlacementUse, ShapeStep, StepCall, StepError, StepOutput,
    StepType, Work,
};
use vulcan_graph::{Bodies, KindSchema, ParamValues};

use crate::made;

/// The Other piece step.
pub(crate) struct OtherPiece {
    schema: KindSchema,
    inputs: [InputDef; 1],
}

impl OtherPiece {
    pub(crate) fn new() -> OtherPiece {
        OtherPiece {
            schema: made::kind(OTHER_PIECE, "Other piece", Vec::new()),
            inputs: [made::input("input", "Input", InputFrom::Step)],
        }
    }
}

impl StepType for OtherPiece {
    fn schema(&self) -> &KindSchema {
        &self.schema
    }

    fn version(&self) -> u32 {
        1
    }

    fn inputs(&self) -> &[InputDef] {
        &self.inputs
    }

    fn makes(&self) -> Carries {
        Carries::Bodies
    }

    fn work(&self) -> Work<'_> {
        Work::Shape(self)
    }
}

impl ShapeStep for OtherPiece {
    fn reads(&self, _: &ParamValues) -> PlacementUse {
        PlacementUse::Nothing
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        let input = call.inputs[0]
            .as_ref()
            .expect("a step runs only with its needed inputs");
        call.context.check()?;
        call.context.set_progress(1.0);
        Ok(StepOutput {
            bodies: Bodies {
                bodies: input.spare.clone(),
                spare: Vec::new(),
                supports: None,
                frame: input.frame,
            },
            facts: "The other piece".to_owned(),
            warnings: Vec::new(),
            places: Vec::new(),
        })
    }
}
