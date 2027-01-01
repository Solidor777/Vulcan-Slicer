// SPDX-License-Identifier: AGPL-3.0-only

//! The handles at the ends of the chosen supports: one at each chosen tip and one at the foot of
//! its tree. A drag takes hold there.

use std::collections::HashSet;

use eframe::egui::{Pos2, vec2};
use glam::{DVec3, Vec3};
use vulcan_support::pick::Part;

use super::fins::HANDLE_PT;
use super::{Held, SLACK_PT, Sight};

/// A handle of a chosen support.
#[derive(Clone, Copy)]
pub(super) struct End {
    /// The tree, by its index in the set.
    pub(super) tree: usize,
    /// The tip or the foot.
    pub(super) part: Part,
    /// Where the handle is, world millimetres.
    pub(super) at: DVec3,
}

/// The handles of the supports of the tips `chosen` of `held` that the picture shows, each with
/// where it is on the screen.
pub(super) fn shown_ends(sight: &Sight, held: Held<'_>, chosen: &[usize]) -> Vec<(End, Pos2)> {
    let place = |tree: usize, part: Part, local: Vec3| {
        let at = held.supports.placement.transform_point3(local.as_dvec3());
        if sight.beyond(at) > 0.0 {
            return None;
        }
        let on = sight.camera.project(at, sight.viewport())?;
        let on = sight.rect.min + vec2(on.x as f32, on.y as f32);
        Some((End { tree, part, at }, on))
    };
    let chosen: HashSet<usize> = chosen.iter().copied().collect();
    let mut ends = Vec::new();
    for (index, tree) in held.supports.set.trees.iter().enumerate() {
        let before = ends.len();
        let mut holds = false;
        for (node, at) in tree.nodes().iter().enumerate() {
            if at.point.is_some_and(|tip| chosen.contains(&tip)) {
                holds = true;
                ends.extend(place(index, Part::Tip(node), at.position));
            }
        }
        if holds {
            // The foot comes first, so that a tip is drawn over it where the two meet.
            if let Some(foot) = place(index, Part::Foot, tree.landing().base) {
                ends.insert(before, foot);
            }
        }
    }
    ends
}

/// The handle of the supports of the tips `chosen` that the pointer at `pos` is on: the one
/// nearest on the screen, and of two in one place the one nearer the eye.
pub(super) fn end_under(sight: &Sight, held: Held<'_>, chosen: &[usize], pos: Pos2) -> Option<End> {
    let reach = HANDLE_PT + SLACK_PT as f32 / 2.0;
    let ray = sight.ray(pos);
    let depth = |end: &End| (end.at - ray.from).dot(ray.direction);
    shown_ends(sight, held, chosen)
        .into_iter()
        .filter(|&(_, on)| on.distance(pos) <= reach)
        .min_by(|(a, on_a), (b, on_b)| {
            let near = on_a.distance(pos).total_cmp(&on_b.distance(pos));
            near.then_with(|| depth(a).total_cmp(&depth(b)))
        })
        .map(|(end, _)| end)
}
