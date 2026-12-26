// SPDX-License-Identifier: GPL-3.0-only
//! Parameter definitions and the schemas built from them.
//!
//! A schema states which parameters an object kind or a command takes, the type and unit of each,
//! and its limits. Every value entering a document is checked against one, so a document never
//! holds a value its kind does not define.

use std::collections::{BTreeMap, BTreeSet};

use crate::{Item, KindId, ParamName, QualifiedName, Unit, Value};

#[cfg(test)]
mod tests;

/// Parameter values by name, sorted by name.
pub type ParamValues = BTreeMap<ParamName, Value>;

/// One option of a choice parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct ChoiceOption {
    /// The option's id, stored in the document. It follows the parameter-name rules.
    pub id: String,
    /// The option's English text.
    pub label: String,
}

/// How far from 1 the length of a spot's direction may be.
const DIRECTION_TOLERANCE: f64 = 1e-6;

/// One kind of item that a list of items may hold.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemKind {
    /// The kind's id, stored in each item of the kind.
    pub id: ParamName,
    /// The kind's English text.
    pub label: String,
    /// The settings an item of the kind holds. No setting is a list of items, a reference, a
    /// mesh or a file path, or a list of meshes or file paths.
    pub params: ParamSchema,
}

/// The type of a parameter and its limits.
#[derive(Debug, Clone, PartialEq)]
pub enum ParamType {
    /// True or false.
    Bool,
    /// A whole number from `min` to `max`, both included.
    Int {
        /// The smallest allowed value.
        min: i64,
        /// The largest allowed value.
        max: i64,
    },
    /// A real number in `unit` from `min` to `max`, both included.
    Number {
        /// The unit a value must carry.
        unit: Unit,
        /// The smallest allowed value, in `unit`.
        min: f64,
        /// The largest allowed value, in `unit`.
        max: f64,
    },
    /// Text of at most `max_chars` characters.
    Text {
        /// Whether the text may span lines.
        multiline: bool,
        /// The longest allowed text, in characters.
        max_chars: usize,
    },
    /// One of a fixed list of options.
    Choice {
        /// The options, in display order.
        options: Vec<ChoiceOption>,
    },
    /// A position in 3D space in millimetres.
    Point3,
    /// A 3D rotation as angles in radians about world X, then Y, then Z.
    Rotation,
    /// A reference to an object.
    Ref {
        /// The kinds the target may have. Empty means any kind.
        kinds: Vec<KindId>,
        /// Whether the reference may be empty.
        optional: bool,
    },
    /// An ordered list of references to objects.
    RefList {
        /// The kinds each target may have. Empty means any kind.
        kinds: Vec<KindId>,
    },
    /// A file path.
    FilePath {
        /// Whether the path names a file to write.
        save: bool,
        /// The file extensions offered, without the dot. Empty means any file.
        extensions: Vec<String>,
    },
    /// The hash of a stored mesh.
    Mesh,
    /// An ordered list of items of one type, with a length limit.
    ///
    /// The item type is `Bool`, `Int`, `Number`, `Text`, `Choice`, `Point3`, `Rotation`, `Spot`,
    /// `FilePath` or `Mesh`: no references, so a list never names another object.
    List {
        /// The type of every item.
        item: Box<ParamType>,
        /// The fewest items allowed.
        min_len: usize,
        /// The most items allowed.
        max_len: usize,
    },
    /// An ordered list of items, each of one of the kinds, with a length limit.
    Items {
        /// The kinds an item may be of.
        kinds: Vec<ItemKind>,
        /// The most items allowed.
        max_len: usize,
    },
    /// A place on a model and the direction it faces.
    Spot,
    /// Any value. The command that declares it checks the value against the target object's
    /// schema.
    Any,
}

