// SPDX-License-Identifier: AGPL-3.0-only
//! The keys results are stored under, and the part of the placement each result depends on.

use glam::{DAffine3, DVec3};

use crate::step::{PlacementUse, StepType};
use crate::{Object, ObjectId, Unit, Value};

/// What a stored result is found by.
pub(super) type Key = blake3::Hash;

/// The steps per millimetre of the grid matrices are rounded to, about one nanometre apart.
const GRID: f64 = (1u64 << 30) as f64;

/// `matrix` rounded to the grid, so that rounding noise gives neither a new key nor other bytes.
pub(super) fn snap(matrix: DAffine3) -> DAffine3 {
    // Adding zero turns a negative zero into a positive one.
    let columns = matrix.to_cols_array();
    DAffine3::from_cols_array(&columns.map(|value| (value * GRID).round() / GRID + 0.0))
}

/// The plate-to-plate matrix that takes the placement a step does not read off its inputs, and the
/// one that puts it back. `frame` is the frame of the first input.
pub(super) fn correction(reads: PlacementUse, frame: DAffine3) -> (DAffine3, DAffine3) {
    match reads {
        PlacementUse::Nothing => (frame.inverse(), frame),
        PlacementUse::TurnScaleHeight => {
            let sideways = DVec3::new(frame.translation.x, frame.translation.y, 0.0);
            (
                DAffine3::from_translation(-sideways),
                DAffine3::from_translation(sideways),
            )
        }
        PlacementUse::Everything => (DAffine3::IDENTITY, DAffine3::IDENTITY),
    }
}

/// The key of the result of a shape step. `frame` is its first input's frame without the undeclared
/// placement, and each input is its key and its frame relative to the first.
pub(super) fn step_key(
    step: &dyn StepType,
    object: &Object,
    frame: DAffine3,
    inputs: &[Option<(Key, DAffine3)>],
) -> Key {
    let mut hasher = blake3::Hasher::new();
    add_text(&mut hasher, &step.schema().id.to_string());
    hasher.update(&step.version().to_le_bytes());
    for def in step.schema().params.defs() {
        add_text(&mut hasher, def.name.as_str());
        add_value(&mut hasher, object.value(&def.name));
    }
    for input in inputs {
        match input {
            Some((key, relative)) => {
                hasher.update(&[1]);
                hasher.update(key.as_bytes());
                add_matrix(&mut hasher, *relative);
            }
            None => {
                hasher.update(&[0]);
            }
        }
    }
    add_matrix(&mut hasher, frame);
    hasher.finalize()
}

/// The key a frozen step's saved result is stored under.
pub(super) fn kept_key(meshes: &[blake3::Hash], numbers: &[f64]) -> Key {
    let mut hasher = blake3::Hasher::new();
    add_text(&mut hasher, "kept");
    add_length(&mut hasher, meshes.len());
    for mesh in meshes {
        hasher.update(mesh.as_bytes());
    }
    add_numbers(&mut hasher, numbers);
    hasher.finalize()
}

fn add_text(hasher: &mut blake3::Hasher, text: &str) {
    add_length(hasher, text.len());
    hasher.update(text.as_bytes());
}

/// Adds a tag for the type of `value`, then the value: numbers little-endian, and whatever varies in
/// length after its length.
fn add_value(hasher: &mut blake3::Hasher, value: Option<&Value>) {
    let Some(value) = value else {
        add_tag(hasher, 0);
        return;
    };
    match value {
        Value::Bool(flag) => {
            add_tag(hasher, 1);
            add_tag(hasher, u8::from(*flag));
        }
        Value::Int(int) => {
            add_tag(hasher, 2);
            hasher.update(&int.to_le_bytes());
        }
        Value::Number { value, unit } => {
            add_tag(hasher, 3);
            add_tag(
                hasher,
                match unit {
                    Unit::Dimensionless => 0,
                    Unit::Millimetre => 1,
                    Unit::Radian => 2,
                    Unit::Second => 3,
                    Unit::MillimetrePerSecond => 4,
                    Unit::Celsius => 5,
                    Unit::GramPerMillilitre => 6,
                },
            );
            hasher.update(&value.to_le_bytes());
        }
        Value::Text(text) => {
            add_tag(hasher, 4);
            add_text(hasher, text);
        }
        Value::Choice(id) => {
            add_tag(hasher, 5);
            add_text(hasher, id);
        }
        Value::Point3(at) => {
            add_tag(hasher, 6);
            add_numbers(hasher, &at.to_array());
        }
        Value::Rotation(angles) => {
            add_tag(hasher, 7);
            add_numbers(hasher, &angles.to_array());
        }
        Value::Ref(target) => {
            add_tag(hasher, 8);
            // Zero is no object's id.
            hasher.update(&target.map_or(0, ObjectId::raw).to_le_bytes());
        }
        Value::RefList(targets) => {
            add_tag(hasher, 9);
            add_length(hasher, targets.len());
            for target in targets {
                hasher.update(&target.raw().to_le_bytes());
            }
        }
        Value::Path(path) => {
            add_tag(hasher, 10);
            add_text(hasher, &path.to_string_lossy());
        }
        Value::Mesh(mesh) => {
            add_tag(hasher, 11);
            hasher.update(mesh.as_bytes());
        }
        Value::List(items) => {
            add_tag(hasher, 12);
            add_length(hasher, items.len());
            for item in items {
                add_value(hasher, Some(item));
            }
        }
    }
}

fn add_tag(hasher: &mut blake3::Hasher, tag: u8) {
    hasher.update(&[tag]);
}

fn add_length(hasher: &mut blake3::Hasher, length: usize) {
    hasher.update(&(length as u64).to_le_bytes());
}

fn add_numbers(hasher: &mut blake3::Hasher, numbers: &[f64]) {
    for number in numbers {
        hasher.update(&number.to_le_bytes());
    }
}

fn add_matrix(hasher: &mut blake3::Hasher, matrix: DAffine3) {
    add_numbers(hasher, &snap(matrix).to_cols_array());
}
