// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The braces between neighbouring trunks.

use glam::{Vec2, Vec3};
use vulcan_task::{Cancelled, TaskContext};

use crate::buckets::Buckets;
use crate::clear::{Beam, clear};
use crate::mesher::{trunk_axis_at, trunk_radius_at_mm};
use crate::placed::Placed;
use crate::profile::{BRACE_DIAMETER_MM, BRACE_RISE_MM, BRACE_SPAN_MM, Profiles, SupportProfile};
use crate::set::{Braces, SupportSet};
use crate::tree::SupportTree;

/// Two feet closer together than this stand in the same place. Well under one pixel of any panel.
pub(crate) const SAME_PLACE_MM: f32 = 1e-4;

/// How many pairs of trunks one worker ties between two looks at whether the task is cancelled.
const PAIRS_AT_ONCE: usize = 16;

/// One brace: the two points it runs between and its radius in mm.
pub(crate) type Brace = (Vec3, Vec3, f32);

/// Every brace of `set`: between neighbouring tall trunks as the base asks, then between the
/// trunks of each pair braced by hand that is not tied already. A strut the model stands in the
/// way of is left out.
pub(crate) fn braces(
    set: &SupportSet,
    placed: &Placed<'_>,
    profiles: Profiles<'_>,
    task: &TaskContext,
) -> Result<Vec<Brace>, Cancelled> {
    let trees = &set.trees;
    // Each pair with the height above the trunks' feet its bracing starts at.
    let mut pairs: Vec<(usize, usize, f32, bool)> = Vec::new();
    if let Braces::Zigzag { from_mm } | Braces::Cross { from_mm } = set.base.braces {
        let tied = neighbours(trees, profiles, task)?;
        pairs.extend(tied.into_iter().map(|(one, two)| (one, two, from_mm)).map(
            |(one, two, from_mm)| {
                let cross = matches!(set.base.braces, Braces::Cross { .. });
                (one, two, from_mm, cross)
            },
        ));
    }
    for hand in &set.braces {
        task.check()?;
        let (Some(one), Some(two)) = (set.tree_of(hand.first), set.tree_of(hand.second)) else {
            continue;
        };
        let (one, two) = (one.min(two), one.max(two));
        if one == two || pairs.iter().any(|pair| (pair.0, pair.1) == (one, two)) {
            continue;
        }
        let (from_mm, cross) = hand_pattern(set.base.braces);
        pairs.push((one, two, from_mm, cross));
    }
    let chunks = task.map_chunks(&pairs, PAIRS_AT_ONCE, |_, pairs| {
        pairs
            .iter()
            .flat_map(|&(one, two, from_mm, cross)| {
                let (one, two) = (&trees[one], &trees[two]);
                let mut struts = tie(one, two, profiles, from_mm, cross);
                struts.retain(|strut| strut_clear(placed, [one, two], profiles, strut));
                struts
            })
            .collect::<Vec<_>>()
    })?;
    Ok(chunks.concat())
}

/// The height a hand's brace starts above the feet, mm, and whether its struts cross.
pub(crate) fn hand_pattern(braces: Braces) -> (f32, bool) {
    // Without automatic bracing there is no height to start at: a zigzag from the feet.
    match braces {
        Braces::None => (0.0, false),
        Braces::Zigzag { from_mm } => (from_mm, false),
        Braces::Cross { from_mm } => (from_mm, true),
    }
}

/// Whether a brace between two trunks keeps from the model the larger of their distances.
pub(crate) fn strut_clear(
    placed: &Placed<'_>,
    trunks: [&SupportTree; 2],
    profiles: Profiles<'_>,
    &(from, to, radius_mm): &Brace,
) -> bool {
    let [one, two] = trunks.map(|trunk| profiles.of(trunk.group()).size.distance_mm);
    let beam = Beam {
        from,
        to,
        from_radius_mm: radius_mm,
        to_radius_mm: radius_mm,
    }
    .with_clearance(one.max(two));
    clear(placed, &beam)
}

/// Where a trunk ends at the top, which is as high as a brace reaches: at its root, or under the
/// head of a column that holds its one tip on the trunk itself.
fn top_z(tree: &SupportTree, profile: &SupportProfile) -> f32 {
    let root = tree.root();
    if root.is_leaf() {
        root.position.z - profile.size.head_mm
    } else {
        root.position.z
    }
}

