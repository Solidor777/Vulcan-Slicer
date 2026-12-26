// SPDX-License-Identifier: AGPL-3.0-only
//! The step graph: records, evaluation, results, history and the project file.

pub mod copies;
pub mod eval;
pub mod frames;
pub mod history_list;
pub mod layout;
pub mod project;
pub mod scene;
pub mod step;
pub mod working_folder;

mod bodies;
mod catalog;
mod document;
mod editor;
mod history;
mod message;
mod name;
mod object;
mod schema;
mod value;

pub use bodies::{Bodies, Body, BodyPart, BodyRole, Supports};
pub use catalog::{Catalog, CatalogError};
pub use document::{Document, DocumentContent};
pub use editor::{EditError, Editor, Transaction};
pub use history::{Entry, EntryId, GestureId, History};
pub use message::Message;
pub use name::{KindId, NameError, Namespace, ParamName, QualifiedName, built_in_name};
pub use object::{Object, ObjectId};
pub use schema::{
    ChoiceOption, ItemKind, KindSchema, OPTIONS_GROUP, ParamDef, ParamGroup, ParamSchema,
    ParamType, ParamValues, SchemaError,
};
pub use value::{Item, Unit, Value};
