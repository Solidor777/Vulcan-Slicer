// SPDX-License-Identifier: GPL-3.0-only
//! Parameter definitions and the schemas built from them.
//!
//! A schema states which parameters an object kind or a command takes, the type and unit of each,
//! and its limits. Every value entering a document is checked against one, so a document never
//! holds a value its kind does not define.

use std::collections::{BTreeMap, BTreeSet};

use crate::{KindId, ParamName, QualifiedName, Unit, Value};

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
    /// The item type is `Bool`, `Int`, `Number`, `Choice`, `Point3`, `Rotation`, `FilePath` or
    /// `Mesh`: no references, so a list never names another object.
    List {
        /// The type of every item.
        item: Box<ParamType>,
        /// The fewest items allowed.
        min_len: usize,
        /// The most items allowed.
        max_len: usize,
    },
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
            ParamType::Any => return None,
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
                        | ParamType::Choice { .. }
                        | ParamType::Point3
                        | ParamType::Rotation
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
            _ => None,
        }
    }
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
    /// A definition is malformed.
    #[error("the definition of parameter `{name}` is invalid: {reason}")]
    InvalidDefinition {
        /// The parameter defined.
        name: ParamName,
        /// One of `inverted_range`, `non_finite_bound`, `empty_choice_list`, `invalid_choice_id`,
        /// `duplicate_choice_id`, `zero_text_limit`, `invalid_list_item`, `default_fails_check`,
        /// `invalid_ratio_link`, `invalid_applies_to`.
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
    /// finite too. A list for a list type is checked for its length, then item by item against the
    /// item type; the any-type accepts a list without looking at its items.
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

    /// The unit of the parameter's value: the number's unit, millimetres for a 3D point, radians for
    /// a rotation, the item
    /// type's unit for a list, and dimensionless for every other type.
    pub fn unit(&self) -> Unit {
        match &self.ty {
            ParamType::Number { unit, .. } => *unit,
            ParamType::Point3 => Unit::Millimetre,
            ParamType::Rotation => Unit::Radian,
            ParamType::List { item, .. } => ParamDef {
                name: self.name.clone(),
                label: String::new(),
                help: String::new(),
                ty: (**item).clone(),
                default: None,
            }
            .unit(),
            _ => Unit::Dimensionless,
        }
    }
}

/// The parameters of an object kind or a command, in declaration order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParamSchema {
    /// The definitions, with unique names.
    defs: Vec<ParamDef>,
    /// The proportional pairs of parameter names, in declaration order.
    ratio_links: Vec<(ParamName, ParamName)>,
    /// The applicability rules: the parameter, the reference parameter it depends on and the
    /// kinds that reference must refer to.
    applies_to: Vec<(ParamName, ParamName, Vec<KindId>)>,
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
            ratio_links: Vec::new(),
            applies_to: Vec::new(),
            groups: Vec::new(),
        })
    }

    /// Marks the parameters `a` and `b` as a proportional pair.
    ///
    /// Both must be defined here as number parameters of the same unit; otherwise the error is
    /// `SchemaError::InvalidDefinition` for the first name that is not suitable (`a` when both
    /// are) with the reason `invalid_ratio_link`. The link changes no check and no run: a command
    /// still receives each value as given. An interface may use it to keep two fields in
    /// proportion while a person edits them.
    pub fn with_ratio_link(
        mut self,
        a: ParamName,
        b: ParamName,
    ) -> Result<ParamSchema, SchemaError> {
        let number_unit = |name: &ParamName| match self.get(name).map(|def| &def.ty) {
            Some(ParamType::Number { unit, .. }) => Some(*unit),
            _ => None,
        };
        let (unit_a, unit_b) = (number_unit(&a), number_unit(&b));
        let invalid = |name: ParamName| SchemaError::InvalidDefinition {
            name,
            reason: "invalid_ratio_link",
        };
        match (unit_a, unit_b) {
            (None, _) => Err(invalid(a)),
            (_, None) => Err(invalid(b)),
            (Some(x), Some(y)) if x != y || a == b => Err(invalid(a)),
            _ => {
                self.ratio_links.push((a, b));
                Ok(self)
            }
        }
    }

    /// The proportional pairs set by `with_ratio_link`, in the order they were added.
    pub fn ratio_links(&self) -> &[(ParamName, ParamName)] {
        &self.ratio_links
    }

    /// Says that `param` applies only while the reference parameter `reference` refers to an
    /// object of one of `kinds`.
    ///
    /// `reference` must be a reference parameter defined here and differ from `param`, and
    /// `param` must be defined here; otherwise the error is `SchemaError::InvalidDefinition`
    /// for the first name that is not suitable (`param` when both are) with the reason
    /// `invalid_applies_to`. A second rule for the same `param` replaces the first. The rule
    /// changes no check and no run: the value stays stored and a command still receives it. An
    /// interface may show a parameter that does not apply as unavailable.
    pub fn with_applies_to(
        mut self,
        param: ParamName,
        reference: ParamName,
        kinds: Vec<KindId>,
    ) -> Result<ParamSchema, SchemaError> {
        let invalid = |name: ParamName| SchemaError::InvalidDefinition {
            name,
            reason: "invalid_applies_to",
        };
        if self.get(&param).is_none() || param == reference {
            return Err(invalid(param));
        }
        if !matches!(
            self.get(&reference).map(|def| &def.ty),
            Some(ParamType::Ref { .. })
        ) {
            return Err(invalid(reference));
        }
        self.applies_to
            .retain(|(existing, _, _)| existing != &param);
        self.applies_to.push((param, reference, kinds));
        Ok(self)
    }

    /// The rule set by `with_applies_to` for `param`: the reference parameter it depends on and
    /// the kinds that reference must refer to. `None` when the parameter always applies.
    pub fn applies_to(&self, param: &ParamName) -> Option<(&ParamName, &[KindId])> {
        self.applies_to
            .iter()
            .find(|(name, _, _)| name == param)
            .map(|(_, reference, kinds)| (reference, kinds.as_slice()))
    }

    /// Groups the parameters into properties.
    ///
    /// Every parameter must be in exactly one group, every named parameter must exist, no group
    /// may be empty and no two groups may share an id; otherwise the error is
    /// `SchemaError::InvalidGroups` with the reason `duplicate_group`, `empty_group`,
    /// `unknown_param`, `param_in_two_groups` or `ungrouped_param`. Groups and ratio links do not
    /// affect each other.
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

    /// The group that holds the parameter `name`, if any.
    pub fn group_of(&self, name: &ParamName) -> Option<&ParamGroup> {
        self.groups.iter().find(|group| group.params.contains(name))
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
    /// A name the schema does not define and a required parameter left out are errors.
    pub fn resolve(&self, given: &ParamValues) -> Result<ParamValues, SchemaError> {
        if let Some(name) = given.keys().find(|name| self.get(name).is_none()) {
            return Err(SchemaError::UnknownParam { name: name.clone() });
        }
        let mut resolved = ParamValues::new();
        for def in &self.defs {
            let value = match (given.get(&def.name), &def.default) {
                (Some(value), _) => {
                    def.check(value)?;
                    value
                }
                (None, Some(default)) => default,
                (None, None) => {
                    return Err(SchemaError::MissingParam {
                        name: def.name.clone(),
                    });
                }
            };
            resolved.insert(def.name.clone(), value.clone());
        }
        Ok(resolved)
    }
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