impl ParamType {
    /// The `Value::type_name` token of the one variant this type accepts, or `None` for the type
    /// that accepts every variant.
    pub fn value_type_name(&self) -> Option<&'static str> {
        Some(match self {
            ParamType::Bool => "bool",
            ParamType::Int { .. } => "int",
            ParamType::Number { .. } => "number",
            ParamType::Text { .. } => "text",
            ParamType::Choice { .. } => "choice",
            ParamType::Point3 => "point3",
            ParamType::Rotation => "rotation",
            ParamType::Ref { .. } => "ref",
            ParamType::RefList { .. } => "ref_list",
            ParamType::FilePath { .. } => "path",
            ParamType::Mesh => "mesh",
            ParamType::List { .. } => "list",
            ParamType::Items { .. } => "items",
            ParamType::Spot => "spot",
            ParamType::Any => return None,
        })
    }

    /// A new item of the kind `kind` for the list `list`: switched on, numbered one above the
    /// highest number in the list, and holding the values `given` with each missing setting at
    /// its default.
    ///
    /// A type that is not a list of items has no kinds.
    pub fn new_item(
        &self,
        kind: &ParamName,
        given: &ParamValues,
        list: &[Item],
    ) -> Result<Item, SchemaError> {
        let number = list.iter().map(|item| item.number).max().unwrap_or(0) + 1;
        let kinds = match self {
            ParamType::Items { kinds, .. } => kinds.as_slice(),
            _ => &[],
        };
        let schema = item_schema(kinds, number, kind)?;
        let values = schema.resolve(given).map_err(|fault| SchemaError::Item {
            number,
            fault: Box::new(fault),
        })?;
        Ok(Item {
            number,
            kind: kind.clone(),
            on: true,
            values,
        })
    }

    /// The reason token for a definition no value could satisfy or that is malformed, if any.
    fn definition_fault(&self) -> Option<&'static str> {
        match self {
            ParamType::Int { min, max } if min > max => Some("inverted_range"),
            ParamType::Number { min, max, .. } if min > max => Some("inverted_range"),
            ParamType::Number { min, max, .. } if !(min.is_finite() && max.is_finite()) => {
                Some("non_finite_bound")
            }
            ParamType::Choice { options } if options.is_empty() => Some("empty_choice_list"),
            ParamType::Choice { options }
                if options.iter().any(|o| ParamName::new(&o.id).is_err()) =>
            {
                Some("invalid_choice_id")
            }
            ParamType::Choice { options } => {
                let mut seen = BTreeSet::new();
                options
                    .iter()
                    .any(|o| !seen.insert(o.id.as_str()))
                    .then_some("duplicate_choice_id")
            }
            ParamType::Text { max_chars: 0, .. } => Some("zero_text_limit"),
            ParamType::List { item, .. }
                if !matches!(
                    **item,
                    ParamType::Bool
                        | ParamType::Int { .. }
                        | ParamType::Number { .. }
                        | ParamType::Text { .. }
                        | ParamType::Choice { .. }
                        | ParamType::Point3
                        | ParamType::Rotation
                        | ParamType::Spot
                        | ParamType::FilePath { .. }
                        | ParamType::Mesh
                ) =>
            {
                Some("invalid_list_item")
            }
            ParamType::List {
                min_len, max_len, ..
            } if min_len > max_len => Some("inverted_range"),
            ParamType::List { item, .. } => item.definition_fault(),
            ParamType::Items { kinds, .. } => kinds
                .iter()
                .flat_map(|kind| kind.params.defs())
                .any(|def| !def.ty.fits_an_item())
                .then_some("invalid_item_setting"),
            _ => None,
        }
    }

    /// Whether a setting of an item may be of this type: one that names no other object, mesh or
    /// file, and is no list of items.
    fn fits_an_item(&self) -> bool {
        match self {
            ParamType::Items { .. }
            | ParamType::Ref { .. }
            | ParamType::RefList { .. }
            | ParamType::Mesh
            | ParamType::FilePath { .. } => false,
            ParamType::List { item, .. } => item.fits_an_item(),
            _ => true,
        }
    }
}

/// The settings of the kind `kind`, which the item numbered `number` is of.
fn item_schema<'a>(
    kinds: &'a [ItemKind],
    number: u32,
    kind: &ParamName,
) -> Result<&'a ParamSchema, SchemaError> {
    kinds
        .iter()
        .find(|known| &known.id == kind)
        .map(|known| &known.params)
        .ok_or_else(|| SchemaError::UnknownItemKind {
            number,
            kind: kind.clone(),
        })
}