/// Whether `tree` stands tall enough to carry one level of the bracing of `profile`, which is
/// its own group's.
pub(crate) fn braceable(tree: &SupportTree, profile: &SupportProfile) -> bool {
    let (Braces::Zigzag { from_mm } | Braces::Cross { from_mm }) = profile.braces else {
        return false;
    };
    // A trunk leant onto another support is tied to it already.
    !tree.landing().on_support
        && top_z(tree, profile) - profile.bottom_z(&tree.landing()) >= from_mm + BRACE_RISE_MM
}

/// The pairs of trunks worth tying: the Gabriel graph (Gabriel and Sokal, "A new statistical
/// approach to geographic variation analysis", 1969) of the trunks tall enough to brace, cut at
/// the longest span. It is planar and keeps nearest neighbours.
fn neighbours(
    trees: &[SupportTree],
    profiles: Profiles<'_>,
    task: &TaskContext,
) -> Result<Vec<(usize, usize)>, Cancelled> {
    let at = |index: usize| trees[index].root().position.truncate();
    let tall: Vec<usize> = (0..trees.len())
        .filter(|&index| braceable(&trees[index], profiles.of(trees[index].group())))
        .collect();
    let mut buckets = Buckets::new(BRACE_SPAN_MM);
    for &index in &tall {
        buckets.insert(at(index), index);
    }

    // Nothing stands inside the circle a pair spans: within half the pair's span of its middle.
    let gabriel = |one: usize, two: usize| {
        let (here, there) = (at(one), at(two));
        let (middle, half) = (
            (here + there) / 2.0,
            Vec2::splat((there - here).length() / 2.0),
        );
        (there - here).length() <= BRACE_SPAN_MM
            && !buckets.within(middle - half, middle + half).any(|&other| {
                let point = at(other);
                (point - here).dot(point - there) < -SAME_PLACE_MM
            })
    };
    let chunks = task.map_chunks(&tall, PAIRS_AT_ONCE, |_, ones| {
        let span = Vec2::splat(BRACE_SPAN_MM);
        ones.iter()
            .flat_map(|&one| {
                buckets
                    .within(at(one) - span, at(one) + span)
                    .filter(move |&&two| two > one && gabriel(one, two))
                    .map(move |&two| (one, two))
            })
            .collect::<Vec<_>>()
    })?;
    let mut pairs = chunks.concat();
    pairs.sort_unstable();
    Ok(pairs)
}

/// The braces between one pair of trunks, from `from_mm` above the higher of their lower ends,
/// one level every rise, each leaning the other way from the one below; never wider than either
/// trunk where it meets it.
pub(crate) fn tie(
    one: &SupportTree,
    two: &SupportTree,
    profiles: Profiles<'_>,
    from_mm: f32,
    cross: bool,
) -> Vec<Brace> {
    let own = |tree: &SupportTree| profiles.of(tree.group());
    let width = |tree: &SupportTree, z: f32| {
        trunk_radius_at_mm(tree, own(tree), z).min(BRACE_DIAMETER_MM / 2.0)
    };
    let (here, there) = (one.root().position, two.root().position);
    if here.truncate().distance(there.truncate()) < SAME_PLACE_MM {
        return Vec::new();
    }

    // A brace ties the two trunks, so it can only go where both of them are: above what
    // each stands on and below the joint each one's branches or head leave from.
    let floor = own(one)
        .bottom_z(&one.landing())
        .max(own(two).bottom_z(&two.landing()))
        + from_mm;
    let ceiling = top_z(one, own(one)).min(top_z(two, own(two)));
    // Rounding must not lose a level that fits to the last micrometre.
    let levels = ((ceiling - floor + SAME_PLACE_MM) / BRACE_RISE_MM)
        .floor()
        .max(0.0) as u32;

    // A brace runs from the foot of one trunk's level to the head of the other's, each end on
    // its trunk's own axis at that height: a trunk may lean.
    let on = |tree: &SupportTree, z: f32| trunk_axis_at(tree, own(tree), z);
    let mut struts = Vec::new();
    for level in 0..levels {
        let z = floor + level as f32 * BRACE_RISE_MM;
        let up = z + BRACE_RISE_MM;
        let (a, b) = if level % 2 == 1 {
            (two, one)
        } else {
            (one, two)
        };
        struts.push((on(a, z), on(b, up), width(a, z).min(width(b, up))));
        if cross {
            struts.push((on(b, z), on(a, up), width(b, z).min(width(a, up))));
        }
    }
    struts
}
