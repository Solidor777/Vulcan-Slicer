// SPDX-License-Identifier: AGPL-3.0-only
//! What the model itself says: its cut at the middle of each layer, in the pixels of a print file,
//! and whether the surfaces wind round a point there.
//!
//! The cut is made here and not with the slicer's own outlines, so that a fault of the slicer does
//! not judge itself.
//!
//! Source: the winding number of a point, counted as the signed crossings of a ray (Shimrat,
//! "Algorithm 112", 1962, extended by the direction of each crossing). Chosen because it gives the
//! same answer as the fill rule of the layers, without joining the segments into rings.

use std::collections::HashMap;
use std::ops::Range;

use glam::DVec2;
use vulcan_geom::Mesh;
use vulcan_task::{Cancelled, TaskContext};

use crate::raster::Screen;

/// The triangles one piece of a parallel loop takes.
const PIECE: usize = 4096;

/// The model with its triangles listed by the layers they cross.
pub(super) struct Model<'a> {
    mesh: &'a Mesh,
    /// The lowest point, which stands on the plate, millimetres.
    floor_mm: f64,
    layer_mm: f64,
    /// The triangles that cross layer `i` are `faces[starts[i]..starts[i + 1]]`.
    starts: Vec<usize>,
    faces: Vec<u32>,
}

impl<'a> Model<'a> {
    pub(super) fn new(
        mesh: &'a Mesh,
        layer_mm: f64,
        layers: usize,
        task: &TaskContext,
    ) -> Result<Model<'a>, Cancelled> {
        let floor_mm = mesh
            .vertices
            .iter()
            .map(|corner| f64::from(corner.z))
            .fold(f64::INFINITY, f64::min);
        // The layer whose middle is the first at or above a height.
        let above = |z: f64| ((z - floor_mm) / layer_mm - 0.5).ceil().max(0.0) as usize;
        let spans = task.map_chunks(&mesh.faces, PIECE, |_, part| {
            part.iter()
                .map(|face| {
                    let z = face.map(|corner| f64::from(mesh.vertices[corner as usize].z));
                    let low = z[0].min(z[1]).min(z[2]);
                    let high = z[0].max(z[1]).max(z[2]);
                    above(low).min(layers)..above(high).min(layers)
                })
                .collect::<Vec<Range<usize>>>()
        })?;
        let mut starts = vec![0usize; layers + 1];
        for span in spans.iter().flatten() {
            for layer in span.clone() {
                starts[layer + 1] += 1;
            }
        }
        for layer in 0..layers {
            starts[layer + 1] += starts[layer];
        }
        task.check()?;
        let mut next = starts.clone();
        let mut faces = vec![0; starts[layers]];
        for (face, span) in (0..).zip(spans.into_iter().flatten()) {
            for layer in span {
                faces[next[layer]] = face;
                next[layer] += 1;
            }
        }
        Ok(Model {
            mesh,
            floor_mm,
            layer_mm,
            starts,
            faces,
        })
    }

    /// The cut at the middle of layer `layer` as segments in the pixels of `screen`, moved by
    /// `shift_px`. The solid is on the left of a segment.
    pub(super) fn cut(&self, layer: usize, screen: &Screen, shift_px: DVec2) -> Vec<[DVec2; 2]> {
        let z = self.floor_mm + (layer as f64 + 0.5) * self.layer_mm;
        let [width, height] = screen.pixels.map(f64::from);
        let [per_mm_x, per_mm_y] = [width / screen.size_mm[0], height / screen.size_mm[1]];
        let pixel = |point: DVec2| {
            let x = point.x * per_mm_x;
            let x = if screen.mirrored { width - x } else { x };
            DVec2::new(x, height - point.y * per_mm_y) + shift_px
        };
        self.faces[self.starts[layer]..self.starts[layer + 1]]
            .iter()
            .filter_map(|&face| {
                let [from, to] =
                    segment(self.mesh.corners(face as usize).map(|c| c.as_dvec3()), z)?;
                // Rows counted from the far edge are one reflection and a mirrored x a second,
                // so without the mirror a segment runs the other way.
                Some(if screen.mirrored {
                    [pixel(from), pixel(to)]
                } else {
                    [pixel(to), pixel(from)]
                })
            })
            .collect()
    }
}

