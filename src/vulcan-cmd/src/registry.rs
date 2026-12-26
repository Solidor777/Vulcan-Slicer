// SPDX-License-Identifier: GPL-3.0-only
//! The registry: everything the loaded mods contribute, and the interface they register through.
//!
//! A built-in feature and a third-party mod register the same way: each is a `Mod` with a
//! namespace, and every id it registers lies in that namespace. The registry is built once and
//! never changes afterwards.

use std::collections::BTreeMap;
use std::sync::Arc;

use vulcan_graph::{
    Catalog, CatalogError, KindSchema, Message, NameError, Namespace, ParamSchema, QualifiedName,
    Value,
};

use crate::command::plain;
use crate::{CommandDef, CommandId, PanelDef, PanelId};

#[cfg(test)]
mod tests;

/// Why a registry cannot be built.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum RegistryError {
    /// A mod's namespace is not a valid namespace.
    #[error("`{namespace}` is not a valid mod namespace: {error}")]
    InvalidNamespace {
        /// The text the mod gave.
        namespace: String,
        /// Why it is not a namespace.
        error: NameError,
    },
    /// Two mods share a namespace.
    #[error("the mod `{0}` is added twice")]
    DuplicateMod(Namespace),
    /// A mod registered an id outside its own namespace.
    #[error("`{id}` is outside the namespace `{namespace}` of the mod registering it")]
    OutsideNamespace {
        /// The registering mod's namespace.
        namespace: Namespace,
        /// The id given.
        id: String,
    },
    /// An id is registered twice in one table.
    #[error("the {what} `{id}` is registered twice")]
    Duplicate {
        /// One of `command`, `panel`, `message`.
        what: &'static str,
        /// The repeated id.
        id: String,
    },
    /// A kind was refused by the schema catalog.
    #[error("{0}")]
    Catalog(CatalogError),
    /// A kind or command has parameters and no property groups.
    #[error("the schema of `{id}` has parameters and no property groups")]
    UngroupedParams {
        /// The id of the kind or command.
        id: String,
    },
    /// A mod's own `register` refused. The message is in the mod's namespace.
    #[error("the mod `{namespace}` failed to register: {}", .message.key())]
    Mod {
        /// The mod.
        namespace: Namespace,
        /// The mod's reason.
        message: Message,
    },
}

/// A unit of features: a namespace and what it registers.
///
/// The built-in features are mods like any other, so a third-party mod can do whatever a
/// built-in one does.
pub trait Mod {
    /// The mod's namespace. Every id the mod registers lies in it.
    fn namespace(&self) -> &str;

    /// Registers the mod's kinds, commands and messages.
    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError>;
}

/// The English text of one message key.
///
/// `english` may hold `{name}` placeholders, one per argument name. The engine stores the text
/// and does not parse it.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageDef {
    /// The key messages are produced with.
    pub key: QualifiedName,
    /// The English text.
    pub english: String,
}

impl MessageDef {
    /// The English text `english` for the key `key`.
    pub fn new(key: QualifiedName, english: &str) -> MessageDef {
        MessageDef {
            key,
            english: english.to_owned(),
        }
    }
}

/// Registered items of one type, in registration order, with a lookup by key.
#[derive(Debug, Clone)]
struct Table<K, V> {
    /// The items, in registration order.
    items: Vec<V>,
    /// The position of each item in `items`, by key.
    index: BTreeMap<K, usize>,
}

impl<K, V> Default for Table<K, V> {
    fn default() -> Table<K, V> {
        Table {
            items: Vec::new(),
            index: BTreeMap::new(),
        }
    }
}

impl<K: Ord, V> Table<K, V> {
    /// Whether an item has the key `key`.
    fn contains(&self, key: &K) -> bool {
        self.index.contains_key(key)
    }

    /// Adds `item` under `key`. The caller has checked that the key is free.
    fn push(&mut self, key: K, item: V) {
        self.index.insert(key, self.items.len());
        self.items.push(item);
    }

    /// The item with the key `key`.
    fn get(&self, key: &K) -> Option<&V> {
        self.items.get(*self.index.get(key)?)
    }

    /// The items, in registration order.
    fn iter(&self) -> impl Iterator<Item = &V> {
        self.items.iter()
    }
}

