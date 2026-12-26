// SPDX-License-Identifier: AGPL-3.0-only
//! Supports placed by a list of rules, taken from the first to the last: each rule finds its spots,
//! leaves out those a support holds already and grows supports under the rest.

use std::sync::Arc;

use glam::{DVec3, Vec3};
use vulcan_geom::paint::Painted;
use vulcan_geom::skin::Skin;
use vulcan_geom::{Buckets, Spot};
use vulcan_task::{Cancelled, TaskContext};

use crate::branch::grow;
use crate::column::SupportPoint;
use crate::edit::{group_of, renamed, sizes, spot_at};
use crate::find::{Ask, Candidate, Island, Solid, Where, find};
use crate::groups::Group;
use crate::placed::{Clearances, ModelParts, Placed};
use crate::profile::Profiles;
use crate::set::{Maker, NoStand, RuleResult, SupportSet, Tip, Unreached};
use crate::tree::SupportTree;

#[cfg(test)]
mod tests;

/// How far round a tip a spot is held, as a share of the spacing of the tip's group. Spots of one
/// layer are a spacing apart, so less than the whole spacing keeps each of them, and more than
/// half of it leaves no room for another between two tips.
pub(crate) const HELD_WITHIN: f32 = 0.75;

/// A tip this near a spot stands at it, mm.
const SAME_PLACE_MM: f32 = 0.1;

/// The share of the work that is done once the spots are found.
const FOUND: f32 = 0.4;

/// The share of the work the rules are, once the spots are found.
const RULED: f32 = 0.5;

/// One rule: where supports go and what is put there.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    /// The number that names the rule in its list.
    pub number: u32,
    /// The kind of spot.
    pub place: Where,
    /// The least and most height above the model's lowest point, mm; the most may be infinite.
    pub height_mm: [f32; 2],
    /// The least and most area of what a spot is on, mm2, as [`Ask::area_mm2`] counts it; the most
    /// may be infinite.
    pub area_mm2: [f32; 2],
    /// What the supports are built to.
    pub group: Group,
    /// Whether trees may run into thicker supports that stand already.
    pub join: bool,
}

/// What the surface of one part has beside its mesh.
#[derive(Debug, Clone, Default)]
pub struct Surfaced {
    /// Its skin.
    pub skin: Option<Arc<Skin>>,
    /// Its painted area, which a rule for painted areas asks about, in imported coordinates times
    /// the model's size.
    pub paint: Option<Painted>,
}

/// The tips that stand, as what they hold.
struct Standing {
    /// Each tip with how far round it a spot is held, mm.
    balls: Buckets<(Vec3, f32)>,
}

impl Standing {
    fn add(&mut self, tip: Vec3, spacing_mm: f32) {
        self.balls
            .insert(tip.truncate(), (tip, HELD_WITHIN * spacing_mm));
    }

    /// Whether a tip holds `spot`. A spot on an island is held by a tip on that island that is
    /// near it across the plate, since the island's support may stand at a point well under it,
    /// and by a tip that stands at the spot.
    fn holds(&self, spot: &Candidate, islands: &[Island]) -> bool {
        let Some(island) = spot.island else {
            return within(&self.balls, spot.at);
        };
        let island = &islands[island as usize];
        let at = spot.at;
        self.balls.around(at.truncate()).any(|&(tip, radius)| {
            tip.distance(at) <= SAME_PLACE_MM
                || island.held_by(tip) && tip.truncate().distance(at.truncate()) <= radius
        })
    }
}

/// Whether `at` lies in one of `balls`, none of which is wider than a bucket is.
fn within(balls: &Buckets<(Vec3, f32)>, at: Vec3) -> bool {
    balls
        .around(at.truncate())
        .any(|&(centre, radius)| centre.distance_squared(at) <= radius * radius)
}

