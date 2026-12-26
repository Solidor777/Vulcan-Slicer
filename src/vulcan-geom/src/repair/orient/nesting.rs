// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Which closed shells lie inside which. Rays are cast with `parry3d`, which holds the walls in a
//! bounding volume hierarchy.

use std::collections::BTreeMap;

use glam::Vec3;
use parry3d::bounding_volume::{Aabb, BoundingVolume};
use parry3d::math::Vector;
use parry3d::query::{Ray, RayCast};
use parry3d::shape::TriMesh;
use vulcan_task::{Cancelled, TaskContext};

use super::super::PIECE;
use crate::Mesh;
use crate::surface::parry;

/// The shells one piece of the parallel loop takes.
const SHELLS: usize = 64;

/// The most held shells for which each face is first tried against their rays. A pass over the
/// faces then costs far less than a hierarchy over all of them, most of which no ray comes near.
const FEW_HELD: usize = 64;

/// For each shell, the smallest closed shell wholly around it, or `None`; an open shell
/// neither holds nor is held. `volume` is six times each shell's signed volume.
pub(super) fn holders(
    mesh: &Mesh,
    shell: &[u32],
    closed: &[bool],
    volume: &[f32],
    task: &TaskContext,
) -> Result<Vec<Option<u32>>, Cancelled> {
    let shells = closed.len();
    let bounds = shell_bounds(mesh, shell, closed);
    let (held, holding) = boxed(&bounds);
    if held.iter().all(|held| !held) {
        return Ok(vec![None; shells]);
    }
    // Past every shell, where a ray ends.
    let top = 1.0
        + bounds.iter().flatten().fold(f32::MIN, |top, (_, aabb, _)| {
            top.max(aabb.maxs.max_element())
        });
    let (walls, wall_shell) = walls(mesh, shell, &bounds, &held, &holding, top, task)?;
    // Fails without a wall, which is when no ray comes near one and nothing is held.
    let Ok(walls) = TriMesh::new(mesh.vertices.iter().copied().map(parry).collect(), walls) else {
        return Ok(vec![None; shells]);
    };
    let holder_of = |s: usize| {
        let (_, _, from) = bounds[s].filter(|_| held[s])?;
        let size = volume[s].abs();
        around(&walls, &wall_shell, s as u32, from, top)
            .into_iter()
            .filter(|&holder| volume[holder as usize].abs() > size)
            .min_by(|a, b| {
                volume[*a as usize]
                    .abs()
                    .total_cmp(&volume[*b as usize].abs())
            })
    };
    let all: Vec<usize> = (0..shells).collect();
    let parts = task.map_chunks(&all, SHELLS, |_, part| {
        part.iter().map(|&s| holder_of(s)).collect::<Vec<_>>()
    })?;
    Ok(parts.concat())
}

/// The faces a ray out of a held shell can cross, each with its shell's label: those of the
/// shells boxing another, and with few shells held only the ones a ray passes near.
fn walls(
    mesh: &Mesh,
    shell: &[u32],
    bounds: &[Option<(u32, Aabb, Vec3)>],
    held: &[bool],
    holding: &[bool],
    top: f32,
    task: &TaskContext,
) -> Result<(Vec<[u32; 3]>, Vec<u32>), Cancelled> {
    let rays: Option<Vec<Aabb>> =
        (held.iter().filter(|held| **held).count() <= FEW_HELD).then(|| {
            bounds
                .iter()
                .flatten()
                .filter(|(label, _, _)| held[*label as usize])
                .flat_map(|&(_, _, from)| (0..3).map(move |axis| reach(parry(from), axis, top)))
                .collect()
        });
    let parts = task.map_chunks(shell, PIECE, |at, part| {
        (at * PIECE..)
            .zip(part)
            .filter(|&(face, &label)| {
                holding[label as usize]
                    && rays.as_ref().is_none_or(|rays| {
                        let [a, b, c] = mesh.corners(face).map(parry);
                        let around = Aabb::new(a.min(b).min(c), a.max(b).max(c));
                        rays.iter().any(|ray| ray.intersects(&around))
                    })
            })
            .map(|(face, &label)| (mesh.faces[face], label))
            .collect::<Vec<_>>()
    })?;
    Ok(parts.into_iter().flatten().unzip())
}