/// Checks one item of a list: its kind, that it holds every setting of the kind and no other, and
/// each value.
fn check_item(kinds: &[ItemKind], item: &Item) -> Result<(), SchemaError> {
    let schema = item_schema(kinds, item.number, &item.kind)?;
    let in_item = |fault| SchemaError::Item {
        number: item.number,
        fault: Box::new(fault),
    };
    if let Some(def) = schema
        .defs()
        .iter()
        .find(|def| !item.values.contains_key(&def.name))
    {
        return Err(in_item(SchemaError::MissingParam {
            name: def.name.clone(),
        }));
    }
    // Every setting is there, so resolving only checks the names and the values.
    schema.resolve(&item.values).map(|_| ()).map_err(in_item)
}

/// Why a value or a definition does not fit a schema.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SchemaError {
    /// A value was given for a name the schema does not define.
    #[error("parameter `{name}` is not defined")]
    UnknownParam {
        /// The name given.
        name: ParamName,
    },
    /// A parameter with no default was not given.
    #[error("parameter `{name}` is required")]
    MissingParam {
        /// The parameter left out.
        name: ParamName,
    },
    /// Two definitions share a name.
    #[error("parameter `{name}` is defined twice")]
    DuplicateParam {
        /// The repeated name.
        name: ParamName,
    },
    /// The value is of another type.
    #[error("parameter `{name}` takes a {expected} value, not a {found} value")]
    TypeMismatch {
        /// The parameter checked.
        name: ParamName,
        /// The `Value::type_name` token the parameter takes.
        expected: &'static str,
        /// The `Value::type_name` token of the value given.
        found: &'static str,
    },
    /// The number carries another unit.
    #[error("parameter `{name}` takes a number in {expected:?}, not {found:?}")]
    UnitMismatch {
        /// The parameter checked.
        name: ParamName,
        /// The unit the parameter takes.
        expected: Unit,
        /// The unit of the value given.
        found: Unit,
    },
    /// The number is NaN or infinite.
    #[error("parameter `{name}` was given a number that is not finite")]
    NotFinite {
        /// The parameter checked.
        name: ParamName,
    },
    /// The number is outside the parameter's range.
    #[error("parameter `{name}` was given {value}; the range is {min} to {max}")]
    OutOfRange {
        /// The parameter checked.
        name: ParamName,
        /// The value given, in the parameter's unit.
        value: f64,
        /// The smallest allowed value, in the parameter's unit.
        min: f64,
        /// The largest allowed value, in the parameter's unit.
        max: f64,
    },
    /// The whole number is outside the parameter's range.
    #[error("parameter `{name}` was given {value}; the range is {min} to {max}")]
    IntOutOfRange {
        /// The parameter checked.
        name: ParamName,
        /// The value given.
        value: i64,
        /// The smallest allowed value.
        min: i64,
        /// The largest allowed value.
        max: i64,
    },
    /// The text is longer than the parameter allows.
    #[error("parameter `{name}` was given {found_chars} characters; the limit is {max_chars}")]
    TextTooLong {
        /// The parameter checked.
        name: ParamName,
        /// The longest allowed text, in characters.
        max_chars: usize,
        /// The length of the text given, in characters.
        found_chars: usize,
    },
    /// The choice is not one of the parameter's options.
    #[error("parameter `{name}` has no option `{found}`")]
    UnknownChoice {
        /// The parameter checked.
        name: ParamName,
        /// The option id given.
        found: String,
    },
    /// An empty reference was given to a parameter that needs a target.
    #[error("parameter `{name}` needs a target object")]
    NullRef {
        /// The parameter checked.
        name: ParamName,
    },
    /// A list has fewer or more items than the parameter allows.
    #[error("parameter `{name}` was given {found} items; the length must be {min} to {max}")]
    ListLength {
        /// The parameter checked.
        name: ParamName,
        /// The fewest items allowed.
        min: usize,
        /// The most items allowed.
        max: usize,
        /// The number of items given.
        found: usize,
    },
    /// An item's number is zero or is held by an earlier item of the list.
    #[error("item number {number} is zero or used twice")]
    ItemNumber {
        /// The item's number.
        number: u32,
    },
    /// An item is of a kind the list does not hold.
    #[error("item {number}: there is no kind `{kind}`")]
    UnknownItemKind {
        /// The item's number.
        number: u32,
        /// The kind given.
        kind: ParamName,
    },
    /// A setting of an item does not fit the item's kind.
    #[error("item {number}: {fault}")]
    Item {
        /// The item's number.
        number: u32,
        /// What is wrong, naming the setting.
        fault: Box<SchemaError>,
    },
    /// The direction of a spot does not have length 1.
    #[error("parameter `{name}` was given a direction that does not have length 1")]
    SpotDirection {
        /// The parameter checked.
        name: ParamName,
    },
    /// A definition is malformed.
    #[error("the definition of parameter `{name}` is invalid: {reason}")]
    InvalidDefinition {
        /// The parameter defined.
        name: ParamName,
        /// One of `inverted_range`, `non_finite_bound`, `empty_choice_list`, `invalid_choice_id`,
        /// `duplicate_choice_id`, `zero_text_limit`, `invalid_list_item`, `invalid_item_setting`,
        /// `default_fails_check`.
        reason: &'static str,
    },
    /// A grouping of the parameters is malformed.
    #[error("the parameter groups are invalid: {reason}")]
    InvalidGroups {
        /// One of `duplicate_group`, `empty_group`, `unknown_param`, `param_in_two_groups`,
        /// `ungrouped_param`.
        reason: &'static str,
    },
}

