// SPDX-License-Identifier: GPL-3.0-only
//! Validated names: namespaces, qualified names, kind ids and parameter names.
//!
//! Every name part is 1 to 64 characters of `[a-z0-9_]` and starts with `[a-z]`. The narrow
//! alphabet keeps a name safe as a file entry name, a JSON key and a translation key without
//! escaping.

use std::fmt;

/// The longest name part, in characters.
const MAX_PART_CHARS: usize = 64;

/// Why a text is not a valid name.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum NameError {
    /// A name part has no characters.
    #[error("a name part is empty")]
    Empty,
    /// A name part is longer than the limit.
    #[error("a name part has {len} characters; the limit is {max}")]
    TooLong {
        /// The part's length in characters.
        len: usize,
        /// The longest allowed part in characters.
        max: usize,
    },
    /// A name part does not start with a lowercase letter.
    #[error("a name part starts with {found:?}; it must start with a lowercase letter")]
    BadStart {
        /// The first character of the part.
        found: char,
    },
    /// A character outside `[a-z0-9_]`.
    #[error("character {found:?} at index {index} is not a lowercase letter, digit or underscore")]
    BadChar {
        /// The character's index in the full input text, counted in characters.
        index: usize,
        /// The character found.
        found: char,
    },
    /// The text has no `.` between a namespace and a local name.
    #[error("the name has no namespace; expected `namespace.local`")]
    NotQualified,
}

/// Checks one name part.
///
/// `offset` is the part's position in the full input, in characters, so a `BadChar` index points
/// into the text the caller was given.
fn check_part(part: &str, offset: usize) -> Result<(), NameError> {
    let Some(first) = part.chars().next() else {
        return Err(NameError::Empty);
    };
    let len = part.chars().count();
    if len > MAX_PART_CHARS {
        return Err(NameError::TooLong {
            len,
            max: MAX_PART_CHARS,
        });
    }
    if !first.is_ascii_lowercase() {
        return Err(NameError::BadStart { found: first });
    }
    match part
        .chars()
        .enumerate()
        .find(|(_, c)| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_'))
    {
        Some((index, found)) => Err(NameError::BadChar {
            index: offset + index,
            found,
        }),
        None => Ok(()),
    }
}

/// The name a mod owns: the prefix of every id it registers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Namespace(String);

impl Namespace {
    /// Validates `text` as a namespace.
    pub fn new(text: &str) -> Result<Namespace, NameError> {
        check_part(text, 0)?;
        Ok(Namespace(text.to_owned()))
    }

    /// The namespace as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Namespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A name inside a namespace, written `namespace.local`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QualifiedName {
    /// The owning mod's namespace.
    namespace: Namespace,
    /// The part after the separator.
    local: String,
}

impl QualifiedName {
    /// Parses `namespace.local`, splitting at the first `.`.
    pub fn parse(text: &str) -> Result<QualifiedName, NameError> {
        let Some((namespace, local)) = text.split_once('.') else {
            return Err(NameError::NotQualified);
        };
        let namespace = Namespace::new(namespace)?;
        check_part(local, namespace.0.chars().count() + 1)?;
        Ok(QualifiedName {
            namespace,
            local: local.to_owned(),
        })
    }

    /// Builds a name from a namespace and a local part.
    pub fn new(namespace: &Namespace, local: &str) -> Result<QualifiedName, NameError> {
        check_part(local, 0)?;
        Ok(QualifiedName {
            namespace: namespace.clone(),
            local: local.to_owned(),
        })
    }

    /// The namespace part.
    pub fn namespace(&self) -> &Namespace {
        &self.namespace
    }

    /// The part after the separator.
    pub fn local(&self) -> &str {
        &self.local
    }
}

impl fmt::Display for QualifiedName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.namespace, self.local)
    }
}

/// The id of an object kind, such as `geo.note`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KindId(QualifiedName);

impl KindId {
    /// Parses a kind id from `namespace.local`.
    pub fn parse(text: &str) -> Result<KindId, NameError> {
        QualifiedName::parse(text).map(KindId)
    }

    /// The id as a qualified name.
    pub fn name(&self) -> &QualifiedName {
        &self.0
    }

    /// The namespace of the mod that owns the kind.
    pub fn namespace(&self) -> &Namespace {
        self.0.namespace()
    }
}

impl fmt::Display for KindId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The parameter name `text`, written in the source of the program.
///
/// # Panics
///
/// When `text` is not a valid name.
pub fn built_in_name(text: &str) -> ParamName {
    ParamName::new(text).expect("a built-in parameter name is valid")
}

/// The name of one parameter of a kind, a command or a message.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ParamName(String);

impl ParamName {
    /// Validates `text` as a parameter name.
    pub fn new(text: &str) -> Result<ParamName, NameError> {
        check_part(text, 0)?;
        Ok(ParamName(text.to_owned()))
    }

    /// The name as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ParamName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