/// Where the plane at height `z` cuts a triangle, the solid on the left. A corner on the plane
/// counts as above it.
fn segment(corners: [glam::DVec3; 3], z: f64) -> Option<[DVec2; 2]> {
    let above = corners.map(|corner| corner.z >= z);
    let mut ends = [DVec2::ZERO; 2];
    let mut found = 0;
    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
        if above[i] == above[j] {
            continue;
        }
        // Interpolated from the lower corner, so two triangles that share an edge agree exactly.
        let (low, high) = if above[i] {
            (corners[j], corners[i])
        } else {
            (corners[i], corners[j])
        };
        let share = (z - low.z) / (high.z - low.z);
        ends[found] = low.truncate() + share * (high.truncate() - low.truncate());
        found += 1;
    }
    if found != 2 {
        return None;
    }
    let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
    if (ends[1] - ends[0]).dot(DVec2::new(-normal.y, normal.x)) < 0.0 {
        ends.swap(0, 1);
    }
    Some(ends)
}

/// The corners of a cut: points where two segments meet and the outline turns by more than 45
/// degrees.
pub(super) fn corners(segments: &[[DVec2; 2]]) -> Vec<DVec2> {
    // For each end point, how many segments meet there and the sum of their directions away.
    let mut ends: HashMap<[u64; 2], (DVec2, u32, DVec2)> = HashMap::new();
    for &[from, to] in segments {
        for (here, there) in [(from, to), (to, from)] {
            let end =
                ends.entry(here.to_array().map(f64::to_bits))
                    .or_insert((here, 0, DVec2::ZERO));
            end.1 += 1;
            end.2 += (there - here).normalize_or_zero();
        }
    }
    // Two unit vectors leaving a point straight through cancel; a turn of 45 degrees leaves
    // 2 sin 22.5.
    let turned = 2.0 * (std::f64::consts::PI / 8.0).sin();
    ends.into_values()
        .filter(|&(_, count, away)| count == 2 && away.length() > turned)
        .map(|(point, _, _)| point)
        .collect()
}

/// The segments of one cut, listed by the pixel rows they reach.
pub(super) struct Winding {
    segments: Vec<[DVec2; 2]>,
    first_row: i64,
    rows: Vec<Vec<u32>>,
}

impl Winding {
    pub(super) fn new(segments: Vec<[DVec2; 2]>) -> Winding {
        let row = |y: f64| y.floor() as i64;
        let ys = segments.iter().flatten().map(|point| point.y);
        let first_row = row(ys.clone().fold(f64::INFINITY, f64::min));
        let last_row = row(ys.fold(f64::NEG_INFINITY, f64::max));
        let count = if segments.is_empty() {
            0
        } else {
            (last_row - first_row + 1) as usize
        };
        let mut rows = vec![Vec::new(); count];
        for (index, [from, to]) in (0..).zip(&segments) {
            for y in row(from.y.min(to.y))..=row(from.y.max(to.y)) {
                rows[(y - first_row) as usize].push(index);
            }
        }
        Winding {
            segments,
            first_row,
            rows,
        }
    }

    /// Whether the outlines wind round `point` more than zero times, counted along the ray
    /// towards larger x.
    pub(super) fn solid(&self, point: DVec2) -> bool {
        let row = usize::try_from(point.y.floor() as i64 - self.first_row);
        let Some(row) = row.ok().and_then(|row| self.rows.get(row)) else {
            return false;
        };
        let mut winding = 0;
        for &index in row {
            let [from, to] = self.segments[index as usize];
            if (from.y <= point.y) == (to.y <= point.y) {
                continue;
            }
            let x = from.x + (point.y - from.y) / (to.y - from.y) * (to.x - from.x);
            if x > point.x {
                winding += if to.y > from.y { 1 } else { -1 };
            }
        }
        winding > 0
    }
}
