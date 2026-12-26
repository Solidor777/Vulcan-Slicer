// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The rings a cut's segments close into, and filling them.

use std::collections::BTreeMap;

use glam::DVec2;
use manifold_csg::triangulate_polygons;

use crate::ShapeError;

/// Lets the triangulator choose its tolerance from the size of the rings.
const OWN_TOLERANCE: f64 = -1.0;

/// The rings of `segments`, pairs of indices into `flat`, filled with triangles whose boundary
/// runs as the segments do. A ring that winds against the largest is a hole.
///
/// The filling is the triangulator of the Manifold library (Apache-2.0,
/// <https://github.com/elalish/manifold>), chosen because it takes outlines with holes and
/// islands all at once and uses every point of them.
pub(super) fn fill(segments: &[(u32, u32)], flat: &[DVec2]) -> Result<Vec<[u32; 3]>, ShapeError> {
    let rings = closed_rings(segments)?;
    if rings.is_empty() {
        return Ok(Vec::new());
    }
    // The triangulator takes the outside counter-clockwise. Which way it runs comes from the
    // mesh, so it is read off the largest ring, and mirroring the points turns all of them.
    let area = |ring: &[u32]| -> f64 {
        (0..ring.len())
            .map(|at| {
                let next = ring[(at + 1) % ring.len()];
                flat[ring[at] as usize].perp_dot(flat[next as usize])
            })
            .sum()
    };
    let largest = rings
        .iter()
        .map(|ring| area(ring))
        .max_by(|a, b| a.abs().total_cmp(&b.abs()));
    let mirror = if largest.is_some_and(|area| area < 0.0) {
        -1.0
    } else {
        1.0
    };
    let polygons: Vec<Vec<[f64; 2]>> = rings
        .iter()
        .map(|ring| {
            ring.iter()
                .map(|&point| {
                    let at = flat[point as usize];
                    [at.x, mirror * at.y]
                })
                .collect()
        })
        .collect();
    let points: Vec<u32> = rings.concat();
    let triangles = triangulate_polygons(&polygons, OWN_TOLERANCE).ok_or(ShapeError::NotClosed)?;
    Ok(triangles
        .iter()
        .map(|corners| corners.map(|corner| points[corner as usize]))
        .collect())
}

/// The segments walked into closed rings, always in the same order. A chain that never comes back
/// to where it started is an opening that cannot be closed.
fn closed_rings(segments: &[(u32, u32)]) -> Result<Vec<Vec<u32>>, ShapeError> {
    let mut next: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (from, to) in segments {
        next.entry(*from).or_default().push(*to);
    }

    let mut rings = Vec::new();
    while let Some(&start) = next.keys().next() {
        let mut ring = vec![start];
        let mut at = start;
        loop {
            let ends = next.get_mut(&at).ok_or(ShapeError::NotClosed)?;
            let step = ends.pop().ok_or(ShapeError::NotClosed)?;
            if ends.is_empty() {
                next.remove(&at);
            }
            if step == start {
                break;
            }
            ring.push(step);
            at = step;
        }
        if ring.len() >= 3 {
            rings.push(ring);
        }
    }
    Ok(rings)
}
