// SPDX-License-Identifier: GPL-3.0-only
//! Parameter values and their units.

use std::collections::HashSet;
use std::path::PathBuf;

use glam::DVec3;
use vulcan_geom::Spot;

use crate::{ObjectId, ParamName, ParamValues};

#[cfg(test)]
mod tests;

/// The physical unit of a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Unit {
    /// A plain number: a count, a ratio or a factor.
    Dimensionless,
    /// A price of one litre, in the currency of the person who types it.
    MoneyPerLitre,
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
    /// A force in newtons.
    Newton,
    /// An area in square millimetres.
    SquareMillimetre,
}

impl Unit {
    /// The unit's symbol: empty for a plain number and for a price, whose currency is not known,
    /// else `mm`, `rad`, `s`, `mm_per_s`,
    /// `celsius`, `g_per_ml`, `n` or `mm2`.
    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Dimensionless | Unit::MoneyPerLitre => "",
            Unit::Millimetre => "mm",
            Unit::Radian => "rad",
            Unit::Second => "s",
            Unit::MillimetrePerSecond => "mm_per_s",
            Unit::Celsius => "celsius",
            Unit::GramPerMillilitre => "g_per_ml",
            Unit::Newton => "n",
            Unit::SquareMillimetre => "mm2",
        }
    }
}

/// One item of a list of items.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// The number that names the item in its list: above zero, kept when the list is re-ordered,
    /// and held by no other item of the list.
    pub number: u32,
    /// The id of the item's kind.
    pub kind: ParamName,
    /// Whether the item is in effect.
    pub on: bool,
    /// The values of the kind's settings, by name.
    pub values: ParamValues,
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
    /// numbers, choices, 3D points, rotations, spots, file paths and meshes.
    List(Vec<Value>),
    /// An ordered list of items, each of one of the parameter's kinds.
    Items(Vec<Item>),
    /// A place on a model and the direction it faces.
    Spot {
        /// The position in millimetres, in imported coordinates.
        at: DVec3,
        /// The direction, of length 1, in imported coordinates.
        facing: DVec3,
        /// The number of the surface the place is on: the step that made it, 0 for the imported
        /// surface.
        origin: u32,
    },
}

impl Value {
    /// The place a [`Value::Spot`] holds.
    pub fn as_spot(&self) -> Option<Spot> {
        match *self {
            Value::Spot { at, facing, origin } => Some(Spot { at, facing, origin }),
            _ => None,
        }
    }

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
            Value::Items(_) => "items",
            Value::Spot { .. } => "spot",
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
