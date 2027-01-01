// SPDX-License-Identifier: AGPL-3.0-only
//! Supports placed by a list of rules, taken from the first to the last: each rule finds its spots,
//! leaves out those a support holds already and grows supports under the rest. A rule of fins lays
//! its walls under the surfaces first, and grows trees under the spots they leave and then under
//! the parts of the surfaces that are still not held.

use std::collections::BTreeSet;
use std::sync::Arc;

use glam::{DVec3, Vec3};
use vulcan_geom::paint::Painted;
use vulcan_geom::skin::Skin;
use vulcan_geom::{Buckets, Spot};
use vulcan_task::{Cancelled, TaskContext};

use crate::SUPPORT;
use crate::branch::{Grown, grow};
use crate::column::SupportPoint;
use crate::edit::{carrying, group_of, renamed, sizes, spot_at};
use crate::find::{Ask, Candidate, Finds, Island, SHEET_CELL_MM, Sheet, Solid, Where, find};
use crate::fins::{self, Fin, SHORTEST_PIECE_MM};
use crate::groups::{Group, Shape};
use crate::placed::{Clearances, ModelParts, Obstacle, Placed};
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

/// The tips and fins that stand, as what they hold.
struct Standing {
    /// Each tip with how far round it a spot is held, mm.
    balls: Buckets<(Vec3, f32)>,
}

impl Standing {
    fn add(&mut self, tip: Vec3, spacing_mm: f32) {
        self.balls
            .insert(tip.truncate(), (tip, HELD_WITHIN * spacing_mm));
    }

