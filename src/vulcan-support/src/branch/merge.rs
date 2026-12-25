// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Joining fronts, highest meeting point first.

use super::carriers::{THICKER_BY_MM, meeting_on};
use super::harvest::stands;
use super::speculate::Judged;
use super::{Forest, Front, MOST_BRANCHES, SAME_PLACE_MM, lean_per_drop};
use crate::clear::{Beam, clear};
use crate::column::{PLATE_Z_MM, stands_clear};
use crate::placed::Placed;
use crate::profile::{JOIN_DISTANCE_MM, LONGEST_STRUT_MM};
use crate::tree::{Landing, TreeNode};
use glam::{Vec2, Vec3};
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use vulcan_task::{Cancelled, TaskContext};

/// How far both fronts of a refused merge first drop straight down before a retry, mm, each
/// retry twice the last: what blocks a strut is mostly just under the tips.
const DROP_STEP_MM: f32 = 1.0;

/// The drop a refused merge at `drop_mm` is tried again at: doubling, so a pair standing
/// `h` mm up is retried about log₂ h times before it meets the plate.
fn lower(drop_mm: f32) -> f32 {
    (2.0 * drop_mm).max(DROP_STEP_MM)
}

/// Two fronts that could merge, or a front and the carrier it could run into, and how
/// high up they would meet.
#[derive(Debug, Clone, Copy)]
pub(super) struct Candidate {
    pub(super) meet: Vec3,
    pub(super) a: usize,
    /// The other front, or the carrier when `onto_carrier`.
    pub(super) b: usize,
    pub(super) onto_carrier: bool,
    /// How far both fronts drop straight down before they lean towards `meet`,
    /// millimetres.
    pub(super) drop_mm: f32,
}

// A front runs into a thicker support before it meets another front, so it goes straight to it
// rather than to a joint and back; then the highest meeting point first.
impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.onto_carrier
            .cmp(&other.onto_carrier)
            .then_with(|| self.meet.z.total_cmp(&other.meet.z))
            .then_with(|| other.a.cmp(&self.a))
            .then_with(|| other.b.cmp(&self.b))
            .then_with(|| other.drop_mm.total_cmp(&self.drop_mm))
    }
}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Candidate {}

/// Where `front` leans from once it has dropped `drop_mm` straight down.
fn dropped(front: &Front, drop_mm: f32) -> Vec3 {
    front.position - Vec3::Z * drop_mm
}

/// The highest point both `a` and `b` reach within `reach_per_drop`, the ground a strut covers
/// per mm of descent, solved in the vertical plane through them.
fn meeting_point(a: Vec3, b: Vec3, reach_per_drop: f32) -> Vec3 {
    let offset = Vec2::new(b.x - a.x, b.y - a.y);
    let ground = offset.length();
    if ground < SAME_PLACE_MM {
        return Vec3::new(a.x, a.y, a.z.min(b.z));
    }

    // Where along the ground between them the two descents meet: the midpoint, shifted
    // towards the lower of the two by however much head start the higher one has.
    let from_a = f32::midpoint(ground, (a.z - b.z) * reach_per_drop).clamp(0.0, ground);
    let z = (a.z - from_a / reach_per_drop).min(b.z - (ground - from_a) / reach_per_drop);

    let fraction = from_a / ground;
    Vec3::new(a.x + offset.x * fraction, a.y + offset.y * fraction, z)
}

