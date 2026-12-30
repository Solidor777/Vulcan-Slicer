// SPDX-License-Identifier: AGPL-3.0-only
//! One profile: its values, its file text and what is still to be done with it.

use std::collections::BTreeSet;

use glam::DVec3;
use serde_json::{Map, Value as Json, json};
use vulcan_graph::{Item, ItemKind, ParamName, ParamType, ParamValues, SchemaError, Value};

use crate::values::file_ending;
use crate::{Field, Kind, ProfileError, fields};

#[cfg(test)]
mod tests;

/// The version of the profile file this program writes and the newest it reads.
const VERSION: u64 = 1;

/// The settings of one machine, resin, support type or rule list.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    /// What the profile describes.
    pub kind: Kind,
    /// The name a person picks it by.
    pub name: String,
    /// A value for every setting of the kind.
    pub values: ParamValues,
    /// The settings taken from another machine that nobody has confirmed yet.
    pub to_check: BTreeSet<ParamName>,
    /// The name of the profile this one was copied from for another machine.
    pub copied_from: Option<String>,
}

impl Profile {
    /// A profile holding the starting value of every setting.
    pub fn new(kind: Kind, name: &str) -> Profile {
        Profile {
            kind,
            name: name.to_owned(),
            values: fields(kind)
                .iter()
                .filter_map(|field| Some((field.def.name.clone(), field.def.default.clone()?)))
                .collect(),
            to_check: BTreeSet::new(),
            copied_from: None,
        }
    }

    /// Reads the JSON of a profile file.
    ///
    /// A setting the file leaves out is not filled in when 0 means that for it, and holds its
    /// starting value otherwise.
    pub fn from_text(text: &str) -> Result<Profile, ProfileError> {
        let file: Json = serde_json::from_str(text).map_err(|_| ProfileError::NotAProfile)?;
        let kind = Kind::ALL
            .into_iter()
            .find(|kind| file["vulcan"].as_str() == Some(kind.token()))
            .ok_or(ProfileError::NotAProfile)?;
        match file["version"].as_u64() {
            Some(VERSION) => {}
            Some(newer) if newer > VERSION => return Err(ProfileError::Newer),
            _ => return Err(ProfileError::NotAProfile),
        }
        let name = file["name"].as_str().ok_or(ProfileError::NotAProfile)?;
        let mut profile = Profile::new(kind, name);
        for field in fields(kind).iter().filter(|field| field.zero_is_empty) {
            if let Some(Value::Number { value, .. }) = profile.values.get_mut(&field.def.name) {
                *value = 0.0;
            }
        }
        let values = file["values"]
            .as_object()
            .ok_or(ProfileError::NotAProfile)?;
        for (name, json) in values {
            let field = named(kind, name)?;
            let value = value_of(&field.def.ty, json).map_err(|reason| ProfileError::Field {
                label: field.def.label.clone(),
                reason,
            })?;
            profile.set(&field.def.name, value)?;
        }
        if let Some(marks) = file.get("to_check") {
            for mark in marks.as_array().ok_or(ProfileError::NotAProfile)? {
                let name = mark.as_str().ok_or(ProfileError::NotAProfile)?;
                profile.to_check.insert(named(kind, name)?.def.name.clone());
            }
        }
        profile.copied_from = file["copied_from"].as_str().map(str::to_owned);
        Ok(profile)
    }

    /// The JSON of the profile's file. Settings not filled in are left out; a point of which some
    /// parts are filled in is kept.
    pub fn to_text(&self) -> String {
        let values: Map<String, Json> = self
            .values
            .iter()
            .filter(|(name, value)| {
                fields(self.kind).iter().any(|field| {
                    let part_filled =
                        matches!(value, Value::Point3(typed) if *typed != DVec3::ZERO);
                    field.def.name == **name && (!field.is_empty(value) || part_filled)
                })
            })
            .filter_map(|(name, value)| Some((name.as_str().to_owned(), json_of(value)?)))
            .collect();
        let mut file = json!({
            "vulcan": self.kind.token(),
            "version": VERSION,
            "name": self.name,
            "values": values,
        });
        if !self.to_check.is_empty() {
            file["to_check"] = self.to_check.iter().map(ParamName::as_str).collect();
        }
        if let Some(source) = &self.copied_from {
            file["copied_from"] = json!(source);
        }
        format!("{file:#}")
    }

    /// Changes one setting and clears its check mark.
    pub fn set(&mut self, field: &ParamName, value: Value) -> Result<(), ProfileError> {
        let known = named(self.kind, field.as_str())?;
        known
            .def
            .check(&value)
            .map_err(|error| ProfileError::Field {
                label: known.def.label.clone(),
                reason: reason_of(&error),
            })?;
        self.values.insert(field.clone(), value);
        self.to_check.remove(field);
        Ok(())
    }