/// Collects what mods register, then freezes it into a `Registry`.
#[derive(Debug, Default)]
pub struct RegistryBuilder {
    /// The kinds registered so far.
    catalog: Catalog,
    /// The namespaces of the mods added so far, in order.
    namespaces: Vec<Namespace>,
    /// The commands registered so far.
    commands: Table<CommandId, CommandDef>,
    /// The panels registered so far.
    panels: Table<PanelId, PanelDef>,
    /// The messages registered so far.
    messages: Table<QualifiedName, MessageDef>,
}

impl RegistryBuilder {
    /// An empty builder.
    pub fn new() -> RegistryBuilder {
        RegistryBuilder::default()
    }

    /// Adds a mod: checks its namespace and lets it register.
    ///
    /// When this fails, the builder may hold part of what the mod registered and is to be
    /// dropped.
    pub fn add(&mut self, a_mod: &dyn Mod) -> Result<(), RegistryError> {
        let text = a_mod.namespace();
        let namespace = Namespace::new(text).map_err(|error| RegistryError::InvalidNamespace {
            namespace: text.to_owned(),
            error,
        })?;
        if self.namespaces.contains(&namespace) {
            return Err(RegistryError::DuplicateMod(namespace));
        }
        self.namespaces.push(namespace.clone());
        a_mod.register(&mut Registrar {
            namespace,
            builder: self,
        })
    }

    /// Freezes what the mods registered and adds the message that carries a ready sentence.
    pub fn build(self) -> Result<Registry, RegistryError> {
        let mut messages = self.messages;
        let key = plain(String::new()).key().clone();
        if !messages.contains(&key) {
            messages.push(key.clone(), MessageDef::new(key, "{text}"));
        }
        Ok(Registry {
            catalog: Arc::new(self.catalog),
            namespaces: self.namespaces,
            commands: self.commands,
            panels: self.panels,
            messages,
        })
    }
}

/// What one mod registers through. Every id it is given must lie in the mod's namespace.
#[derive(Debug)]
pub struct Registrar<'a> {
    /// The registering mod's namespace.
    namespace: Namespace,
    /// The builder the mod registers into.
    builder: &'a mut RegistryBuilder,
}

impl Registrar<'_> {
    /// Refuses a schema that has parameters and no property groups. `id` is the id of the kind or
    /// command that owns it.
    fn check_grouped(schema: &ParamSchema, id: &dyn ToString) -> Result<(), RegistryError> {
        if schema.defs().is_empty() || !schema.groups().is_empty() {
            return Ok(());
        }
        Err(RegistryError::UngroupedParams { id: id.to_string() })
    }

    /// Checks that `namespace` is the registering mod's. `id` is the id being registered.
    fn check_namespace(
        &self,
        namespace: &Namespace,
        id: &dyn ToString,
    ) -> Result<(), RegistryError> {
        if *namespace == self.namespace {
            return Ok(());
        }
        Err(RegistryError::OutsideNamespace {
            namespace: self.namespace.clone(),
            id: id.to_string(),
        })
    }

    /// The registering mod's namespace.
    pub fn namespace(&self) -> &Namespace {
        &self.namespace
    }

    /// Defines an object kind.
    pub fn kind(&mut self, kind: KindSchema) -> Result<(), RegistryError> {
        self.check_namespace(kind.id.namespace(), &kind.id)?;
        Self::check_grouped(&kind.params, &kind.id)?;
        let catalog = &mut self.builder.catalog;
        catalog.add_kind(kind).map_err(RegistryError::Catalog)
    }

    /// Registers a command. Its id becomes a message key whose English text is its label, so a
    /// command and a message cannot share a key.
    pub fn command(&mut self, command: CommandDef) -> Result<(), RegistryError> {
        self.check_namespace(command.id.namespace(), &command.id)?;
        Self::check_grouped(&command.params, &command.id)?;
        if self.builder.commands.contains(&command.id) {
            return Err(RegistryError::Duplicate {
                what: "command",
                id: command.id.to_string(),
            });
        }
        self.message(MessageDef::new(command.id.name().clone(), &command.label))?;
        self.builder.commands.push(command.id.clone(), command);
        Ok(())
    }

    /// Registers a panel.
    pub fn panel(&mut self, panel: PanelDef) -> Result<(), RegistryError> {
        self.check_namespace(panel.id.namespace(), &panel.id)?;
        if self.builder.panels.contains(&panel.id) {
            return Err(RegistryError::Duplicate {
                what: "panel",
                id: panel.id.to_string(),
            });
        }
        self.builder.panels.push(panel.id.clone(), panel);
        Ok(())
    }

    /// Registers the English text of a message key.
    pub fn message(&mut self, message: MessageDef) -> Result<(), RegistryError> {
        self.check_namespace(message.key.namespace(), &message.key)?;
        if self.builder.messages.contains(&message.key) {
            return Err(RegistryError::Duplicate {
                what: "message",
                id: message.key.to_string(),
            });
        }
        self.builder.messages.push(message.key.clone(), message);
        Ok(())
    }
}

