// SPDX-License-Identifier: AGPL-3.0-only
//! The step that cuts a plate into layers, and the project that starts with it.

use vulcan_graph::built_in_name as name;
use vulcan_graph::scene::{self, SLICE};
use vulcan_graph::step::{Carries, InputDef, InputFrom, StepType, Work};
use vulcan_graph::{
    Catalog, Document, KindId, KindSchema, ParamDef, ParamGroup, ParamName, ParamSchema, ParamType,
    ParamValues, QualifiedName, Unit, Value,
};
use vulcan_profile::{Group, Kind, MachineValues, Profile, fields};

/// The Slice step. A command runs it; its settings are the resin values in use and the fixes made
/// to the layers, which are no part of a resin.
pub(crate) struct Slice {
    schema: KindSchema,
    inputs: [InputDef; 1],
}

impl Slice {
    pub(crate) fn new() -> Slice {
        let resin = fields(Kind::Resin);
        let mut groups = [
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
        })
        .to_vec();
        let fixes = layer_fixes();
        groups.push(ParamGroup {
            id: QualifiedName::parse("slice.repair").expect("a built-in group id is valid"),
            label: "Layer fixes".to_owned(),
            params: fixes.iter().map(|def| def.name.clone()).collect(),
        });
        let defs = resin.iter().map(|field| field.def.clone()).chain(fixes);
        let params = ParamSchema::new(defs.collect())
            .and_then(|params| params.with_groups(groups))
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

/// The settings of the fixes that slicing makes to the layers.
fn layer_fixes() -> [ParamDef; 3] {
    let setting = |name: &str, label: &str, ty, default, help: &str| ParamDef {
        name: ParamName::new(name).expect("a built-in setting name is valid"),
        label: label.to_owned(),
        ty,
        default: Some(default),
        help: help.to_owned(),
    };
    let area = ParamType::Number {
        unit: Unit::SquareMillimetre,
        min: 0.0,
        max: 1.0,
    };
    let none = Value::Number {
        value: 0.0,
        unit: Unit::SquareMillimetre,
    };
    [
        setting(
            "remove_specks",
            "Skip tiny islands",
            area,
            none,
            "Leaves out tiny dots up to this size that nothing holds up (islands); 0 keeps all.",
        ),
        setting(
            "join_gaps",
            "Close gaps",
            ParamType::Int { min: 0, max: 2 },
            Value::Int(0),
            "Fills breaks in the print that are up to this many layers high, 2 at most; 0 closes \
             none. Moving parts may stick together.",
        ),
        setting(
            "skip_empty",
            "Skip empty",
            ParamType::Bool,
            Value::Bool(false),
            "Leaves layers with nothing in them out of the print file; what is above moves down.",
        ),
    ]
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

/// A new project: one plate for `machine` with its Slice step. Without a machine the plate names
/// none and has the size every plate starts with, which is only drawn. `catalog` holds the scene
/// kinds and the step kinds of this crate.
pub fn new_project(catalog: &Catalog, machine: Option<&Profile>) -> Document {
    let mut plate = ParamValues::new();
    if let Some(machine) = machine {
        plate.insert(name("machine"), Value::Text(machine.to_text()));
        let size = MachineValues::of(machine).size_mm;
        plate.insert(name("size"), Value::Point3(size));
    }
    let slice = KindId::parse(SLICE).expect("a built-in kind id is valid");
    scene::new_document_with(catalog, plate, &slice, ParamValues::new())
}
