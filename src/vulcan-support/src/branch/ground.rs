// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Leaning a blocked front aside for room to stand.

use super::{Forest, Front, SAME_PLACE_MM, lean_per_drop};
use crate::clear::{Beam, clear, turns};
use crate::column::{MAX_LANDING_SLOPE_DEG, MIN_PILLAR_HEIGHT_MM, landing, landing_within};
use crate::placed::Placed;
use crate::profile::{JOIN_DISTANCE_MM, SupportProfile};
use crate::tree::{Landing, TreeNode};
use glam::Vec3;
use vulcan_task::{Cancelled, TaskContext};

/// How many directions a blocked front leans in and how far apart the reaches, mm, shortest first:
/// eight is every 45 degrees, a millimetre the least step leaving the model a body's width.
const ESCAPE_DIRECTIONS: u32 = 8;

const ESCAPE_STEP_MM: f32 = 1.0;

/// How many fronts one worker bends between two looks at whether the task is cancelled.
const FRONTS_AT_ONCE: usize = 16;

/// The longest a support runs straight down to the model under it, mm, with nowhere else to stand
/// (crevice, ledge); further, whatever blocked the column blocks this too.
pub(super) const BRIDGE_MAX_MM: f32 = 6.0;

/// Where a support with nothing under it can lean to find a trunk's worth of room: the knee and
/// what the trunk stands on; the shortest working reach is taken.
pub(super) fn escape(
    front: &Front,
    placed: &Placed<'_>,
    profile: &SupportProfile,
    steepest_deg: f32,
) -> Option<(Vec3, Landing)> {
    let search = Search {
        from_mm: 0.0,
        to_mm: JOIN_DISTANCE_MM,
        reaches: (JOIN_DISTANCE_MM / ESCAPE_STEP_MM).ceil() as u32,
        directions: ESCAPE_DIRECTIONS,
    };
    lean_for_ground(front, placed, profile, steepest_deg, search)
}

/// The longest strut a support with nowhere nearer to stand leans down to find ground,
/// millimetres along it.
const GROUND_SEARCH_MM: f32 = 25.0;

/// How far apart the reaches of the long search for ground are, millimetres across the
/// plate, and how many ways round it looks at each.
const GROUND_SEARCH_STEP_MM: f32 = 1.5;

const GROUND_SEARCH_DIRECTIONS: u32 = 16;

/// [`escape`] carried past the merge reach to a strut [`GROUND_SEARCH_MM`] long, finer round:
/// the last lean offered before running onto the model or being left unstood.
pub(super) fn search_for_ground(
    front: &Front,
    placed: &Placed<'_>,
    profile: &SupportProfile,
    steepest_deg: f32,
) -> Option<(Vec3, Landing)> {
    let reach_per_drop = lean_per_drop(profile);
    let to_mm = GROUND_SEARCH_MM * reach_per_drop / reach_per_drop.hypot(1.0);
    let from_mm = JOIN_DISTANCE_MM.min(to_mm);
    let reaches = ((to_mm - from_mm) / GROUND_SEARCH_STEP_MM).ceil();
    if reaches < 1.0 {
        return None;
    }
    let search = Search {
        from_mm,
        to_mm,
        reaches: reaches as u32,
        directions: GROUND_SEARCH_DIRECTIONS,
    };
    lean_for_ground(front, placed, profile, steepest_deg, search)
}

/// Where a lean for ground looks: `reaches` evenly out past `from_mm` to `to_mm` across
/// the plate, each tried `directions` ways round.
#[derive(Debug, Clone, Copy)]
struct Search {
    from_mm: f32,
    to_mm: f32,
    reaches: u32,
    directions: u32,
}

/// The nearest knee `search` finds a front can lean to and stand under, and what it
/// stands on.
fn lean_for_ground(
    front: &Front,
    placed: &Placed<'_>,
    profile: &SupportProfile,
    steepest_deg: f32,
    search: Search,
) -> Option<(Vec3, Landing)> {
    let (from, radius_mm) = (front.position, front.radius_mm);
    let reach_per_drop = lean_per_drop(profile);
    // A lean costs height, and what is left underneath is the ceiling on it: a support low
    // over the plate can only step aside as far as it can still descend.
    let room_mm = from.z - profile.footing_height_mm() - MIN_PILLAR_HEIGHT_MM;
    let reach_mm = (room_mm * reach_per_drop).min(search.to_mm);
    if reach_mm <= search.from_mm.max(SAME_PLACE_MM) {
        return None;
    }

    for step in 1..=search.reaches {
        let share = step as f32 / search.reaches as f32;
        let ground = search.from_mm + (reach_mm - search.from_mm) * share;
        for way in turns(search.directions as usize) {
            let knee = from + (way * ground).extend(-ground / reach_per_drop);
            // Swept from its own width and clearance down, as a trunk is: see
            // `column::stands_clear`.
            let beam = Beam {
                from,
                to: knee,
                from_radius_mm: radius_mm,
                to_radius_mm: radius_mm,
            }
            .with_clearance(profile.size.distance_mm)
            .trimmed(radius_mm + profile.size.distance_mm);
            if !clear(placed, &beam) {
                continue;
            }
            let stood = landing_within(placed, knee, radius_mm, front.tips, profile, steepest_deg);
            if let Ok(landing) = stood {
                return Some((knee, landing));
            }
        }
    }
    None
}

impl Forest<'_> {
    /// Bends every front the model leaves no room under onto a knee, and carries on from
    /// there. Answers whether any of them moved.
    pub(super) fn bend_blocked(
        &mut self,
        placed: &Placed<'_>,
        task: &TaskContext,
    ) -> Result<bool, Cancelled> {
        // Where each front bends is its own question, so they are asked at once.
        let fronts: Vec<usize> = (0..self.fronts.len()).collect();
        let knees = task.map_chunks(&fronts, FRONTS_AT_ONCE, |_, fronts| {
            fronts
                .iter()
                .filter_map(|&index| Some((index, self.knee(index, placed)?)))
                .collect::<Vec<(usize, Vec3)>>()
        })?;
        let knees = knees.concat();
        let bent = !knees.is_empty();
        for (index, knee) in knees {
            let front = self.fronts[index];
            let node = self.nodes.len();
            self.nodes.push(TreeNode {
                position: knee,
                radius_mm: front.radius_mm,
                parent: None,
                point: None,
                head: None,
            });
            self.nodes[front.node].parent = Some(node);
            self.fronts[index].alive = false;
            self.push_front(Front {
                position: knee,
                node,
                branches: 1,
                alive: true,
                ..front
            });
        }
        Ok(bent)
    }

    /// Where front `index` bends to with no room under it, or `None` if it has room or nowhere.
    fn knee(&self, index: usize, placed: &Placed<'_>) -> Option<Vec3> {
        let front = self.fronts[index];
        // A contact with no head stands as a small pillar onto the model under it.
        if !front.alive || self.nodes[front.node].is_leaf() {
            return None;
        }
        let profile = self.profile(index);
        if landing(placed, front.position, front.radius_mm, front.tips, profile).is_ok() {
            return None;
        }
        escape(&front, placed, profile, MAX_LANDING_SLOPE_DEG).map(|(knee, _)| knee)
    }
}