/// The box of the ray from `from` along `axis` as far as `top`.
fn reach(from: Vector, axis: usize, top: f32) -> Aabb {
    let mut to = from;
    to[axis] = top;
    Aabb::new(from, to)
}

/// Each closed shell's label, bounds and a point inside its first face with an area, off
/// the centroid: from there axis rays run along a symmetric body's diagonals.
fn shell_bounds(mesh: &Mesh, shell: &[u32], closed: &[bool]) -> Vec<Option<(u32, Aabb, Vec3)>> {
    let mut boxes: Vec<Option<Aabb>> = vec![None; closed.len()];
    let mut seeds: Vec<Option<Vec3>> = vec![None; closed.len()];
    for (face, &label) in shell.iter().enumerate() {
        let label = label as usize;
        if !closed[label] {
            continue;
        }
        let [a, b, c] = mesh.corners(face);
        let mins = parry(a.min(b).min(c));
        let maxs = parry(a.max(b).max(c));
        let grown = boxes[label].map_or(Aabb::new(mins, maxs), |aabb| {
            Aabb::new(aabb.mins.min(mins), aabb.maxs.max(maxs))
        });
        boxes[label] = Some(grown);
        if seeds[label].is_none() && (b - a).cross(c - a) != Vec3::ZERO {
            seeds[label] = Some(a * 0.5 + b * 0.3 + c * 0.2);
        }
    }
    (0..closed.len())
        .map(|label| Some((label as u32, boxes[label]?, seeds[label]?)))
        .collect()
}

/// Which shells lie inside another's bounds, and which have another inside theirs: a sweep
/// along x keeping the shells whose span still reaches the one at hand.
fn boxed(bounds: &[Option<(u32, Aabb, Vec3)>]) -> (Vec<bool>, Vec<bool>) {
    let mut held = vec![false; bounds.len()];
    let mut holding = vec![false; bounds.len()];
    let mut order: Vec<(u32, Aabb)> = bounds
        .iter()
        .flatten()
        .map(|(label, aabb, _)| (*label, *aabb))
        .collect();
    order.sort_by(|a, b| a.1.mins.x.total_cmp(&b.1.mins.x));
    let inside = |inner: &Aabb, outer: &Aabb| {
        outer.mins.cmple(inner.mins).all() && outer.maxs.cmpge(inner.maxs).all()
    };
    let mut reaching: Vec<(u32, Aabb)> = Vec::new();
    for (label, aabb) in order {
        reaching.retain(|(_, other)| other.maxs.x >= aabb.mins.x);
        for (other, around) in &reaching {
            if inside(&aabb, around) {
                held[label as usize] = true;
                holding[*other as usize] = true;
            }
            // Equal on the lowest x, the one around may come later in the sweep.
            if inside(around, &aabb) {
                held[*other as usize] = true;
                holding[label as usize] = true;
            }
        }
        reaching.push((label, aabb));
    }
    (held, holding)
}

/// Shells other than `own` that `from` lies inside, by the parity of crossings along the
/// three axes up to `top`; two of three decide, so a ray grazing an edge cannot.
fn around(walls: &TriMesh, wall_shell: &[u32], own: u32, from: Vec3, top: f32) -> Vec<u32> {
    let mut odd: BTreeMap<u32, u8> = BTreeMap::new();
    for axis in 0..3 {
        let mut crossings: BTreeMap<u32, u32> = BTreeMap::new();
        let from = parry(from);
        let ray = Ray::new(from, Vector::AXES[axis]);
        for face in walls.bvh().intersect_aabb(&reach(from, axis, top)) {
            let label = wall_shell[face as usize];
            let crosses = label != own
                && walls
                    .triangle(face)
                    .cast_local_ray(&ray, f32::MAX, true)
                    .is_some();
            if crosses {
                *crossings.entry(label).or_default() += 1;
            }
        }
        for (label, count) in crossings {
            if count % 2 == 1 {
                *odd.entry(label).or_default() += 1;
            }
        }
    }
    odd.into_iter()
        .filter(|(_, axes)| *axes >= 2)
        .map(|(label, _)| label)
        .collect()
}