/// The id of the group that `ParamSchema::grouped_as_options` creates.
pub const OPTIONS_GROUP: &str = "vulcan.options";

/// A named group of parameters that an interface shows as one property.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamGroup {
    /// The property id. One id may be shared by several kinds.
    pub id: QualifiedName,
    /// The English text; the string key is `property.<id>`.
    pub label: String,
    /// The parameters of the group, in display order.
    pub params: Vec<ParamName>,
}

/// The definition of one parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamDef {
    /// The parameter's name, unique within its schema.
    pub name: ParamName,
    /// The parameter's English text.
    pub label: String,
    /// The type of value the parameter takes, and its limits.
    pub ty: ParamType,
    /// The value used when none is given. `None` makes the parameter required.
    pub default: Option<Value>,
    /// The parameter's explanation in English.
    pub help: String,
}

impl ParamDef {
    /// Checks `value` against this definition: its type, then its unit, then that a number is
    /// finite, then its range. A 3D point, and a number or 3D point given to the any-type, must be
    /// finite too, and so must a spot given to the any-type. A list for a list type is checked for
    /// its length, then item by item against the item type; the any-type accepts a list without
    /// looking at its items.
    ///
    /// A list of items is checked for its length, then item by item: a number above zero that no
    /// earlier item holds, a known kind, and values for exactly the kind's settings that pass its
    /// schema. A spot's position and direction are finite, and the direction has length 1 within
    /// 1e-6.
    ///
    /// The kinds of a reference's target are not checked here: that needs the document.
    pub fn check(&self, value: &Value) -> Result<(), SchemaError> {
        let name = || self.name.clone();
        match (&self.ty, value) {
            // The file format cannot hold a NaN or infinite number, and NaN never compares equal,
            // so an undo step could not match it.
            (ParamType::Any | ParamType::Point3, Value::Point3(vector))
            | (ParamType::Any | ParamType::Rotation, Value::Rotation(vector))
                if !vector.is_finite() =>
            {
                Err(SchemaError::NotFinite { name: name() })
            }
            (ParamType::Any, Value::Number { value, .. }) if !value.is_finite() => {
                Err(SchemaError::NotFinite { name: name() })
            }
            (ParamType::Any | ParamType::Spot, Value::Spot { at, facing, .. })
                if !(at.is_finite() && facing.is_finite()) =>
            {
                Err(SchemaError::NotFinite { name: name() })
            }
            (ParamType::Spot, Value::Spot { facing, .. }) => {
                if (facing.length() - 1.0).abs() > DIRECTION_TOLERANCE {
                    return Err(SchemaError::SpotDirection { name: name() });
                }
                Ok(())
            }
            (ParamType::Items { kinds, max_len }, Value::Items(items)) => {
                if items.len() > *max_len {
                    return Err(SchemaError::ListLength {
                        name: name(),
                        min: 0,
                        max: *max_len,
                        found: items.len(),
                    });
                }
                let mut numbers = BTreeSet::new();
                items.iter().try_for_each(|item| {
                    if item.number == 0 || !numbers.insert(item.number) {
                        return Err(SchemaError::ItemNumber {
                            number: item.number,
                        });
                    }
                    check_item(kinds, item)
                })
            }
            (
                ParamType::List {
                    item,
                    min_len,
                    max_len,
                },
                Value::List(items),
            ) => {
                if items.len() < *min_len || items.len() > *max_len {
                    return Err(SchemaError::ListLength {
                        name: name(),
                        min: *min_len,
                        max: *max_len,
                        found: items.len(),
                    });
                }
                let item_def = ParamDef {
                    name: name(),
                    label: String::new(),
                    help: String::new(),
                    ty: (**item).clone(),
                    default: None,
                };
                items.iter().try_for_each(|value| item_def.check(value))
            }
            (ParamType::Any, _)
            | (ParamType::Bool, Value::Bool(_))
            | (ParamType::Point3, Value::Point3(_))
            | (ParamType::Rotation, Value::Rotation(_))
            | (ParamType::RefList { .. }, Value::RefList(_))
            | (ParamType::FilePath { .. }, Value::Path(_))
            | (ParamType::Mesh, Value::Mesh(_)) => Ok(()),
            (ParamType::Int { min, max }, Value::Int(v)) => {
                if v < min || v > max {
                    return Err(SchemaError::IntOutOfRange {
                        name: name(),
                        value: *v,
                        min: *min,
                        max: *max,
                    });
                }
                Ok(())
            }
            (ParamType::Number { unit, min, max }, Value::Number { value, unit: found }) => {
                if unit != found {
                    return Err(SchemaError::UnitMismatch {
                        name: name(),
                        expected: *unit,
                        found: *found,
                    });
                }
                if !value.is_finite() {
                    return Err(SchemaError::NotFinite { name: name() });
                }
                if value < min || value > max {
                    return Err(SchemaError::OutOfRange {
                        name: name(),
                        value: *value,
                        min: *min,
                        max: *max,
                    });
                }
                Ok(())
            }
            (ParamType::Text { max_chars, .. }, Value::Text(text)) => {
                let found_chars = text.chars().count();
                if found_chars > *max_chars {
                    return Err(SchemaError::TextTooLong {
                        name: name(),
                        max_chars: *max_chars,
                        found_chars,
                    });
                }
                Ok(())
            }
            (ParamType::Choice { options }, Value::Choice(id)) => {
                if !options.iter().any(|o| &o.id == id) {
                    return Err(SchemaError::UnknownChoice {
                        name: name(),
                        found: id.clone(),
                    });
                }
                Ok(())
            }
            (ParamType::Ref { optional, .. }, Value::Ref(target)) => {
                if target.is_none() && !optional {
                    return Err(SchemaError::NullRef { name: name() });
                }
                Ok(())
            }
            (ty, value) => match ty.value_type_name() {
                Some(expected) => Err(SchemaError::TypeMismatch {
                    name: name(),
                    expected,
                    found: value.type_name(),
                }),
                None => Ok(()),
            },
        }
    }
}

