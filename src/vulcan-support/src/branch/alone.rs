// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! One support grown on its own.

use vulcan_task::{Cancelled, TaskContext};

use super::grow;
use crate::column::SupportPoint;
use crate::placed::Placed;
use crate::profile::Profiles;
use crate::tree::SupportTree;

/// What [`grow`] builds for `point` alone, with no other support to run into: a whole support or
/// a small pillar, or `None` where neither stands. The tree names the point 0.
pub fn grown_alone(
    point: SupportPoint,
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
    task: &TaskContext,
) -> Result<Option<SupportTree>, Cancelled> {
    Ok(grow(&[point], &[], placed, profiles, task)?.trees.pop())
}