    /// Adds every place `fin` holds, `groups` being those its number names.
    fn add_fin(&mut self, fin: &Fin, groups: &[Group]) {
        let spacing_mm = groups[usize::from(fin.group)].spacing_mm;
        for at in fins::contacts(fin) {
            self.add(at, spacing_mm);
        }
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

/// The tips of rules in `set` that a support put by hand makes one too many, as indices into its
/// tips: those on its surface within [`HELD_WITHIN`] of a hand tip's spacing of it. The tip of an island goes only
/// for a hand tip that stands at it, as one beside it may not hold the island. A rule's support stays
/// whole where another support stands on it, a hand brace ties it, or one of its tips is at a spot
/// of `changed`, those that edits by hand have changed.
pub fn held_by_hand(set: &SupportSet, changed: &[Spot]) -> Vec<usize> {
    let widest_mm = set
        .groups
        .iter()
        .fold(0.0, |widest: f32, group| widest.max(group.spacing_mm));
    let mut hand = Standing {
        balls: Buckets::new(HELD_WITHIN * widest_mm),
    };
    let mut any = false;
    for tree in &set.trees {
        for (node, at) in tree.nodes().iter().enumerate() {
            if let Some(tip) = at.point
                && matches!(set.tips[tip].maker, Maker::Hand { .. })
            {
                let group = &set.groups[usize::from(tree.head_group(node))];
                hand.add(at.position, group.spacing_mm);
                any = true;
            }
        }
    }
    if !any {
        return Vec::new();
    }
    let doubled = |tip: usize, at: Vec3| {
        let Tip { maker, island, .. } = set.tips[tip];
        matches!(maker, Maker::Rule { .. })
            && if island {
                let mut near = hand.balls.around(at.truncate());
                near.any(|&(other, _)| other.distance(at) <= SAME_PLACE_MM)
            } else {
                // A surface that needs support rises at most as far as it runs, so what stands
                // steeper above or below the hand tip is another surface.
                let mut near = hand.balls.around(at.truncate());
                near.any(|&(other, radius)| {
                    let between = at - other;
                    between.length() <= radius
                        && between.z.abs() <= between.truncate().length() + SAME_PLACE_MM
                })
            }
    };
    let braced: BTreeSet<usize> = set
        .braces
        .iter()
        .flat_map(|brace| [brace.first, brace.second])
        .collect();
    let theirs = |tip: usize| braced.contains(&tip) || changed.contains(&set.tips[tip].spot);
    // Each with the tree it is on.
    let mut found: Vec<(usize, usize)> = Vec::new();
    for (index, tree) in set.trees.iter().enumerate() {
        let before = found.len();
        for node in tree.nodes() {
            if let Some(tip) = node.point
                && doubled(tip, node.position)
            {
                found.push((index, tip));
            }
        }
        if found.len() > before && tree.points().any(theirs) {
            found.truncate(before);
        }
    }
    if !found.is_empty() {
        let carrying = carrying(set);
        found.retain(|(tree, _)| !carrying.contains(tree));
    }
    found.into_iter().map(|(_, tip)| tip).collect()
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
/// The tips and fins of `start` hold what is round them, and trees keep their distance from its
/// fins. A spot on a part that begins in the air is held only by a tip on that part. Where a spot
/// cannot be supported, the spots near it that it kept out are tried instead. A spot a rule cannot
/// support is listed with the rule unless a standing support holds it.
pub fn run(
    model: &ModelParts,
    surfaced: &[Surfaced],
    rules: &[Rule],
    mut start: SupportSet,
    layer_mm: f64,
    task: &TaskContext,
) -> Result<SupportSet, Cancelled> {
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
            sheets: rule.group.shape == Shape::Fin,
        })
        .collect();
    let finds = find(&solids, layer_mm, &asks, task)?;
    task.set_progress(FOUND);

    // Each rule's group, and the group of its trees: a rule of fins has a second one, for the
    // trees under what its fins leave.
    let numbers: Vec<[u16; 2]> = rules
        .iter()
        .map(|rule| {
            let own = group_of(&mut start, rule.group.clone());
            let trees = match rule.group.shape {
                Shape::Fin => group_of(
                    &mut start,
                    Group {
                        shape: Shape::Tree,
                        ..rule.group.clone()
                    },
                ),
                _ => own,
            };
            [own, trees]
        })
        .collect();
    let (set, blocked) = grown_over(model, rules, &finds, &numbers, start.clone(), &[], task)?;
    if blocked.is_empty() {
        return Ok(set);
    }
    // Fins stand where a tree would hold a place, so the rules run once more with those trees
    // grown before the fins, which then keep their distance.
    let (set, _) = grown_over(model, rules, &finds, &numbers, start, &blocked, task)?;
    Ok(set)
}

/// A place a fin must leave to a tree.
struct Reserved {
    /// The contact on the model's surface, millimetres.
    at: Vec3,
    /// Its rule, as an index into the rules.
    rule: usize,
}

/// [`run`] from the spots on: `finds` for the rules and `numbers`, each rule's group and the group
/// of its trees. The trees of `reserved` grow before the first fin is laid. Also answers the listed
/// places that would have a stand if there were no fins.
fn grown_over(
    model: &ModelParts,
    rules: &[Rule],
    finds: &Finds,
    numbers: &[[u16; 2]],
    mut start: SupportSet,
    reserved: &[Reserved],
    task: &TaskContext,
) -> Result<(SupportSet, Vec<Reserved>), Cancelled> {
    // The rules of this run are the last to have been added.
    let pass = start.passes - 1;
    let mut waiting = reserved;
    let mut reserved_tips = vec![0; rules.len()];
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

    for fin in &start.fins {
        standing.add_fin(fin, &start.groups);
    }

    // The answers kept take the walls in, so new walls need new ones.
    let mut walls = fins::walls(&start, task)?;
    let mut clearances = Clearances::default();
    let candidates: usize = finds.by_ask.iter().map(Vec::len).sum();
    let mut done = 0;
    // For each rule the radius of its balls and the spots of its that found no stand.
    let mut failed: Vec<(f32, Vec<(Candidate, NoStand)>)> = Vec::with_capacity(rules.len());
    for (index, ((rule, found), [own, group])) in rules
        .iter()
        .zip(&finds.by_ask)
        .zip(numbers.iter().copied())
        .enumerate()
    {
        task.check()?;
        if rule.group.shape == Shape::Fin {
            for reserved in std::mem::take(&mut waiting) {
                let placed = beside(model, &clearances, walls.as_ref());
                let built = sizes(&start);
                let profiles = Profiles::new(&built).expect("every rule has a group");
                let point = SupportPoint {
                    contact: reserved.at,
                    group: numbers[reserved.rule][1],
                };
                let grown = grow(&[point], &start.trees, &placed, profiles, task)?;
                let maker = Maker::Rule {
                    pass,
                    rule: rules[reserved.rule].number,
                };
                reserved_tips[reserved.rule] += take_in(
                    &mut start,
                    &mut standing,
                    (&grown, maker),
                    &finds.islands,
                    model,
                    &placed,
                );
            }
            let maker = Maker::Rule {
                pass,
                rule: rule.number,
            };
            let first = start.fins.len();
            let placed = beside(model, &clearances, walls.as_ref());
            let sheets = &finds.sheets[index];
            lay_fins(
                &mut start,
                sheets,
                (own, maker),
                &standing,
                model,
                &placed,
                task,
            )?;
            if start.fins.len() > first {
                fins::settle_feet(&mut start.fins, &start.groups);
                walls = fins::walls(&start, task)?;
                clearances = Clearances::default();
                for fin in &start.fins[first..] {
                    standing.add_fin(fin, &start.groups);
                }
            }
        }
        let placed = beside(model, &clearances, walls.as_ref());
        let built = sizes(&start);
        let profiles = Profiles::new(&built).expect("every rule has a group");
        // A spot on a surface that takes no tip gets no support and is not listed.
        // Each with the place that says whether it is held already.
        let mut untried: Vec<(Vec3, Candidate)> = found
            .iter()
            .filter(|candidate| placed.may_tip(candidate.at))
            .map(|&candidate| (candidate.at, candidate))
            .collect();
        let (mut tips, mut lost) = (0, Vec::<(Candidate, NoStand)>::new());
        let radius_mm = HELD_WITHIN * rule.group.spacing_mm;
        // A surface with fins is gone over once more by its cells, since the spots are too far
        // apart to fill what the walls leave.
        let mut cells_left = rule.group.shape == Shape::Fin;
        // Each round tries the spots no tip and no other spot of the round holds, until none is
        // left that was only kept out by a spot that then failed.
        loop {
            task.check()?;
            if untried.is_empty() {
                if !std::mem::take(&mut cells_left) {
                    break;
                }
                let mut given_up = Buckets::new(cell_mm);
                for &(candidate, _) in &lost {
                    let at = candidate.at;
                    given_up.insert(at.truncate(), (at, radius_mm));
                }
                let sheets = &finds.sheets[index];
                untried = bare_cells(sheets, &standing, &given_up, &placed);
                continue;
            }
            // What a round has taken holds its ball before anything of it has grown.
            let mut taken = Buckets::new(cell_mm);
            let (mut wanted, mut kept_out) = (Vec::new(), Vec::new());
            for (at, candidate) in untried {
                let asked = Candidate { at, ..candidate };
                if standing.holds(&asked, &finds.islands) {
                    continue;
                }
                if candidate.island.is_none() && within(&taken, at) {
                    kept_out.push((at, candidate));
                } else {
                    taken.insert(at.truncate(), (at, radius_mm));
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

            let maker = Maker::Rule {
                pass,
                rule: rule.number,
            };
            tips += take_in(
                &mut start,
                &mut standing,
                (&grown, maker),
                &finds.islands,
                model,
                &placed,
            );
            lost.extend(
                grown
                    .failed
                    .iter()
                    .map(|&(point, why)| (wanted[point], why)),
            );
        }
        failed.push((radius_mm, lost));
        start.rules.push(RuleResult {
            rule: rule.number,
            tips,
            unreached: Vec::new(),
            fins: 0,
            fin_layer_mm2: 0.0,
        });
        done += found.len();
        task.set_progress(FOUND + RULED * done as f32 / candidates.max(1) as f32);
    }

    // A later rule may thin the walls of an earlier one, so they are counted at the end.
    for result in &mut start.rules {
        let maker = Maker::Rule {
            pass,
            rule: result.rule,
        };
        let own = start.fins.iter().filter(|fin| fin.maker == maker);
        result.fins = own.clone().count() as u32;
        result.fin_layer_mm2 = layer_mm2(own);
    }
    let placed = beside(model, &clearances, walls.as_ref());
    // The model without its fins, to ask whether they are what leaves a place out.
    let open = Clearances::default();
    let unfinned = Placed::new(model, &open);
    let built = sizes(&start);
    let profiles = Profiles::new(&built).expect("every rule has a group");
    let mut blocked: Vec<Reserved> = Vec::new();
    let mut spoken_for = Buckets::new(cell_mm);
    for (index, (result, (radius_mm, failed))) in start.rules.iter_mut().zip(failed).enumerate() {
        task.check()?;
        result.tips += reserved_tips[index];
        // A spot tried in place of a listed one is within that one's ball and is not listed too.
        let mut listed = Buckets::new(cell_mm);
        for (candidate, why) in failed {
            let at = candidate.at;
            let told = candidate.island.is_none() && within(&listed, at);
            if told || standing.holds(&candidate, &finds.islands) {
                continue;
            }
            listed.insert(at.truncate(), (at, radius_mm));
            if walls.is_some() && !within(&spoken_for, at) {
                let point = SupportPoint {
                    contact: at,
                    group: numbers[index][1],
                };
                let alone = grow(&[point], &start.trees, &unfinned, profiles, task)?;
                if alone.failed.is_empty() {
                    spoken_for.insert(at.truncate(), (at, radius_mm));
                    blocked.push(Reserved { at, rule: index });
                }
            }
            result.unreached.push(Unreached {
                spot: tip_spot(model, &placed, at),
                why,
            });
        }
    }
    start.drop_unused();
    Ok((start, blocked))
}

/// Adds to `set` the trees of `grown` with a tip of `maker` for each point that stands, in the
/// points' order, and to `standing` what they hold. Each tip says whether it holds one of
/// `islands`. Answers how many tips that is.
fn take_in(
    set: &mut SupportSet,
    standing: &mut Standing,
    (grown, maker): (&Grown, Maker),
    islands: &[Island],
    model: &ModelParts,
    placed: &Placed<'_>,
) -> u32 {
    let mut stood: Vec<(usize, Vec3, u16)> = grown
        .trees
        .iter()
        .flat_map(|tree| {
            tree.nodes()
                .iter()
                .enumerate()
                .filter_map(|(node, at)| Some((at.point?, at.position, tree.head_group(node))))
        })
        .collect();
    stood.sort_unstable_by_key(|(point, ..)| *point);
    let mut named = vec![0; stood.last().map_or(0, |&(point, ..)| point + 1)];
    let tips = stood.len() as u32;
    for (point, contact, head) in stood {
        named[point] = set.tips.len();
        set.tips.push(Tip {
            spot: tip_spot(model, placed, contact),
            maker,
            island: islands.iter().any(|island| island.held_by(contact)),
        });
        standing.add(contact, set.groups[usize::from(head)].spacing_mm);
    }
    set.trees
        .extend(grown.trees.iter().map(|tree| renamed(tree, &named)));
    tips
}

/// The places of the surface in the cells of `sheets` that nothing of `standing` holds and that
/// are in none of the balls `given_up`, from the lowest up, each with the middle of its cell.
fn bare_cells(
    sheets: &[Sheet],
    standing: &Standing,
    given_up: &Buckets<(Vec3, f32)>,
    placed: &Placed<'_>,
) -> Vec<(Vec3, Candidate)> {
    let mut cells: Vec<(Vec3, Candidate)> = sheets
        .iter()
        .flat_map(Sheet::cells)
        .filter(|&cell| !within(&standing.balls, cell) && !within(given_up, cell))
        .filter_map(|cell| {
            // A cell has the height of its lowest place, so its middle may lie above that.
            let under = cell - Vec3::Z * SHEET_CELL_MM;
            let at = placed
                .raycast_within(under, Vec3::Z, 3.0 * SHEET_CELL_MM)?
                .point;
            let candidate = Candidate {
                at,
                area_mm2: 0.0,
                island: None,
            };
            placed.may_tip(at).then_some((cell, candidate))
        })
        .collect();
    cells.sort_by(|a, b| a.0.z.total_cmp(&b.0.z));
    cells
}

/// The model, with `walls` beside it when there are any; `clearances` must be of the same walls.
fn beside<'a>(
    model: &'a ModelParts,
    clearances: &'a Clearances,
    walls: Option<&'a Obstacle>,
) -> Placed<'a> {
    let placed = Placed::new(model, clearances);
    match walls {
        Some(walls) => placed.beside(walls),
        None => placed,
    }
}

/// Adds to `set` the fins under `sheets`, built to its group numbered `number`. A line gets none
/// when each of its points is held by `standing` or takes no tip.
fn lay_fins(
    set: &mut SupportSet,
    sheets: &[Sheet],
    (number, maker): (u16, Maker),
    standing: &Standing,
    model: &ModelParts,
    placed: &Placed<'_>,
    task: &TaskContext,
) -> Result<(), Cancelled> {
    vulcan_prof::scope!(SUPPORT, "lay");
    let group = set.groups[usize::from(number)].clone();
    let mut busy = fins::busy(set);
    for line in fins::lay(sheets, group.spacing_mm, task)? {
        task.check()?;
        let wanted = |&at: &Vec3| placed.may_tip(at) && !within(&standing.balls, at);
        if !line.points.iter().any(wanted) {
            continue;
        }
        let (Some(&first), Some(&last)) = (line.points.first(), line.points.last()) else {
            continue;
        };
        let ends = [first, last].map(|end| tip_spot(model, placed, end));
        let built_to = (number, &group);
        if let Some(fin) = fins::build(
            &line.points,
            ends,
            maker,
            built_to,
            SHORTEST_PIECE_MM,
            &busy,
            placed,
        ) {
            busy.walls.extend(fins::footprint(&fin));
            set.fins.push(fin);
        }
    }
    Ok(())
}

/// The lit area of the walls of `fins` at the height of the plate, mm2: each length of wall times
/// its thickness there, where it is widest. A raft and the strips that take its place are wider
/// and are not counted.
fn layer_mm2<'a>(fins: impl Iterator<Item = &'a Fin>) -> f32 {
    fins.flat_map(|fin| &fin.pieces)
        .map(|piece| {
            let long: f32 = piece
                .stations
                .windows(2)
                .map(|pair| pair[0].top.truncate().distance(pair[1].top.truncate()))
                .sum();
            long * piece.foot_mm
        })
        .fold(0.0, |sum, area| sum + area)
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
