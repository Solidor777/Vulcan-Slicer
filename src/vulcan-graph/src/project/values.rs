// SPDX-License-Identifier: GPL-3.0-only
//! Values to and from JSON.
//!
//! Each value is a one-key object whose key names its type and unit, such as `{"mm": 25.0}`, so a
//! file states the unit of every number it holds and a record reads without its schema.

use glam::DVec3;
use serde_json::{Map, Value as Json, json};

use crate::{ObjectId, ParamName, ParamValues, Unit, Value};

/// The pretty-printed bytes of a JSON entry.
pub(super) fn bytes(json: &Json) -> Vec<u8> {
    format!("{json:#}").into_bytes()
}

/// The JSON in `bytes`, or `None` when they hold none.
pub(super) fn parse(bytes: &[u8]) -> Option<Json> {
    serde_json::from_slice(bytes).ok()
}

/// A point as a three-number array.
pub(super) fn point(point: DVec3) -> Json {
    json!(point.to_array())
}

/// Reads an array of exactly three numbers.
pub(super) fn point_from_json(json: &Json) -> Option<DVec3> {
    match json.as_array()?.as_slice() {
        [x, y, z] => Some(DVec3::new(x.as_f64()?, y.as_f64()?, z.as_f64()?)),
        _ => None,
    }
}

/// Reads an object id: a whole number above zero.
pub(super) fn object_id(json: &Json) -> Option<ObjectId> {
    ObjectId::from_raw(json.as_u64()?)
}

/// The JSON form of `value`.
pub fn value_to_json(value: &Value) -> Json {
    match value {
        Value::Bool(flag) => json!({ "bool": flag }),
        Value::Int(int) => json!({ "int": int }),
        Value::Number { value, unit } => {
            let key = match unit {
                Unit::Dimensionless => "number",
                Unit::Millimetre => "mm",
                Unit::Radian => "rad",
                Unit::Second => "s",
                Unit::MillimetrePerSecond => "mm_per_s",
                Unit::Celsius => "celsius",
                Unit::GramPerMillilitre => "g_per_ml",
            };
            json!({ key: value })
        }
        Value::Text(text) => json!({ "text": text }),
        Value::Choice(id) => json!({ "choice": id }),
        Value::Point3(at) => json!({ "point3_mm": point(*at) }),
        Value::Rotation(angles) => json!({ "rotation_rad": point(*angles) }),
        Value::Ref(target) => json!({ "ref": target.map(ObjectId::raw) }),
        Value::RefList(targets) => {
            json!({ "refs": targets.iter().map(|id| id.raw()).collect::<Vec<_>>() })
        }
        Value::Path(path) => json!({ "path": path.to_string_lossy() }),
        Value::Mesh(mesh) => json!({ "mesh": mesh.to_hex().as_str() }),
        Value::List(items) => {
            json!({ "list": items.iter().map(value_to_json).collect::<Vec<_>>() })
        }
    }
}

/// Reads a value from its one-key JSON form.
pub fn value_from_json(json: &Json) -> Option<Value> {
    let form = json.as_object().filter(|form| form.len() == 1)?;
    let (key, inner) = form.iter().next()?;
    Some(match key.as_str() {
        "bool" => Value::Bool(inner.as_bool()?),
        "int" => Value::Int(inner.as_i64()?),
        "number" => Value::number(inner.as_f64()?),
        "mm" => Value::mm(inner.as_f64()?),
        "rad" => Value::rad(inner.as_f64()?),
        "s" => Value::Number {
            value: inner.as_f64()?,
            unit: Unit::Second,
        },
        "mm_per_s" => Value::Number {
            value: inner.as_f64()?,
            unit: Unit::MillimetrePerSecond,
        },
        "celsius" => Value::Number {
            value: inner.as_f64()?,
            unit: Unit::Celsius,
        },
        "g_per_ml" => Value::Number {
            value: inner.as_f64()?,
            unit: Unit::GramPerMillilitre,
        },
        "text" => Value::Text(inner.as_str()?.to_owned()),
        "choice" => Value::Choice(inner.as_str()?.to_owned()),
        "point3_mm" => Value::Point3(point_from_json(inner)?),
        "rotation_rad" => Value::Rotation(point_from_json(inner)?),
        "ref" if inner.is_null() => Value::Ref(None),
        "ref" => Value::Ref(Some(object_id(inner)?)),
        "refs" => Value::RefList(
            inner
                .as_array()?
                .iter()
                .map(object_id)
                .collect::<Option<_>>()?,
        ),
        "path" => Value::Path(inner.as_str()?.into()),
        "mesh" => Value::Mesh(blake3::Hash::from_hex(inner.as_str()?).ok()?),
        "list" => Value::List(
            inner
                .as_array()?
                .iter()
                .map(value_from_json)
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

/// The JSON form of a map from parameter names to values.
pub(super) fn map_to_json(values: &ParamValues) -> Json {
    Json::Object(
        values
            .iter()
            .map(|(name, value)| (name.as_str().to_owned(), value_to_json(value)))
            .collect::<Map<_, _>>(),
    )
}

/// Reads a map from parameter names to values.
pub(super) fn map_from_json(json: &Json) -> Option<ParamValues> {
    json.as_object()?
        .iter()
        .map(|(name, value)| Some((ParamName::new(name).ok()?, value_from_json(value)?)))
        .collect()
}