/// The parameters of an object kind or a command, in declaration order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParamSchema {
    /// The definitions, with unique names.
    defs: Vec<ParamDef>,
    /// The parameter groups, in display order; empty until grouped.
    groups: Vec<ParamGroup>,
}

impl ParamSchema {
    /// Builds a schema, refusing duplicate names and malformed definitions.
    pub fn new(defs: Vec<ParamDef>) -> Result<ParamSchema, SchemaError> {
        let mut names = BTreeSet::new();
        for def in &defs {
            if !names.insert(&def.name) {
                return Err(SchemaError::DuplicateParam {
                    name: def.name.clone(),
                });
            }
            let fault = def.ty.definition_fault().or_else(|| {
                let default = def.default.as_ref()?;
                def.check(default).is_err().then_some("default_fails_check")
            });
            if let Some(reason) = fault {
                return Err(SchemaError::InvalidDefinition {
                    name: def.name.clone(),
                    reason,
                });
            }
        }
        Ok(ParamSchema {
            defs,
            groups: Vec::new(),
        })
    }

    /// Groups the parameters into properties.
    ///
    /// Every parameter must be in exactly one group, every named parameter must exist, no group
    /// may be empty and no two groups may share an id; otherwise the error is
    /// `SchemaError::InvalidGroups` with the reason `duplicate_group`, `empty_group`,
    /// `unknown_param`, `param_in_two_groups` or `ungrouped_param`.
    pub fn with_groups(mut self, groups: Vec<ParamGroup>) -> Result<ParamSchema, SchemaError> {
        let invalid = |reason| SchemaError::InvalidGroups { reason };
        let mut seen: BTreeSet<&ParamName> = BTreeSet::new();
        for (index, group) in groups.iter().enumerate() {
            if groups[..index].iter().any(|earlier| earlier.id == group.id) {
                return Err(invalid("duplicate_group"));
            }
            if group.params.is_empty() {
                return Err(invalid("empty_group"));
            }
            for name in &group.params {
                if self.get(name).is_none() {
                    return Err(invalid("unknown_param"));
                }
                if !seen.insert(name) {
                    return Err(invalid("param_in_two_groups"));
                }
            }
        }
        if self.defs.iter().any(|def| !seen.contains(&def.name)) {
            return Err(invalid("ungrouped_param"));
        }
        self.groups = groups;
        Ok(self)
    }

