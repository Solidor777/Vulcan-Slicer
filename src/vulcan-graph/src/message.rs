// SPDX-License-Identifier: GPL-3.0-only
//! Text handed to the user as a key and arguments.
//!
//! The engine never composes prose. It names what happened with a key in the producing mod's
//! namespace and passes the values involved; the interface picks the words for the user's language
//! and formats each value, so a length can be shown in the user's display unit.

use crate::{NameError, ParamName, ParamValues, QualifiedName, Value};

/// A translatable message: a stable key plus named arguments.
///
/// The arguments are sorted by name, so a saved message is deterministic.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// The key the interface translates. Its namespace is the producing mod's.
    key: QualifiedName,
    /// The values the translated text refers to by name.
    args: ParamValues,
}

impl Message {
    /// A message with no arguments.
    pub fn new(key: QualifiedName) -> Message {
        Message {
            key,
            args: ParamValues::new(),
        }
    }

    /// A message with no arguments, from its key as text.
    pub fn parse(key: &str) -> Result<Message, NameError> {
        QualifiedName::parse(key).map(Message::new)
    }

    /// Adds an argument. An argument of the same name is replaced.
    pub fn with_arg(mut self, name: ParamName, value: Value) -> Message {
        self.args.insert(name, value);
        self
    }

    /// The key the interface translates.
    pub fn key(&self) -> &QualifiedName {
        &self.key
    }

    /// The arguments, sorted by name.
    pub fn args(&self) -> &ParamValues {
        &self.args
    }
}
