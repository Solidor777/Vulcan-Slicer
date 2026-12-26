// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Joining the corners of a triangle soup that are exactly equal.

use glam::Vec3;
use vulcan_task::{Cancelled, TaskContext};

use crate::Mesh;

#[cfg(test)]
mod tests;

vulcan_prof::group!(GEOM, "geom");

/// The buckets the corners are divided into, by position key, so that each sorts as one piece.
const BUCKETS: usize = 256;

/// The corners or triangles one piece of a loop takes.
const PIECE: usize = 65_536;

/// A mesh with shared corners, and what was left out of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Joined {
    /// The triangles of the soup, in their order, on corners numbered by first use.
    pub mesh: Mesh,
    /// The triangles left out because two of their corners are equal.
    pub left_out: usize,
}

/// A corner's position key and its index.
type Keyed = ([u32; 3], u32);

/// A point's exact position as bits, `-0.0` read as `0.0`: the key two vertices on the same
/// point share, whichever sign of zero a cut gave each.
fn point_key(point: Vec3) -> [u32; 3] {
    point
        .to_array()
        .map(|coordinate| (coordinate + 0.0).to_bits())
}

/// The bucket of a key, by multiplicative hashing (Knuth, The Art of Computer Programming, vol. 3,
/// section 6.4).
fn bucket([x, y, z]: [u32; 3]) -> usize {
    let mixed = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    let mixed = (mixed ^ z).wrapping_mul(0xC2B2_AE3D);
    (mixed >> 24) as usize
}

/// For every vertex, the lowest index on the same point.
fn first_copies(vertices: &[Vec3], context: &TaskContext) -> Result<Vec<u32>, Cancelled> {
    let keys = context.map_chunks(vertices, PIECE, |_, part| {
        part.iter()
            .map(|&vertex| point_key(vertex))
            .collect::<Vec<_>>()
    })?;
    // Sorted with the key beside the index rather than looked up through it, which keeps the sort
    // from walking cache misses.
    let mut buckets: Vec<Vec<Keyed>> = vec![Vec::new(); BUCKETS];
    let mut at = 0u32;
    for part in keys {
        context.check()?;
        for key in part {
            buckets[bucket(key)].push((key, at));
            at += 1;
        }
    }
    context.for_chunks_mut(&mut buckets, 1, |_, one| one[0].sort_unstable())?;

    let mut first = vec![0u32; vertices.len()];
    for keyed in &buckets {
        context.check()?;
        for run in keyed.chunk_by(|a, b| a.0 == b.0) {
            for (_, at) in run {
                first[*at as usize] = run[0].1;
            }
        }
    }
    Ok(first)
}

fn remap_face(face: [u32; 3], remap: &[u32]) -> Option<[u32; 3]> {
    let [a, b, c] = face.map(|corner| remap[corner as usize]);
    if a == b || b == c || a == c {
        return None;
    }
    Some([a, b, c])
}

/// Makes one corner of all corners of `soup` that are exactly equal, `-0.0` equal to `0.0`, and
/// leaves out the triangles that then name a corner twice. Every index must be in range.
pub fn join_equal_corners(soup: &Mesh, context: &TaskContext) -> Result<Joined, Cancelled> {
    join_telling(soup, context, |_| {})
}

/// [`join_equal_corners`], calling `kept` with the index in `soup` of each triangle of the result,
/// in order.
pub(crate) fn join_telling(
    soup: &Mesh,
    context: &TaskContext,
    mut kept: impl FnMut(usize),
) -> Result<Joined, Cancelled> {
    vulcan_prof::scope!(GEOM, "weld");
    let first = first_copies(&soup.vertices, context)?;

    // The new number of each corner that a kept triangle has used.
    let mut number: Vec<Option<u32>> = vec![None; soup.vertices.len()];
    let mut vertices = Vec::new();
    let mut faces = Vec::with_capacity(soup.faces.len());
    let mut left_out = 0;
    for (chunk, part) in soup.faces.chunks(PIECE).enumerate() {
        context.check()?;
        for (at, &face) in (chunk * PIECE..).zip(part) {
            let Some(mapped) = remap_face(face, &first) else {
                left_out += 1;
                continue;
            };
            kept(at);
            faces.push(mapped.map(|corner| {
                *number[corner as usize].get_or_insert_with(|| {
                    vertices.push(soup.vertices[corner as usize]);
                    vertices.len() as u32 - 1
                })
            }));
        }
    }
    Ok(Joined {
        mesh: Mesh::new(vertices, faces),
        left_out,
    })
}
