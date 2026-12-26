// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Splitting the triangles a plane crosses, and closing both sides over the cut.
//!
//! Only crossed triangles are split, each into the polygons on either side, which are convex and
//! so are fans. Chosen over a boolean with a half space because every other face stays as it is,
//! and with it what lies on the surface.

use std::collections::{BTreeMap, HashMap};

use glam::{DVec2, DVec3};
use vulcan_geom::Mesh;
use vulcan_task::TaskContext;

use super::section;
use crate::ShapeError;

/// A corner within this distance of the plane is on it, in millimetres. Closer than a tenth of a
/// layer, and splitting the edge would give a triangle no rasteriser can see.
const ON_PLANE_MM: f64 = 1e-4;

/// The faces between two looks at whether the task is cancelled.
const FACES: usize = 4096;

/// One side of the cut.
#[derive(Debug, Default)]
pub(super) struct Half {
    /// The closed surface of the side.
    pub(super) mesh: Mesh,
    /// For each face of `mesh`, the face it is or is a piece of. `None` on the cut.
    pub(super) from: Vec<Option<u32>>,
    /// Where each of the model's corners landed in this half, once it was needed.
    from_model: HashMap<u32, u32>,
    from_cut: HashMap<u32, u32>,
}

/// A corner of a clipped triangle: one of the model's own, or a point the cut made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Corner {
    Model(u32),
    OnCut(u32),
}

/// The points the cut made, and the segments joining them.
///
/// A point is keyed by the edge it was cut from, with the lower corner first, so the two
/// triangles sharing that edge produce one point rather than two a hair apart.
#[derive(Debug, Default)]
struct Section {
    points: Vec<DVec3>,
    by_edge: HashMap<(u32, u32), u32>,
    /// The model's corner a point is, for the points the plane passed exactly through.
    from_vertex: HashMap<u32, u32>,
    /// Directed, as the faces below the plane run them: what makes the rings wind.
    segments: Vec<(u32, u32)>,
}

impl Section {
    fn on_vertex(&mut self, mesh: &Mesh, index: u32) -> u32 {
        let at = mesh.vertices[index as usize].as_dvec3();
        let point = self.point((index, index), at);
        self.from_vertex.insert(point, index);
        point
    }

    fn on_edge(&mut self, mesh: &Mesh, from: u32, to: u32, distances: &[f64]) -> u32 {
        let (low, high) = (from.min(to), from.max(to));
        let a = mesh.vertices[low as usize].as_dvec3();
        let b = mesh.vertices[high as usize].as_dvec3();
        let (da, db) = (distances[low as usize], distances[high as usize]);
        self.point((low, high), a.lerp(b, da / (da - db)))
    }

    fn point(&mut self, key: (u32, u32), at: DVec3) -> u32 {
        *self.by_edge.entry(key).or_insert_with(|| {
            self.points.push(at);
            self.points.len() as u32 - 1
        })
    }

    /// Records the segment a clipped polygon contributes to the section: the two cut points that
    /// are neighbours in it.
    fn edge(&mut self, polygon: &[Corner]) {
        for index in 0..polygon.len() {
            let (Corner::OnCut(from), Corner::OnCut(to)) =
                (polygon[index], polygon[(index + 1) % polygon.len()])
            else {
                continue;
            };
            if from != to {
                self.segments.push((from, to));
            }
        }
    }
}

/// The edges lying in the plane, and which sides the faces sharing them hold material on. The clip
/// makes no point there, yet the section ends where material swaps sides.
#[derive(Debug, Default)]
struct OnPlaneEdges {
    /// Keyed by the edge with the lower corner first, and ordered so that the segments are.
    edges: BTreeMap<(u32, u32), Sides>,
}

/// What has been seen of the two faces sharing one edge in the plane.
#[derive(Debug, Default, Clone, Copy)]
struct Sides {
    /// The edge as the face below it runs it, once that face has been seen.
    below: Option<(u32, u32)>,
    above: bool,
}

impl OnPlaneEdges {
    /// Takes a face that did not straddle, `side` being the side it holds material on.
    fn face(&mut self, face: &[u32; 3], signs: [i8; 3], side: i8) {
        for index in 0..3 {
            let next = (index + 1) % 3;
            if signs[index] == 0 && signs[next] == 0 {
                self.edge(face[index], face[next], side);
            }
        }
    }

    fn edge(&mut self, from: u32, to: u32, side: i8) {
        let entry = self.edges.entry((from.min(to), from.max(to))).or_default();
        if side < 0 {
            entry.below = Some((from, to));
        } else {
            entry.above = true;
        }
    }

    /// Hands the section the edges with material on both sides of them, wound as the face below
    /// runs them, which is the direction the clipped faces hand their segments in.
    fn into_section(self, mesh: &Mesh, section: &mut Section) {
        for sides in self.edges.into_values() {
            let Some((from, to)) = sides.below.filter(|_| sides.above) else {
                continue;
            };
            let (from, to) = (section.on_vertex(mesh, from), section.on_vertex(mesh, to));
            section.segments.push((from, to));
        }
    }
}