/// `start` with the supports `rules` ask for under `model`, its layers read `layer_mm` thick.
/// `surfaced` has what the surface of each part of `model` has, in the parts' order. No rule puts
/// a tip on the wall of a hollow.
///
/// The tips of `start` hold what is round them. A spot on a part that begins in the air is held
/// only by a tip on that part. Where a spot cannot be supported, the spots near it that it kept
/// out are tried instead. A spot a rule cannot support is listed with the rule unless a standing
/// support holds it.
pub fn run(
    model: &ModelParts,
    surfaced: &[Surfaced],
    rules: &[Rule],
    mut start: SupportSet,
    layer_mm: f64,
    task: &TaskContext,
) -> Result<SupportSet, Cancelled> {
    let pass = start.passes;
    start.passes += 1;
    start.rules.clear();
    start.edits.clear();
    if rules.is_empty() {
        return Ok(start);
    }
    // The frame turns and scales along the imported axes.
    let frame = model.frame.matrix3;
    let size = DVec3::new(
        frame.x_axis.length(),
        frame.y_axis.length(),
        frame.z_axis.length(),
    );
    let solids: Vec<Solid<'_>> = model
        .parts
        .iter()
        .zip(surfaced)
        .map(|((mesh, _, placement, _), surfaced)| Solid {
            mesh,
            to_plate: *placement,
            skin: surfaced.skin.as_ref(),
            paint: surfaced.paint.as_ref(),
            size,
        })
        .collect();
    let asks: Vec<Ask> = rules
        .iter()
        .map(|rule| Ask {
            place: rule.place,
            spacing_mm: rule.group.spacing_mm,
            inset_mm: rule.group.size.tip_mm / 2.0,
            height_mm: rule.height_mm,
            area_mm2: rule.area_mm2,
            sheets: false,
        })
        .collect();
    let finds = find(&solids, layer_mm, &asks, task)?;
    task.set_progress(FOUND);

    let numbers: Vec<u16> = rules
        .iter()
        .map(|rule| group_of(&mut start, rule.group.clone()))
        .collect();
    let widest_mm = start
        .groups
        .iter()
        .fold(0.0, |widest: f32, group| widest.max(group.spacing_mm));
    let cell_mm = HELD_WITHIN * widest_mm;
    let mut standing = Standing {
        balls: Buckets::new(cell_mm),
    };
    for tree in &start.trees {
        for (node, at) in tree.nodes().iter().enumerate() {
            if at.point.is_some() {
                let group = &start.groups[usize::from(tree.head_group(node))];
                standing.add(at.position, group.spacing_mm);
            }
        }
    }

    let clearances = Clearances::default();
    let placed = Placed::new(model, &clearances);
    let candidates: usize = finds.by_ask.iter().map(Vec::len).sum();
    let mut done = 0;
    // For each rule the radius of its balls and the spots of its that found no stand.
    let mut failed: Vec<(f32, Vec<(Candidate, NoStand)>)> = Vec::with_capacity(rules.len());
    for ((rule, found), group) in rules.iter().zip(&finds.by_ask).zip(numbers) {
        task.check()?;
        let built = sizes(&start);
        let profiles = Profiles::new(&built).expect("every rule has a group");
        // A spot on a surface that takes no tip gets no support and is not listed.
        let mut untried: Vec<Candidate> = found
            .iter()
            .filter(|candidate| placed.may_tip(candidate.at))
            .copied()
            .collect();
        let (mut tips, mut lost) = (0, Vec::new());
        // Each round tries the spots no tip and no other spot of the round holds, until none is
        // left that was only kept out by a spot that then failed.
        while !untried.is_empty() {
            task.check()?;
            // What a round has taken holds its ball before anything of it has grown.
            let mut taken = Buckets::new(cell_mm);
            let (mut wanted, mut kept_out) = (Vec::new(), Vec::new());
            for candidate in untried {
                let at = candidate.at;
                if standing.holds(&candidate, &finds.islands) {
                    continue;
                }
                if candidate.island.is_none() && within(&taken, at) {
                    kept_out.push(candidate);
                } else {
                    taken.insert(at.truncate(), (at, HELD_WITHIN * rule.group.spacing_mm));
                    wanted.push(candidate);
                }
            }
            untried = kept_out;
            let points: Vec<SupportPoint> = wanted
                .iter()
                .map(|candidate| SupportPoint {
                    contact: candidate.at,
                    group,
                })
                .collect();
            let beside: &[SupportTree] = if rule.join { &start.trees } else { &[] };
            let grown = grow(&points, beside, &placed, profiles, task)?;

            // Tips are numbered in the order of their spots.
            let mut stood: Vec<(usize, Vec3, u16)> = grown
                .trees
                .iter()
                .flat_map(|tree| {
                    tree.nodes().iter().enumerate().filter_map(|(node, at)| {
                        Some((at.point?, at.position, tree.head_group(node)))
                    })
                })
                .collect();
            stood.sort_unstable_by_key(|(point, ..)| *point);
            let mut named = vec![0; points.len()];
            tips += stood.len() as u32;
            for (point, contact, head) in stood {
                named[point] = start.tips.len();
                start.tips.push(Tip {
                    spot: tip_spot(model, &placed, contact),
                    maker: Maker::Rule {
                        pass,
                        rule: rule.number,
                    },
                });
                standing.add(contact, start.groups[usize::from(head)].spacing_mm);
            }
            start
                .trees
                .extend(grown.trees.iter().map(|tree| renamed(tree, &named)));
            lost.extend(
                grown
                    .failed
                    .iter()
                    .map(|&(point, why)| (wanted[point], why)),
            );
        }
        failed.push((HELD_WITHIN * rule.group.spacing_mm, lost));
        start.rules.push(RuleResult {
            rule: rule.number,
            tips,
            unreached: Vec::new(),
        });
        done += found.len();
        task.set_progress(FOUND + RULED * done as f32 / candidates.max(1) as f32);
    }

    for (result, (radius_mm, failed)) in start.rules.iter_mut().zip(failed) {
        task.check()?;
        // A spot tried in place of a listed one is within that one's ball and is not listed too.
        let mut listed = Buckets::new(cell_mm);
        for (candidate, why) in failed {
            let at = candidate.at;
            let told = candidate.island.is_none() && within(&listed, at);
            if told || standing.holds(&candidate, &finds.islands) {
                continue;
            }
            listed.insert(at.truncate(), (at, radius_mm));
            result.unreached.push(Unreached {
                spot: tip_spot(model, &placed, at),
                why,
            });
        }
    }
    start.drop_unused();
    Ok(start)
}

/// The spot of the surface point nearest to `contact`, with the number of its face.
fn tip_spot(model: &ModelParts, placed: &Placed<'_>, contact: Vec3) -> Spot {
    let hit = placed
        .surface_at(contact, None, f32::INFINITY, None)
        .expect("a model with spots has a surface");
    // A normal comes back by the transpose of what takes spots out.
    let facing = (model.frame.matrix3.transpose() * hit.normal).normalize_or_zero();
    spot_at(model, placed, hit.at.as_vec3(), facing, hit.origin)
}
