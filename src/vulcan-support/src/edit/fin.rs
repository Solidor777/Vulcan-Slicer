// SPDX-License-Identifier: AGPL-3.0-only
//! Changes by hand to the fins of a body: one added, moved or removed, and a type set.
//!
//! A fin is named by the places of its two ends, so that an edit finds it again after the fins
//! were made anew, as a tip is found by its place.

use glam::{DAffine3, Vec3};
use vulcan_geom::Spot;
use vulcan_geom::anchor::REACH_MM;

use super::{Refused, apart_mm, contact_of, group_of, names};
use crate::fins::{Busy, Fin, SHORTEST_DRAWN_MM, build, busy, settle_feet, straight};
use crate::groups::{Group, SupportType};
use crate::placed::{ModelParts, Placed};
use crate::set::{Maker, SupportSet};

/// Whether the fin with the ends `ends` runs in a ring: its line ends where it begins.
pub fn is_ring(ends: [Spot; 2]) -> bool {
    ends[0].at == ends[1].at
}

/// `ends` both ways round: a fin is the same from either end.
fn either_way(ends: [Spot; 2]) -> [[Spot; 2]; 2] {
    [ends, [ends[1], ends[0]]]
}

/// How far on the plate each end of a fin at `held` is from the one of `ends` it is paired with,
/// mm, for each way of pairing them whose numbers and facings agree.
fn apart(held: [Spot; 2], ends: [Spot; 2], frame: &DAffine3) -> impl Iterator<Item = [f64; 2]> {
    either_way(ends).into_iter().filter_map(move |ends| {
        Some([
            apart_mm(held[0], ends[0], frame)?,
            apart_mm(held[1], ends[1], frame)?,
        ])
    })
}

