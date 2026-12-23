// SPDX-License-Identifier: GPL-3.0-only
//! The active member of each tool slot: the member whose icon the slot's grid button shows and
//! whose command a click on the button runs.

use std::collections::BTreeMap;

use vulcan_cmd::CommandId;

use crate::{Icon, UiRegistry};

/// The active member of every slot that has had a member run. The choice lives for one run of
/// the program.
#[derive(Debug, Default)]
pub(crate) struct SlotState {
    /// The active member of each slot, keyed by the slot's first member.
    active: BTreeMap<CommandId, CommandId>,
}

impl SlotState {
    /// The active entry of `members`, the slot that starts with `first`: the member that ran
    /// last, or the first member while none of the others has.
    pub(crate) fn active<'a>(
        &self,
        first: &CommandId,
        members: &'a [(CommandId, Icon)],
    ) -> &'a (CommandId, Icon) {
        self.active
            .get(first)
            .and_then(|active| members.iter().find(|(member, _)| member == active))
            .unwrap_or(&members[0])
    }

    /// Notes that `command` ran: when it is a member of a slot, it becomes that slot's active
    /// member. A command outside every slot changes nothing.
    pub(crate) fn ran(&mut self, command: &CommandId, registry: &UiRegistry) {
        if let Some(first) = registry.slot_of(command) {
            self.active.insert(first.clone(), command.clone());
        }
    }
}
