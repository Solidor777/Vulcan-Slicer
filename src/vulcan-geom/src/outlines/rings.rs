// SPDX-License-Identifier: AGPL-3.0-only
//! Chaining the segments of one cut into closed rings.
//!
//! Source: PrusaSlicer's `make_loops`, translated. Segments are first followed through the mesh
//! corners and edges they share. What stays open is joined at shared corners and edges, then also
//! against its direction, and at last across gaps of up to PrusaSlicer's limit, again first in
//! its direction and then against it.

use std::collections::HashMap;

use glam::I64Vec2;

use super::lines::{Place, Segment};

/// The longest gap a straight line closes, in grid points: PrusaSlicer's 2 mm.
const MAX_GAP: f64 = 2e6;

/// The rings of one cut.
#[derive(Debug, Default)]
pub(super) struct Loops {
    /// Each ring's corners on the grid, the first not repeated.
    pub(super) rings: Vec<Vec<I64Vec2>>,
    /// The two ends of each line in `rings` that closes a gap.
    pub(super) gaps: Vec<[I64Vec2; 2]>,
}

/// A chain of segments that is not closed.
#[derive(Debug)]
struct Chain {
    start: Place,
    end: Place,
    points: Vec<I64Vec2>,
    /// The gaps closed inside this chain, reported only if it becomes a ring.
    gaps: Vec<[I64Vec2; 2]>,
    /// Whether it is part of another chain or a ring, or being extended.
    used: bool,
}

/// Chains `segments` into rings. Chains that no gap up to the limit closes are left out.
pub(super) fn make_loops(segments: &[Segment]) -> Loops {
    let mut loops = Loops::default();
    let mut chains = follow(segments, &mut loops);
    for against in [false, true] {
        join_shared(&mut chains, &mut loops, against);
    }
    for against in [false, true] {
        close_gaps(&mut chains, &mut loops, against);
    }
    loops
}

/// Follows each segment to the one that starts where it ends, giving the rings and the chains.
fn follow(segments: &[Segment], loops: &mut Loops) -> Vec<Chain> {
    let mut by_start: Vec<usize> = (0..segments.len()).collect();
    by_start.sort_by_key(|&at| segments[at].a_on);
    let mut used = vec![false; segments.len()];
    let mut chains = Vec::new();
    for seed in 0..segments.len() {
        if used[seed] {
            continue;
        }
        used[seed] = true;
        let first = segments[seed];
        let mut last = first;
        let mut points = vec![first.a];
        loop {
            let from = by_start.partition_point(|&at| segments[at].a_on < last.b_on);
            let next = by_start[from..]
                .iter()
                .take_while(|&&at| segments[at].a_on == last.b_on)
                .find(|&&at| !used[at]);
            let Some(&next) = next else { break };
            used[next] = true;
            last = segments[next];
            points.push(last.a);
        }
        if first.a_on == last.b_on {
            loops.rings.push(points);
        } else {
            points.push(last.b);
            chains.push(Chain {
                start: first.a_on,
                end: last.b_on,
                points,
                gaps: Vec::new(),
                used: false,
            });
        }
    }
    chains
}

/// The chains not yet used, the longest first, so that rings grow from long pieces.
fn longest_first(chains: &[Chain]) -> Vec<usize> {
    let mut open: Vec<(f64, usize)> = chains
        .iter()
        .enumerate()
        .filter(|(_, chain)| !chain.used)
        .map(|(at, chain)| (length(&chain.points), at))
        .collect();
    open.sort_by(|a, b| b.0.total_cmp(&a.0));
    open.into_iter().map(|(_, at)| at).collect()
}

fn length(points: &[I64Vec2]) -> f64 {
    points
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).as_dvec2().length())
        .sum()
}

/// Whether the ring runs clockwise, by the sign of its area.
fn is_clockwise(points: &[I64Vec2]) -> bool {
    let mut twice_area = 0.0;
    let mut from = points[points.len() - 1].as_dvec2();
    for to in points {
        let to = to.as_dvec2();
        twice_area += from.perp_dot(to);
        from = to;
    }
    twice_area < 0.0
}

/// Makes a ring of a chain that closed. A ring pieced together against the direction of its
/// parts has no known direction and is turned counter-clockwise, which makes it solid.
fn push_ring(chain: &mut Chain, loops: &mut Loops, pieced_against: bool) {
    let mut points = std::mem::take(&mut chain.points);
    if points.len() < 3 {
        return;
    }
    if pieced_against && is_clockwise(&points) {
        points.reverse();
    }
    loops.rings.push(points);
    loops.gaps.append(&mut chain.gaps);
}