impl Forest<'_> {
    /// Merges what can be merged, highest meeting point first.
    pub(super) fn merge(
        &mut self,
        placed: &Placed<'_>,
        task: &TaskContext,
    ) -> Result<(), Cancelled> {
        let mut heap = BinaryHeap::new();
        let mut judged = Judged::default();
        for index in 0..self.fronts.len() {
            for other in self.neighbours(index) {
                if other < index {
                    self.offer(&mut heap, index, other, 0.0);
                }
            }
            self.offer_carriers(&mut heap, index);
        }

        while let Some(candidate) = heap.pop() {
            task.check()?;
            if candidate.onto_carrier {
                if self.fronts[candidate.a].alive
                    && self.has_room(candidate.a, candidate.b)
                    && self.reaches(&candidate, placed)
                {
                    self.land_on_carrier(&candidate);
                }
                continue;
            }
            if !self.fronts[candidate.a].alive || !self.fronts[candidate.b].alive {
                continue;
            }
            if !self.accepted(&candidate, &mut heap, &mut judged, placed, task)? {
                self.offer(
                    &mut heap,
                    candidate.a,
                    candidate.b,
                    lower(candidate.drop_mm),
                );
                continue;
            }

            let merged = self.join(&candidate);
            for other in self.neighbours(merged) {
                self.offer(&mut heap, merged, other, 0.0);
            }
            self.offer_carriers(&mut heap, merged);
        }
        Ok(())
    }

    /// Offers the heap every carrier front `a` could run into, and where.
    fn offer_carriers(&self, heap: &mut BinaryHeap<Candidate>, a: usize) {
        let front = &self.fronts[a];
        if !front.alive {
            return;
        }
        let profile = self.profile(a);
        for b in self.carriers.near(front.position) {
            let carrier = &self.carriers.all[b];
            if carrier.radius_mm < front.radius_mm + THICKER_BY_MM || !self.has_room(a, b) {
                continue;
            }
            if let Some(meet) = meeting_on(front.position, carrier, profile) {
                heap.push(Candidate {
                    meet,
                    a,
                    b,
                    onto_carrier: true,
                    drop_mm: 0.0,
                });
            }
        }
    }

    /// Whether the strut from a front to the carrier it would run into clears the model.
    fn reaches(&self, candidate: &Candidate, placed: &Placed<'_>) -> bool {
        let front = &self.fronts[candidate.a];
        let profile = self.profile(candidate.a);
        let strut = Beam {
            from: front.position,
            to: candidate.meet,
            from_radius_mm: front.radius_mm,
            to_radius_mm: front.radius_mm,
        }
        .with_clearance(profile.size.distance_mm);
        clear(placed, &strut)
    }

    /// Whether the trunk under `carrier` can take on the tips of front `a` within both
    /// groups' tips a trunk carries.
    fn has_room(&self, a: usize, carrier: usize) -> bool {
        let tree = self.carriers.all[carrier].tree;
        let mine = self.profile(a).size.most_tips as usize;
        let here = self.carried.get(&tree).copied().unwrap_or(0);
        self.carriers
            .has_room(tree, here + self.fronts[a].tips, mine)
    }

    /// Ends a front on the carrier of `candidate`: it needs no trunk and no foot.
    fn land_on_carrier(&mut self, candidate: &Candidate) {
        let tree = self.carriers.all[candidate.b].tree;
        *self.carried.entry(tree).or_default() += self.fronts[candidate.a].tips;
        self.fronts[candidate.a].alive = false;
        self.landed.push((
            candidate.a,
            Landing {
                base: candidate.meet,
                on_model: true,
                pad_offset: Vec2::ZERO,
                pad_cut: None,
                on_support: true,
                in_plate: false,
            },
        ));
    }

    /// Works out where `a` and `b` meet once both drop `drop_mm` straight down and offers it to the
    /// heap; fronts of two groups meet within both groups' angles and tips.
    pub(super) fn offer(&self, heap: &mut BinaryHeap<Candidate>, a: usize, b: usize, drop_mm: f32) {
        let (one, two) = (&self.fronts[a], &self.fronts[b]);
        let (first, second) = (self.profile(a), self.profile(b));
        let ground = Vec2::new(
            two.position.x - one.position.x,
            two.position.y - one.position.y,
        );
        let most_tips = first.size.most_tips.min(second.size.most_tips);
        if ground.length() > JOIN_DISTANCE_MM || one.tips + two.tips > most_tips as usize {
            return;
        }
        let reach_per_drop = lean_per_drop(first).min(lean_per_drop(second));
        let (from_one, from_two) = (dropped(one, drop_mm), dropped(two, drop_mm));
        let meet = meeting_point(from_one, from_two, reach_per_drop);
        if !self.builds(meet, [(one, from_one), (two, from_two)], drop_mm) {
            return;
        }
        heap.push(Candidate {
            meet,
            a,
            b,
            onto_carrier: false,
            drop_mm,
        });
    }

    /// Whether a joint at `meet` can be built from `fronts`, each leaning from where it dropped:
    /// no branch longer than a strut may be, nor longer than the joint stands over the plate.
    fn builds(&self, meet: Vec3, fronts: [(&Front, Vec3); 2], drop_mm: f32) -> bool {
        // Two branches of no length are a merge that has already happened. One is the other
        // front coming down onto this one, which is a joint unless it is a contact or full.
        let branch_mm = |from: Vec3| (from - meet).length();
        let onto_full = |(front, from): &(&Front, Vec3)| {
            branch_mm(*from) < SAME_PLACE_MM
                && (self.nodes[front.node].is_leaf()
                    || (drop_mm <= 0.0 && front.branches >= MOST_BRANCHES))
        };
        let longest_branch_mm = branch_mm(fronts[0].1).max(branch_mm(fronts[1].1));
        longest_branch_mm >= SAME_PLACE_MM
            && !fronts.iter().any(onto_full)
            && longest_branch_mm <= LONGEST_STRUT_MM
            && meet.z - PLATE_Z_MM >= longest_branch_mm
    }

    /// Whether the two struts of `candidate` can be built: clear of the model, and with
    /// room under the meeting point for a trunk to stand.
    pub(super) fn accepts(&self, candidate: &Candidate, placed: &Placed<'_>) -> bool {
        let (a, b) = (&self.fronts[candidate.a], &self.fronts[candidate.b]);
        let joint_mm = a.radius_mm.max(b.radius_mm);
        let clearance_mm = self
            .profile(candidate.a)
            .size
            .distance_mm
            .max(self.profile(candidate.b).size.distance_mm);
        let reaches = |front: &Front| {
            let from = dropped(front, candidate.drop_mm);
            let drop = Beam {
                from: front.position,
                to: from,
                from_radius_mm: front.radius_mm,
                to_radius_mm: front.radius_mm,
            };
            let beam = Beam {
                from,
                to: candidate.meet,
                from_radius_mm: front.radius_mm,
                to_radius_mm: joint_mm,
            }
            .with_clearance(clearance_mm);
            let leans = from.distance(candidate.meet) >= SAME_PLACE_MM;
            stands_clear(placed, &drop, self.profile(candidate.a))
                && (!leans || clear(placed, &beam))
        };

        let tips = a.tips + b.tips;
        let under = self.profiles.of(self.profiles.heavier(a.group, b.group));
        let branch_mm = |front: &Front| dropped(front, candidate.drop_mm).distance(candidate.meet);
        reaches(a)
            && reaches(b)
            && stands(
                candidate.meet,
                joint_mm,
                tips,
                placed,
                under,
                branch_mm(a).max(branch_mm(b)),
            )
    }

    /// Hangs both fronts of `candidate` off a new node at the meeting point; the joint keeps the
    /// branches' width, only the trunk widens, built to the heavier head.
    fn join(&mut self, candidate: &Candidate) -> usize {
        let (a, b) = (self.fronts[candidate.a], self.fronts[candidate.b]);
        let radius_mm = a.radius_mm.max(b.radius_mm);

        // A front the other comes straight down onto is the joint itself.
        let onto = [a, b].into_iter().find(|front| {
            candidate.drop_mm <= 0.0 && front.position.distance(candidate.meet) < SAME_PLACE_MM
        });
        let node = if let Some(onto) = onto {
            self.nodes[onto.node].radius_mm = radius_mm;
            onto.node
        } else {
            self.nodes.push(TreeNode {
                position: candidate.meet,
                radius_mm,
                parent: None,
                point: None,
                head: None,
            });
            self.nodes.len() - 1
        };
        for front in [a, b].into_iter().filter(|front| front.node != node) {
            let from = self.dropped_node(&front, candidate.drop_mm, node);
            self.nodes[front.node].parent = Some(from);
        }
        self.fronts[candidate.a].alive = false;
        self.fronts[candidate.b].alive = false;

        self.push_front(Front {
            position: candidate.meet,
            radius_mm,
            tips: a.tips + b.tips,
            group: self.profiles.heavier(a.group, b.group),
            node,
            branches: onto.map_or(2, |onto| onto.branches + 1),
            alive: true,
        })
    }

    /// The node `front` leans to `parent` from: a new one `drop_mm` straight under it, or
    /// its own where it does not drop.
    fn dropped_node(&mut self, front: &Front, drop_mm: f32, parent: usize) -> usize {
        let from = dropped(front, drop_mm);
        if drop_mm <= 0.0 || from.distance(self.nodes[parent].position) < SAME_PLACE_MM {
            return parent;
        }
        let node = self.nodes.len();
        self.nodes.push(TreeNode {
            position: from,
            radius_mm: front.radius_mm,
            parent: Some(parent),
            point: None,
            head: None,
        });
        node
    }
}
