// SPDX-License-Identifier: GPL-3.0-only
//! The catalog of object kinds.

use std::collections::BTreeMap;

use crate::{KindId, KindSchema};

#[cfg(test)]
mod tests;

/// Why a kind cannot be added to a catalog.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CatalogError {
    /// The kind id is already defined.
    #[error("kind `{0}` is already defined")]
    DuplicateKind(KindId),
}

/// Every kind a document may hold, by id.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    /// Kinds by id.
    kinds: BTreeMap<KindId, KindSchema>,
}

impl Catalog {
    /// An empty catalog.
    pub fn new() -> Catalog {
        Catalog::default()
    }

    /// Defines a kind.
    pub fn add_kind(&mut self, kind: KindSchema) -> Result<(), CatalogError> {
        if self.kinds.contains_key(&kind.id) {
            return Err(CatalogError::DuplicateKind(kind.id));
        }
        self.kinds.insert(kind.id.clone(), kind);
        Ok(())
    }

    /// The kind with the id `id`, if defined.
    pub fn kind(&self, id: &KindId) -> Option<&KindSchema> {
        self.kinds.get(id)
    }

    /// Every kind, in id order.
    pub fn kinds(&self) -> impl Iterator<Item = &KindSchema> {
        self.kinds.values()
    }
}