/// Joins chains that end and start on the same corner or edge. With `against`, a chain may also
/// be joined back to front.
fn join_shared(chains: &mut [Chain], loops: &mut Loops, against: bool) {
    let place = |chain: &Chain, at_start: bool| if at_start { chain.start } else { chain.end };
    let order = longest_first(chains);
    let mut joints: HashMap<Place, Vec<(usize, bool)>> = HashMap::new();
    for (at, chain) in chains.iter().enumerate().filter(|(_, chain)| !chain.used) {
        joints.entry(chain.start).or_default().push((at, true));
        if against {
            joints.entry(chain.end).or_default().push((at, false));
        }
    }
    for at in order {
        if chains[at].used {
            continue;
        }
        chains[at].used = true;
        loop {
            let end = chains[at].end;
            // An entry is stale once its chain has grown past the place.
            let next = joints.get(&end).and_then(|list| {
                list.iter().copied().find(|&(other, at_start)| {
                    !chains[other].used && place(&chains[other], at_start) == end
                })
            });
            let Some((next, at_start)) = next else {
                chains[at].used = false;
                break;
            };
            chains[next].used = true;
            let mut points = std::mem::take(&mut chains[next].points);
            let new_end = place(&chains[next], !at_start);
            if !at_start {
                points.reverse();
            }
            let chain = &mut chains[at];
            chain.points.extend_from_slice(&points[1..]);
            chain.end = new_end;
            if against {
                joints.entry(new_end).or_default().push((at, false));
            }
            if chain.start == chain.end {
                chain.points.pop();
                push_ring(chain, loops, against);
                break;
            }
        }
    }
}

/// Closes chains, and joins them to the nearest end of another, across gaps below the limit.
/// With `against`, a chain may also be joined back to front.
fn close_gaps(chains: &mut [Chain], loops: &mut Loops, against: bool) {
    let order = longest_first(chains);
    for &at in &order {
        if chains[at].used {
            continue;
        }
        chains[at].used = true;
        let mut pieces = 1;
        loop {
            let (first, last) = (
                chains[at].points[0],
                chains[at].points[chains[at].points.len() - 1],
            );
            let next = nearest(chains, &order, last, against);
            let closing = (last - first).as_dvec2().length_squared();
            let mut closed = closing < MAX_GAP * MAX_GAP;
            // A chain shorter than the gap would close on itself instead of going on to a
            // farther piece.
            if closed && next.is_some_and(|(distance, ..)| closing < distance) {
                closed = closing.sqrt() < 0.3 * length(&chains[at].points);
            }
            if closed {
                let chain = &mut chains[at];
                if first == last {
                    chain.points.pop();
                } else {
                    chain.gaps.push([last, first]);
                }
                push_ring(chain, loops, against && pieces > 1);
                break;
            }
            let Some((_, next, at_start)) = next else {
                chains[at].used = false;
                break;
            };
            chains[next].used = true;
            let mut points = std::mem::take(&mut chains[next].points);
            let mut gaps = std::mem::take(&mut chains[next].gaps);
            if !at_start {
                points.reverse();
            }
            let chain = &mut chains[at];
            let shared = usize::from(points[0] == last);
            if shared == 0 {
                chain.gaps.push([last, points[0]]);
            }
            chain.points.extend_from_slice(&points[shared..]);
            chain.gaps.append(&mut gaps);
            pieces += 1;
        }
    }
}

/// The nearest start, or with `against` also end, of an unused chain within the limit of `from`:
/// its squared distance, the chain, and whether it is the start. The unused chains are few, so
/// all are looked at.
fn nearest(
    chains: &[Chain],
    order: &[usize],
    from: I64Vec2,
    against: bool,
) -> Option<(f64, usize, bool)> {
    order
        .iter()
        .filter(|&&at| !chains[at].used)
        .flat_map(|&at| {
            let points = &chains[at].points;
            let start = (points[0], at, true);
            let end = against.then(|| (points[points.len() - 1], at, false));
            std::iter::once(start).chain(end)
        })
        .map(|(point, at, at_start)| ((point - from).as_dvec2().length_squared(), at, at_start))
        .filter(|&(distance, ..)| distance < MAX_GAP * MAX_GAP)
        .min_by(|a, b| a.0.total_cmp(&b.0))
}
