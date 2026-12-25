// SPDX-License-Identifier: GPL-3.0-only
//! Parameter values and their units.

use std::collections::HashSet;
use std::path::PathBuf;

use glam::DVec3;

use crate::ObjectId;

#[cfg(test)]
mod tests;

/// The physical unit of a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Unit {
    /// A plain number: a count, a ratio or a factor.
    Dimensionless,
    /// A length in millimetres.
    Millimetre,
    /// An angle in radians.
    Radian,
    /// A time in seconds.
    Second,
    /// A speed in millimetres per second.
    MillimetrePerSecond,
    /// A temperature in degrees Celsius.
    Celsius,
    /// A density in grams per millilitre.
    GramPerMillilitre,
}

impl Unit {
    /// The unit's symbol: empty for a plain number, else `mm`, `rad`, `s`, `mm_per_s`,
    /// `celsius` or `g_per_ml`.
    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Dimensionless => "",
            Unit::Millimetre => "mm",
            Unit::Radian => "rad",
            Unit::Second => "s",
            Unit::MillimetrePerSecond => "mm_per_s",
            Unit::Celsius => "celsius",
            Unit::GramPerMillilitre => "g_per_ml",
        }
    }
}

/// One parameter value of an object, a command or a message.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// True or false.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A real number in the stated unit.
    Number {
        /// The magnitude, in `unit`.
        value: f64,
        /// The unit of `value`.
        unit: Unit,
    },
    /// Free text.
    Text(String),
    /// The id of one option of a choice parameter.
    Choice(String),
    /// A position in 3D space in millimetres.
    Point3(DVec3),
    /// A 3D rotation as angles in radians about world X, then Y, then Z.
    Rotation(DVec3),
    /// A reference to another object, or none.
    Ref(Option<ObjectId>),
    /// References to other objects, in order.
    RefList(Vec<ObjectId>),
    /// A file path.
    Path(PathBuf),
    /// The hash of a stored mesh.
    Mesh(blake3::Hash),
    /// An ordered list of values. A parameter of list type holds only booleans, whole numbers,
    /// numbers, choices, 3D points and rotations.
    List(Vec<Value>),
}

impl Value {
    /// A length of `value` millimetres.
    pub fn mm(value: f64) -> Value {
        Value::Number {
            value,
            unit: Unit::Millimetre,
        }
    }

    /// An angle of `value` radians.
    pub fn rad(value: f64) -> Value {
        Value::Number {
            value,
            unit: Unit::Radian,
        }
    }

    /// A number with no unit.
    pub fn number(value: f64) -> Value {
        Value::Number {
            value,
            unit: Unit::Dimensionless,
        }
    }

    /// The token naming this value's type, as schema errors report it.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Number { .. } => "number",
            Value::Text(_) => "text",
            Value::Choice(_) => "choice",
            Value::Point3(_) => "point3",
            Value::Rotation(_) => "rotation",
            Value::Ref(_) => "ref",
            Value::RefList(_) => "ref_list",
            Value::Path(_) => "path",
            Value::Mesh(_) => "mesh",
            Value::List(_) => "list",
        }
    }

    /// Adds the meshes the value names to `into`.
    pub(crate) fn add_meshes(&self, into: &mut HashSet<blake3::Hash>) {
        match self {
            Value::Mesh(mesh) => {
                into.insert(*mesh);
            }
            Value::List(items) => items.iter().for_each(|item| item.add_meshes(into)),
            _ => {}
        }
    }
}