    /// Puts every parameter into one group, `OPTIONS_GROUP` labelled "Options", in schema order.
    /// A schema with no parameters is returned as it is.
    pub fn grouped_as_options(mut self) -> ParamSchema {
        if !self.defs.is_empty() {
            self.groups = vec![ParamGroup {
                id: QualifiedName::parse(OPTIONS_GROUP)
                    .expect("the options group id is a qualified name"),
                label: "Options".to_owned(),
                params: self.defs.iter().map(|def| def.name.clone()).collect(),
            }];
        }
        self
    }

    /// The parameter groups in display order; empty until `with_groups` or `grouped_as_options`.
    pub fn groups(&self) -> &[ParamGroup] {
        &self.groups
    }

    /// A schema with no parameters.
    pub fn empty() -> ParamSchema {
        ParamSchema::default()
    }

    /// The definitions, in declaration order.
    pub fn defs(&self) -> &[ParamDef] {
        &self.defs
    }

    /// The definition named `name`, if any.
    pub fn get(&self, name: &ParamName) -> Option<&ParamDef> {
        self.defs.iter().find(|def| &def.name == name)
    }

    /// The full set of values for this schema: each given value checked, each missing one filled
    /// from its default.
    ///
    /// An item of a list of items is filled from the defaults of its kind in the same way.
    ///
    /// A name the schema does not define and a required parameter left out are errors.
    pub fn resolve(&self, given: &ParamValues) -> Result<ParamValues, SchemaError> {
        if let Some(name) = given.keys().find(|name| self.get(name).is_none()) {
            return Err(SchemaError::UnknownParam { name: name.clone() });
        }
        let mut resolved = ParamValues::new();
        for def in &self.defs {
            let value = match (given.get(&def.name), &def.default) {
                (Some(value), _) => {
                    let value = filled(&def.ty, value)?;
                    def.check(&value)?;
                    value
                }
                (None, Some(default)) => default.clone(),
                (None, None) => {
                    return Err(SchemaError::MissingParam {
                        name: def.name.clone(),
                    });
                }
            };
            resolved.insert(def.name.clone(), value);
        }
        Ok(resolved)
    }
}

/// `value` with each item of a list of items given its kind's missing values. An item of an
/// unknown kind stays as it is, and so does any other value.
fn filled(ty: &ParamType, value: &Value) -> Result<Value, SchemaError> {
    let (ParamType::Items { kinds, .. }, Value::Items(items)) = (ty, value) else {
        return Ok(value.clone());
    };
    let items = items.iter().map(|item| {
        let mut item = item.clone();
        if let Ok(schema) = item_schema(kinds, item.number, &item.kind) {
            item.values = schema
                .resolve(&item.values)
                .map_err(|fault| SchemaError::Item {
                    number: item.number,
                    fault: Box::new(fault),
                })?;
        }
        Ok(item)
    });
    items.collect::<Result<_, _>>().map(Value::Items)
}

/// The definition of one object kind.
#[derive(Debug, Clone, PartialEq)]
pub struct KindSchema {
    /// The kind's id.
    pub id: KindId,
    /// The kind's English text.
    pub label: String,
    /// The parameters every object of the kind holds.
    pub params: ParamSchema,
}
