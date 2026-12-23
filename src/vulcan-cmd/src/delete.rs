// SPDX-License-Identifier: GPL-3.0-only
//! Delete rules: how a kind of object removes itself, with what depends on it.
//!
//! The shared delete command groups the selection by rule and runs every rule inside one edit,
//! so a selection that mixes kinds of different mods is removed as one history entry.

use std::fmt;
use std::sync::Arc;

use vulcan_graph::{KindId, ObjectId, ParamValues, Transaction};

use crate::{CommandError, PromptLayout, Session};

/// Removes the given objects, and what depends on them, inside the edit `transaction` is part of.
/// The parameters are those of the delete command run.
pub type DeleteFn = Arc<
    dyn Fn(&mut Transaction<'_>, &[ObjectId], &ParamValues) -> Result<(), CommandError>
        + Send
        + Sync,
>;

/// Decides from the session which prompt fields a delete of the given objects needs, or `None`
/// when it needs none.
pub type DeletePromptFn = fn(&Session, &[ObjectId]) -> Option<PromptLayout>;

/// How the objects of some kinds are deleted.
///
/// One rule may serve several kinds. A rule serves all the kinds whose objects its removal has to
/// handle together, because it removes them in a fixed cross-kind order with clean-up shared
/// between them.
#[derive(Clone)]
pub struct DeleteRule {
    /// The kinds whose objects this rule removes.
    pub kinds: Vec<KindId>,
    /// Removes the given objects of those kinds, with their dependents.
    pub delete: DeleteFn,
    /// The prompt fields this rule needs for the given objects.
    pub prompt: Option<DeletePromptFn>,
}

impl DeleteRule {
    /// A rule that removes the objects of `kinds` with `delete` and asks for no prompt field.
    pub fn new(
        kinds: Vec<KindId>,
        delete: impl Fn(&mut Transaction<'_>, &[ObjectId], &ParamValues) -> Result<(), CommandError>
        + Send
        + Sync
        + 'static,
    ) -> DeleteRule {
        DeleteRule {
            kinds,
            delete: Arc::new(delete),
            prompt: None,
        }
    }

    /// Sets the function that decides which prompt fields this rule needs.
    pub fn with_prompt(mut self, prompt: DeletePromptFn) -> DeleteRule {
        self.prompt = Some(prompt);
        self
    }
}

impl fmt::Debug for DeleteRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeleteRule")
            .field("kinds", &self.kinds)
            .field("prompt", &self.prompt.is_some())
            .finish_non_exhaustive()
    }
}