/// Everything the loaded mods contribute. It never changes after it is built.
///
/// Every iterator follows registration order.
#[derive(Debug)]
pub struct Registry {
    /// The kinds of every mod.
    catalog: Arc<Catalog>,
    /// The namespaces of the mods, in the order added.
    namespaces: Vec<Namespace>,
    /// The commands.
    commands: Table<CommandId, CommandDef>,
    /// The panels.
    panels: Table<PanelId, PanelDef>,
    /// The messages, among them one per command.
    messages: Table<QualifiedName, MessageDef>,
}

impl Registry {
    /// The registry of `mods`, registered in the order given.
    pub fn from_mods<'a>(
        mods: impl IntoIterator<Item = &'a dyn Mod>,
    ) -> Result<Registry, RegistryError> {
        let mut builder = RegistryBuilder::new();
        for a_mod in mods {
            builder.add(a_mod)?;
        }
        builder.build()
    }

    /// The kinds of every mod.
    pub fn catalog(&self) -> &Arc<Catalog> {
        &self.catalog
    }

    /// The namespaces of the mods, in the order added.
    pub fn namespaces(&self) -> impl Iterator<Item = &Namespace> {
        self.namespaces.iter()
    }

    /// The command with the id `id`.
    pub fn command(&self, id: &CommandId) -> Option<&CommandDef> {
        self.commands.get(id)
    }

    /// Every command, in registration order.
    pub fn commands(&self) -> impl Iterator<Item = &CommandDef> {
        self.commands.iter()
    }

    /// The panel with the id `id`.
    pub fn panel(&self, id: &PanelId) -> Option<&PanelDef> {
        self.panels.get(id)
    }

    /// Every panel, in registration order.
    pub fn panels(&self) -> impl Iterator<Item = &PanelDef> {
        self.panels.iter()
    }

    /// The English text registered for the message key `key`. Every command id is a message
    /// key whose text is the command's label.
    pub fn message(&self, key: &QualifiedName) -> Option<&MessageDef> {
        self.messages.get(key)
    }

    /// Every message, in registration order.
    pub fn messages(&self) -> impl Iterator<Item = &MessageDef> {
        self.messages.iter()
    }

    /// `message` in English, with each `{name}` of its text filled in with the value of that
    /// name. A message with no registered text reads as its key.
    pub fn text(&self, message: &Message) -> String {
        let Some(def) = self.messages.get(message.key()) else {
            return message.key().to_string();
        };
        let mut parts = def.english.split('{');
        let mut text = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let filled = part.split_once('}').and_then(|(name, rest)| {
                let mut args = message.args().iter();
                let (_, value) = args.find(|(arg, _)| arg.as_str() == name)?;
                Some((shown(value), rest))
            });
            match filled {
                Some((value, rest)) => {
                    text.push_str(&value);
                    text.push_str(rest);
                }
                None => {
                    text.push('{');
                    text.push_str(part);
                }
            }
        }
        text
    }
}

/// `value` as it reads inside a sentence.
fn shown(value: &Value) -> String {
    match value {
        Value::Bool(value) => (if *value { "yes" } else { "no" }).to_owned(),
        Value::Int(value) => value.to_string(),
        Value::Number { value, unit } => format!("{value} {}", unit.symbol()).trim_end().to_owned(),
        Value::Text(text) | Value::Choice(text) => text.clone(),
        Value::Point3(point) => format!("{}, {}, {} mm", point.x, point.y, point.z),
        Value::Rotation(turn) => format!("{}, {}, {} rad", turn.x, turn.y, turn.z),
        Value::Ref(target) => target.map_or_else(|| "none".to_owned(), |id| id.to_string()),
        Value::RefList(targets) => {
            let ids: Vec<String> = targets.iter().map(ToString::to_string).collect();
            ids.join(", ")
        }
        Value::Path(path) => path.display().to_string(),
        Value::Mesh(mesh) => mesh.to_hex().to_string(),
        Value::List(items) => {
            let items: Vec<String> = items.iter().map(shown).collect();
            items.join(", ")
        }
        Value::Items(items) => format!("{} items", items.len()),
        Value::Spot { at, .. } => format!("{}, {}, {} mm", at.x, at.y, at.z),
    }
}
