// SPDX-License-Identifier: AGPL-3.0-only
//! The step that brings a mesh into a model.

use glam::DAffine3;
use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::IMPORT;
use vulcan_graph::step::{
    Carries, InputDef, PlacementUse, ShapeStep, StepCall, StepError, StepOutput, StepType, Work,
};
use vulcan_graph::{
    Bodies, Body, BodyRole, KindId, KindSchema, Message, ParamDef, ParamSchema, ParamType,
    ParamValues, Value,
};

/// The key of the message for a mesh that cannot be read.
pub(crate) const MESH_MISSING: &str = "ops.mesh_missing";

/// The English text of each message of this module, by key.
pub(crate) const TEXTS: [(&str, &str); 1] = [(MESH_MISSING, "The mesh of {file} is missing.")];

/// The Import step.
pub(crate) struct Import {
    schema: KindSchema,
}

impl Import {
    pub(crate) fn new() -> Import {
        let def = |id: &str, label: &str, ty, default, help: &str| ParamDef {
            name: name(id),
            label: label.to_owned(),
            ty,
            default,
            help: help.to_owned(),
        };
        let file_name = ParamType::Text {
            multiline: false,
            max_chars: 255,
        };
        let left_out = ParamType::Int {
            min: 0,
            max: i64::MAX,
        };
        let params = ParamSchema::new(vec![
            def(
                "file_name",
                "File",
                file_name,
                None,
                "The name of the imported file.",
            ),
            def("mesh", "Mesh", ParamType::Mesh, None, "The imported mesh."),
            def(
                "left_out",
                "Skipped triangles",
                left_out,
                Some(Value::Int(0)),
                "Triangles of the file that could not be used; 0 means all were.",
            ),
            def(
                "not_read",
                "Not read",
                ParamType::Text {
                    multiline: false,
                    max_chars: 255,
                },
                Some(Value::Text(String::new())),
                "What the file held and the import left behind.",
            ),
            def(
                "reference_point",
                "Reference point",
                ParamType::Point3,
                None,
                "The point that attached models follow: the middle of the box of the mesh first \
                 imported. Replacing the file keeps it.",
            ),
        ])
        .expect("the Import schema is valid");
        Import {
            schema: KindSchema {
                id: KindId::parse(IMPORT).expect("a built-in kind id is valid"),
                label: "Import".to_owned(),
                params,
            },
        }
    }
}

impl StepType for Import {
    fn schema(&self) -> &KindSchema {
        &self.schema
    }

    fn version(&self) -> u32 {
        1
    }

    fn inputs(&self) -> &[InputDef] {
        &[]
    }

    fn makes(&self) -> Carries {
        Carries::Bodies
    }

    fn work(&self) -> Work<'_> {
        Work::Shape(self)
    }
}

impl ShapeStep for Import {
    fn reads(&self, _: &ParamValues) -> PlacementUse {
        PlacementUse::Nothing
    }

    fn run(&self, call: StepCall<'_>) -> Result<StepOutput, StepError> {
        call.context.check()?;
        let missing = || {
            let file = call.settings.get(&name("file_name")).cloned();
            let message = Message::parse(MESH_MISSING).expect("a built-in message key is valid");
            StepError::Failed(message.with_arg(
                name("file"),
                file.unwrap_or_else(|| Value::Text(String::new())),
            ))
        };
        let Some(Value::Mesh(hash)) = call.settings.get(&name("mesh")) else {
            return Err(missing());
        };
        let mesh = call.meshes.get(*hash).map_err(|_| missing())?;
        let mut facts = format!("{} triangles", grouped(mesh.faces.len() as u64));
        if let Some(&Value::Int(left_out @ 1..)) = call.settings.get(&name("left_out")) {
            facts += &format!(", {} left out", grouped(left_out.unsigned_abs()));
        }
        if let Some(Value::Text(not_read)) = call.settings.get(&name("not_read"))
            && !not_read.is_empty()
        {
            facts += &format!("; {not_read}");
        }
        Ok(StepOutput {
            bodies: Bodies {
                bodies: vec![Body {
                    mesh,
                    placement: DAffine3::IDENTITY,
                    role: BodyRole::Part,
                    skin: None,
                }],
                spare: Vec::new(),
                supports: None,
                frame: DAffine3::IDENTITY,
            },
            facts,
            warnings: Vec::new(),
            places: Vec::new(),
        })
    }
}

/// A count with a comma between each group of three digits.
pub(crate) fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}