/// The fin whose two ends are within 0.5 mm of `ends`, in either order, as
/// [`find_tip`](super::find_tip) reads a place, and how far off the farther one is, mm. `frame`
/// takes imported coordinates to millimetres on the plate.
pub fn find_fin(set: &SupportSet, ends: [Spot; 2], frame: &DAffine3) -> Option<(usize, f64)> {
    set.fins
        .iter()
        .enumerate()
        .filter_map(|(index, fin)| {
            let off_mm = apart(fin.ends, ends, frame)
                .map(|[one, two]| one.max(two))
                .min_by(f64::total_cmp)?;
            Some((index, off_mm))
        })
        .filter(|(_, off_mm)| *off_mm <= REACH_MM)
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The fin that an edit kept in a list changes, and how far off `ends` its farther end is, mm.
///
/// It is the one [`find_fin`] gives. The rules lay their fins anew on each run, so where there is
/// none it is the fin a rule made whose two ends are nearest to `ends` in sum, each no further
/// than half the spacing of the fin's group. `chosen` holds the ends that earlier edits of the list
/// chose for a fin, by adding or moving it. A fin at one of those, or made by hand, is never taken
/// so, and `ends` that name one of them are looked for only where they are.
pub fn follow_fin(
    set: &SupportSet,
    ends: [Spot; 2],
    chosen: &[[Spot; 2]],
    frame: &DAffine3,
) -> Option<(usize, f64)> {
    let is_chosen = |ends: [Spot; 2]| {
        chosen.iter().any(|&held| {
            either_way(ends)
                .iter()
                .any(|ends| names(ends[0], held[0], frame) && names(ends[1], held[1], frame))
        })
    };
    find_fin(set, ends, frame).or_else(|| {
        if is_chosen(ends) {
            return None;
        }
        set.fins
            .iter()
            .enumerate()
            .filter(|(_, fin)| matches!(fin.maker, Maker::Rule { .. }) && !is_chosen(fin.ends))
            .flat_map(|(index, fin)| {
                let reach_mm = f64::from(set.groups[usize::from(fin.group)].spacing_mm) / 2.0;
                apart(fin.ends, ends, frame)
                    .filter(move |&[one, two]| one.max(two) <= reach_mm)
                    .map(move |[one, two]| (index, one + two, one.max(two)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _, off_mm)| (index, off_mm))
    })
}

/// The line of a fin drawn between `ends`, and how far short of the second place it stops, mm.
fn drawn(
    ends: [Spot; 2],
    model: &ModelParts,
    placed: &Placed<'_>,
) -> Result<(Vec<Vec3>, f32), Refused> {
    let first = contact_of(model, placed, ends[0])?;
    let second = contact_of(model, placed, ends[1])?;
    if first.truncate().distance(second.truncate()) < SHORTEST_DRAWN_MM {
        return Err(Refused::TooShort);
    }
    let line = straight([first, second], placed);
    let reached = line.last().copied().unwrap_or(first);
    Ok((line, reached.truncate().distance(second.truncate())))
}

/// Adds the fin from the first of `ends` to the second, built to `group`, and answers its index.
pub fn add_fin(
    set: &mut SupportSet,
    ends: [Spot; 2],
    group: Group,
    maker: Maker,
    model: &ModelParts,
    placed: &Placed<'_>,
) -> Result<usize, Refused> {
    let (line, short_mm) = drawn(ends, model, placed)?;
    // The number the group has once it is in the set, which a refused fin does not put it in.
    let number = set.groups.iter().position(|each| *each == group);
    let number = number.unwrap_or(set.groups.len()) as u16;
    let mut fin = build(
        &line,
        ends,
        maker,
        (number, &group),
        SHORTEST_DRAWN_MM,
        &busy(set),
        placed,
    )
    .ok_or(Refused::NoRoom)?;
    fin.missing_mm += short_mm;
    group_of(set, group);
    set.fins.push(fin);
    settle_feet(&mut set.fins, &set.groups);
    Ok(set.fins.len() - 1)
}

/// Draws fin `fin` anew from the first of `to` to the second. A fin that runs in a ring is
/// refused.
pub fn move_fin(
    set: &mut SupportSet,
    fin: usize,
    to: [Spot; 2],
    model: &ModelParts,
    placed: &Placed<'_>,
) -> Result<(), Refused> {
    if is_ring(set.fins[fin].ends) {
        return Err(Refused::Ring);
    }
    let (line, short_mm) = drawn(to, model, placed)?;
    let mut others = set.clone();
    let old = others.fins.remove(fin);
    let mut built = build(
        &line,
        to,
        old.maker,
        (old.group, &set.groups[usize::from(old.group)]),
        SHORTEST_DRAWN_MM,
        &busy(&others),
        placed,
    )
    .ok_or(Refused::NoRoom)?;
    built.missing_mm += short_mm;
    set.fins[fin] = built;
    settle_feet(&mut set.fins, &set.groups);
    Ok(())
}

/// Removes `fins`.
pub fn remove_fins(set: &mut SupportSet, fins: &[usize]) {
    let mut index = 0;
    set.fins.retain(|_| {
        index += 1;
        !fins.contains(&(index - 1))
    });
    set.drop_unused();
    settle_feet(&mut set.fins, &set.groups);
}

/// `fin` built again on its own line to the sizes of the group numbered `group.0`: the line through
/// its stations, which spans its openings. It keeps at least the length it lacked, since what lay
/// beyond the ends of that line has no wall still. `None` when no part of it can stand.
fn again(fin: &Fin, group: (u16, &Group), busy: &Busy, placed: &Placed<'_>) -> Option<Fin> {
    let line: Vec<Vec3> = fin
        .pieces
        .iter()
        .flat_map(|piece| &piece.stations)
        .map(|station| {
            let [left, right] = station.sides.map(|side| side.z);
            station.top.truncate().extend((left + right) / 2.0)
        })
        .collect();
    let mut built = build(
        &line,
        fin.ends,
        fin.maker,
        group,
        SHORTEST_DRAWN_MM,
        busy,
        placed,
    )?;
    built.missing_mm = built.missing_mm.max(fin.missing_mm);
    Some(built)
}

/// Builds `fins` to `size`, each on its own line. A fin drawn by hand has no rows of a rule to
/// keep its tines as near as, so its group is spaced at least as far as its tines. Answers the fins left as they were, each with
/// why.
pub fn set_fin_type(
    set: &mut SupportSet,
    fins: &[usize],
    size: &SupportType,
    placed: &Placed<'_>,
) -> Vec<(usize, Refused)> {
    let mut refused = Vec::new();
    for index in 0..set.fins.len() {
        if !fins.contains(&index) {
            continue;
        }
        let mut others = set.clone();
        let old = others.fins.remove(index);
        let mut group = Group {
            size: size.clone(),
            ..set.groups[usize::from(old.group)].clone()
        };
        if matches!(old.maker, Maker::Hand { .. }) {
            group.spacing_mm = group.spacing_mm.max(size.tine_distance_mm);
        }
        let number = set.groups.iter().position(|each| *each == group);
        let number = number.unwrap_or(set.groups.len()) as u16;
        match again(&old, (number, &group), &busy(&others), placed) {
            Some(built) => {
                group_of(set, group);
                set.fins[index] = built;
            }
            None => refused.push((index, Refused::NoRoom)),
        }
    }
    set.drop_unused();
    settle_feet(&mut set.fins, &set.groups);
    refused
}

#[cfg(test)]
mod tests;