    /// The settings that have to be filled in and are not.
    pub fn missing(&self) -> Vec<&'static Field> {
        fields(self.kind)
            .iter()
            .filter(|field| {
                let name = field.def.name.as_str();
                // An ending of points and spaces alone names none, as an empty one does.
                if name == "file_ending" {
                    let typed = self.value(name);
                    return matches!(typed, Some(Value::Text(typed)) if file_ending(typed).is_empty());
                }
                if field.needed {
                    return self.value(name).is_none_or(|value| field.is_empty(value));
                }
                // A second lift that moves needs a speed to climb at and one to come down at.
                ["_lift_2_speed", "_return_2_speed"]
                    .iter()
                    .find_map(|end| name.strip_suffix(end))
                    .is_some_and(|prefix| {
                        let zero = |name: &str| {
                            matches!(self.value(name), Some(Value::Number { value: 0.0, .. }))
                        };
                        zero(name) && !zero(&format!("{prefix}_lift_2"))
                    })
            })
            .collect()
    }

    /// A copy of this resin for `machine`, called `name`, with every filled in setting that
    /// depends on the machine marked to be checked.
    pub fn for_machine(&self, machine: &Profile, name: &str) -> Profile {
        let mut copy = self.clone();
        copy.name = name.to_owned();
        copy.copied_from = Some(self.name.clone());
        for field in fields(self.kind) {
            let value = copy.values.get(&field.def.name);
            if field.of_machine && value.is_some_and(|value| !field.is_empty(value)) {
                copy.to_check.insert(field.def.name.clone());
            } else if field.def.name.as_str() == "machine" {
                copy.values
                    .insert(field.def.name.clone(), Value::Text(machine.name.clone()));
            }
        }
        copy
    }

    /// The value of the setting called `name`.
    pub(crate) fn value(&self, name: &str) -> Option<&Value> {
        self.values
            .iter()
            .find_map(|(known, value)| (known.as_str() == name).then_some(value))
    }
}

/// The setting of `kind` called `name`.
fn named(kind: Kind, name: &str) -> Result<&'static Field, ProfileError> {
    fields(kind)
        .iter()
        .find(|field| field.def.name.as_str() == name)
        .ok_or_else(|| ProfileError::Field {
            label: name.to_owned(),
            reason: "is not a setting of this profile".to_owned(),
        })
}

/// What is wrong with a refused value, to follow the setting's label.
fn reason_of(error: &SchemaError) -> String {
    match error {
        SchemaError::OutOfRange { min, max, .. } => format!("must be from {min} to {max}"),
        SchemaError::IntOutOfRange { min, max, .. } => format!("must be from {min} to {max}"),
        SchemaError::TextTooLong { max_chars, .. } => {
            format!("must be at most {max_chars} characters long")
        }
        SchemaError::UnknownChoice { found, .. } => format!("has no option called {found}"),
        SchemaError::NotFinite { .. } => "must be a finite number".to_owned(),
        SchemaError::Item { number, fault } => format!("item {number} {}", reason_of(fault)),
        _ => WRONG_KIND.to_owned(),
    }
}

/// What is wrong with a value of another type than the setting's.
const WRONG_KIND: &str = "holds the wrong kind of value";

/// The value a file's plain JSON gives a setting of type `ty`, or what is wrong with it, to follow
/// the setting's label.
fn value_of(ty: &ParamType, json: &Json) -> Result<Value, String> {
    if let ParamType::Items { kinds, .. } = ty {
        return items_of(ty, kinds, json);
    }
    plain_value_of(ty, json).ok_or_else(|| WRONG_KIND.to_owned())
}

/// The list of items of the file's JSON, numbered from 1 in the file's order.
fn items_of(ty: &ParamType, kinds: &[ItemKind], json: &Json) -> Result<Value, String> {
    let wrong = || WRONG_KIND.to_owned();
    let mut items: Vec<Item> = Vec::new();
    for json in json.as_array().ok_or_else(wrong)? {
        let kind = kinds
            .iter()
            .find(|kind| json["kind"].as_str() == Some(kind.id.as_str()))
            .ok_or_else(wrong)?;
        let mut given = ParamValues::new();
        for (name, json) in json["values"].as_object().ok_or_else(wrong)? {
            let def = kind
                .params
                .defs()
                .iter()
                .find(|def| def.name.as_str() == name)
                .ok_or_else(wrong)?;
            given.insert(def.name.clone(), value_of(&def.ty, json)?);
        }
        let mut item = ty
            .new_item(&kind.id, &given, &items)
            .map_err(|error| reason_of(&error))?;
        item.on = json["on"].as_bool().ok_or_else(wrong)?;
        items.push(item);
    }
    Ok(Value::Items(items))
}

/// The value of a setting that holds no items, when the JSON has the right form.
fn plain_value_of(ty: &ParamType, json: &Json) -> Option<Value> {
    Some(match ty {
        ParamType::Bool => Value::Bool(json.as_bool()?),
        ParamType::Int { .. } => Value::Int(json.as_i64()?),
        ParamType::Number { unit, .. } => Value::Number {
            value: json.as_f64()?,
            unit: *unit,
        },
        ParamType::Text { .. } => Value::Text(json.as_str()?.to_owned()),
        ParamType::Choice { .. } => Value::Choice(json.as_str()?.to_owned()),
        ParamType::Point3 => {
            let [x, y, z] = json.as_array()?.as_slice() else {
                return None;
            };
            Value::Point3([x.as_f64()?, y.as_f64()?, z.as_f64()?].into())
        }
        _ => return None,
    })
}

/// The plain JSON of a value, for the types a profile setting has.
fn json_of(value: &Value) -> Option<Json> {
    Some(match value {
        Value::Bool(flag) => json!(flag),
        Value::Int(int) => json!(int),
        Value::Number { value, .. } => json!(value),
        Value::Text(text) | Value::Choice(text) => json!(text),
        Value::Point3(at) => json!(at.to_array()),
        Value::Items(items) => items
            .iter()
            .map(|item| {
                let values: Map<String, Json> = item
                    .values
                    .iter()
                    .filter_map(|(name, value)| Some((name.as_str().to_owned(), json_of(value)?)))
                    .collect();
                json!({"kind": item.kind.as_str(), "on": item.on, "values": values})
            })
            .collect(),
        _ => return None,
    })
}
