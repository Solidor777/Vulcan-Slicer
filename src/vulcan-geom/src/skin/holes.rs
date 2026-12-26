// SPDX-License-Identifier: AGPL-3.0-only
//! Which faces of a model lie on the walls of holes.
//!
//! The model is cut level at even heights, and a ring that runs clockwise, against the outer
//! rings, is the wall of a hole. Chosen because it asks no more of a mesh than slicing does.

use std::collections::VecDeque;

use glam::{DVec3, Vec3};
use vulcan_task::{Cancelled, TaskContext};

use crate::outlines::{crossings, cut_rings, is_clockwise};
use crate::repair::topology::{edge_groups, edge_uses};
use crate::{FaceSet, Mesh};

/// How many heights the model is cut at.
const HEIGHTS: usize = 256;

/// How many faces are spread from between two looks at whether the task is cancelled.
const SPREAD_AT_ONCE: usize = 4096;

/// The faces on the walls of holes, the model standing as imported; `size` takes its coordinates
/// to sized ones, axis by axis.
///
/// Each face takes the kind of the rings that run over it, weighed by length. A face no height
/// crosses takes the kind of its neighbours, spread over edges in the order of the faces; what is
/// left is outside.
pub fn hole_faces(mesh: &Mesh, size: DVec3, task: &TaskContext) -> Result<FaceSet, Cancelled> {
    let corners: Vec<Vec3> = mesh
        .vertices
        .iter()
        .map(|corner| (corner.as_dvec3() * size).as_vec3())
        .collect();
    let (low, high) = corners
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), corner| {
            (low.min(corner.z), high.max(corner.z))
        });
    if low >= high {
        return Ok(FaceSet::default());
    }
    let step = (high - low) / HEIGHTS as f32;
    let heights: Vec<f32> = (0..HEIGHTS)
        .map(|at| low + (at as f32 + 0.5) * step)
        .collect();
    let (starts, crossing) = crossings(&corners, &mesh.faces, &heights, task)?;
    // For each height, the length of each side of a ring, negative on an outer ring.
    let votes = task.map_chunks(&heights, 1, |at, _| {
        let crossing = &crossing[starts[at]..starts[at + 1]];
        let loops = cut_rings(heights[at], &corners, &mesh.faces, crossing, Some);
        let mut votes = Vec::new();
        for (ring, sides) in loops.rings.iter().zip(&loops.sides) {
            let sign = if is_clockwise(ring) { 1.0 } else { -1.0 };
            for (at, side) in sides.iter().enumerate() {
                let along = ring[(at + 1) % ring.len()] - ring[at];
                votes.extend(side.map(|face| (face, sign * along.as_dvec2().length())));
            }
        }
        votes
    })?;
    let mut sums: Vec<Option<f64>> = vec![None; mesh.faces.len()];
    for part in votes {
        task.check()?;
        for (face, vote) in part {
            *sums[face as usize].get_or_insert(0.0) += vote;
        }
    }
    let mut holes: Vec<Option<bool>> = sums.iter().map(|sum| sum.map(|sum| sum > 0.0)).collect();
    if holes.contains(&None) {
        spread(mesh, &mut holes, task)?;
    }
    let held = (0..).zip(&holes).filter(|(_, hole)| **hole == Some(true));
    Ok(FaceSet::of(held.map(|(face, _)| face)))
}

/// Gives each face without a kind the kind of the first neighbour that reaches it.
fn spread(mesh: &Mesh, holes: &mut [Option<bool>], task: &TaskContext) -> Result<(), Cancelled> {
    let uses = edge_uses(mesh, task)?;
    let mut neighbours = vec![Vec::new(); mesh.faces.len()];
    for group in edge_groups(&uses) {
        for one in group {
            let others = group.iter().filter(|other| other.face != one.face);
            neighbours[one.face as usize].extend(others.map(|other| other.face));
        }
    }
    let mut open: VecDeque<usize> = (0..holes.len())
        .filter(|&face| holes[face].is_some())
        .collect();
    let mut done = 0;
    while let Some(face) = open.pop_front() {
        if done % SPREAD_AT_ONCE == 0 {
            task.check()?;
        }
        done += 1;
        for &next in &neighbours[face] {
            if holes[next as usize].is_none() {
                holes[next as usize] = holes[face];
                open.push_back(next as usize);
            }
        }
    }
    Ok(())
}
