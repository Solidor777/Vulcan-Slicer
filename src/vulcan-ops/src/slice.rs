// SPDX-License-Identifier: AGPL-3.0-only
//! The step that cuts a plate into layers, and the project that starts with it.

use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{self, SLICE};
use vulcan_graph::step::{Carries, InputDef, InputFrom, StepType, Work};
use vulcan_graph::{
    Catalog, Document, KindId, KindSchema, ParamGroup, ParamSchema, ParamValues, QualifiedName,
    Value,
};
use vulcan_profile::{Group, Kind, MachineValues, fields, photon_p1_max};

/// The Slice step. A command runs it; its settings are the resin values in use.
pub(crate) struct Slice {
    schema: KindSchema,
    inputs: [InputDef; 1],
}

impl Slice {
    pub(crate) fn new() -> Slice {
        let resin = fields(Kind::Resin);
        let groups = [
            (Group::Exposure, "resin.exposure", "Exposure"),
            (Group::Movement, "resin.movement", "Movement"),
            (Group::AntiAliasing, "resin.anti_aliasing", "Anti-aliasing"),
            (Group::Resin, "resin.resin", "Resin"),
        ]
        .map(|(group, id, label)| ParamGroup {
            id: QualifiedName::parse(id).expect("a built-in group id is valid"),
            label: label.to_owned(),
            params: resin
                .iter()
                // The machine's name has no group of its own and stands with the resin's.
                .filter(|field| field.group.unwrap_or(Group::Resin) == group)
                .map(|field| field.def.name.clone())
                .collect(),
        });
        let params = ParamSchema::new(resin.iter().map(|field| field.def.clone()).collect())
            .and_then(|params| params.with_groups(groups.to_vec()))
            .expect("the Slice schema is valid");
        Slice {
            schema: KindSchema {
                id: KindId::parse(SLICE).expect("a built-in kind id is valid"),
                label: "Slice".to_owned(),
                params,
            },
            inputs: [InputDef {
                name: name("input"),
                label: "Input".to_owned(),
                needed: false,
                carries: Carries::Plate,
                from: InputFrom::Step,
            }],
        }
    }
}

impl StepType for Slice {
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
        Carries::Layers
    }

    fn work(&self) -> Work<'_> {
        Work::OnCommand
    }
}

/// A new project: one plate for the built-in machine with its Slice step. `catalog` holds the
/// scene kinds and the step kinds of this crate.
pub fn new_project(catalog: &Catalog) -> Document {
    let machine = photon_p1_max();
    let plate = ParamValues::from([
        (name("machine"), Value::Text(machine.to_text())),
        (
            name("size"),
            Value::Point3(MachineValues::of(&machine).size_mm),
        ),
    ]);
    let slice = KindId::parse(SLICE).expect("a built-in kind id is valid");
    scene::new_document_with(catalog, plate, &slice, ParamValues::new())
}