/// The two sides of `mesh` cut by the plane through `at` square to the unit `normal`, each closed
/// over the cut: the side the normal points away from, then the other.
pub(super) fn halves(
    mesh: &Mesh,
    at: DVec3,
    normal: DVec3,
    task: &TaskContext,
) -> Result<[Half; 2], ShapeError> {
    let distances: Vec<f64> = mesh
        .vertices
        .iter()
        .map(|vertex| (vertex.as_dvec3() - at).dot(normal))
        .collect();

    let mut below = Half::default();
    let mut above = Half::default();
    let mut section = Section::default();
    let mut on_plane = OnPlaneEdges::default();

    for (number, face) in mesh.faces.iter().enumerate() {
        if number % FACES == 0 {
            task.check()?;
        }
        let number = number as u32;
        let signs = face.map(|index| side(distances[index as usize]));
        // A face lying in the plane is the surface of the half it looks out of, and the section
        // runs round it like round any face of that half.
        let whole = if signs == [0; 3] {
            let [a, b, c] = mesh
                .corners(number as usize)
                .map(|corner| corner.as_dvec3());
            Some(if (b - a).cross(c - a).dot(normal) >= 0.0 {
                -1
            } else {
                1
            })
        } else if signs.iter().all(|sign| *sign <= 0) {
            Some(-1)
        } else if signs.iter().all(|sign| *sign >= 0) {
            Some(1)
        } else {
            None
        };
        if let Some(whole) = whole {
            let half = if whole < 0 { &mut below } else { &mut above };
            half.face(mesh, number);
            on_plane.face(face, signs, whole);
            continue;
        }

        let lower = polygon(mesh, face, signs, &distances, -1, &mut section);
        let upper = polygon(mesh, face, signs, &distances, 1, &mut section);
        below.polygon(mesh, number, &lower, &section);
        above.polygon(mesh, number, &upper, &section);
        section.edge(&lower);
    }
    on_plane.into_section(mesh, &mut section);

    task.check()?;
    let (u, v) = normal.any_orthonormal_pair();
    let flat: Vec<DVec2> = section
        .points
        .iter()
        .map(|point| DVec2::new(point.dot(u), point.dot(v)))
        .collect();
    let cap = section::fill(&section.segments, &flat)?;
    // The cap runs its boundary as the segments do, which is how the faces above meet it.
    for corners in cap {
        above.cap(mesh, corners, &section);
        below.cap(mesh, [corners[0], corners[2], corners[1]], &section);
    }
    Ok([below, above])
}

/// Which side of the plane a distance is, with the band around it counted as on it.
fn side(distance: f64) -> i8 {
    if distance > ON_PLANE_MM {
        1
    } else if distance < -ON_PLANE_MM {
        -1
    } else {
        0
    }
}

/// The part of a triangle on one side of the plane, as the corners of a polygon.
fn polygon(
    mesh: &Mesh,
    face: &[u32; 3],
    signs: [i8; 3],
    distances: &[f64],
    keep: i8,
    section: &mut Section,
) -> Vec<Corner> {
    let mut corners = Vec::with_capacity(4);
    for index in 0..3 {
        let (from, to) = (index, (index + 1) % 3);
        let (here, next) = (signs[from], signs[to]);

        if here == 0 {
            corners.push(Corner::OnCut(section.on_vertex(mesh, face[from])));
        } else if here == keep {
            corners.push(Corner::Model(face[from]));
        }

        if here != 0 && next != 0 && here != next {
            corners.push(Corner::OnCut(
                section.on_edge(mesh, face[from], face[to], distances),
            ));
        }
    }
    corners
}

impl Half {
    /// Takes a triangle that needed no clipping.
    fn face(&mut self, mesh: &Mesh, number: u32) {
        let corners = mesh.faces[number as usize].map(|index| self.model_vertex(mesh, index));
        self.mesh.faces.push(corners);
        self.from.push(Some(number));
    }

    /// Takes a clipped polygon of face `number`, as a fan: it has four corners at most, and is
    /// convex.
    fn polygon(&mut self, mesh: &Mesh, number: u32, corners: &[Corner], section: &Section) {
        let vertices: Vec<u32> = corners
            .iter()
            .map(|corner| match corner {
                Corner::Model(index) => self.model_vertex(mesh, *index),
                Corner::OnCut(index) => self.cut_vertex(mesh, section, *index),
            })
            .collect();
        for corner in 1..vertices.len().saturating_sub(1) {
            self.mesh
                .faces
                .push([vertices[0], vertices[corner], vertices[corner + 1]]);
            self.from.push(Some(number));
        }
    }

    /// Takes a triangle of the cap, given by cut points.
    fn cap(&mut self, mesh: &Mesh, corners: [u32; 3], section: &Section) {
        let face = corners.map(|index| self.cut_vertex(mesh, section, index));
        self.mesh.faces.push(face);
        self.from.push(None);
    }

    fn model_vertex(&mut self, mesh: &Mesh, index: u32) -> u32 {
        *self.from_model.entry(index).or_insert_with(|| {
            self.mesh.vertices.push(mesh.vertices[index as usize]);
            (self.mesh.vertices.len() - 1) as u32
        })
    }

    fn cut_vertex(&mut self, mesh: &Mesh, section: &Section, index: u32) -> u32 {
        // A point the plane passed through is a corner this half may already hold: a second copy
        // of it would leave the cap and the wall meeting along nothing.
        if let Some(&vertex) = section.from_vertex.get(&index) {
            return self.model_vertex(mesh, vertex);
        }
        *self.from_cut.entry(index).or_insert_with(|| {
            self.mesh
                .vertices
                .push(section.points[index as usize].as_vec3());
            (self.mesh.vertices.len() - 1) as u32
        })
    }
}
