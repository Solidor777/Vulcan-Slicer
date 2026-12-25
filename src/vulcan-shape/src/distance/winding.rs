// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The generalised winding number of a mesh.

use glam::Vec3;
use vulcan_geom::Mesh;
use vulcan_task::{Cancelled, TaskContext};

use super::par_ranges;
use super::scatter::{Triangle, triangle};

/// Faces a leaf may hold. A leaf is summarised by one dipole rather than walked, so bigger
/// leaves are cheaper as well as shallower.
const LEAF_FACES: usize = 8;

/// Deepest the tree can go. A median split halves the faces every level.
const MAX_DEPTH: usize = 64;

/// How many node radii a query point must stand off before the node is summarised (Barill's beta).
/// Two matches Barill's recommendation; error 3.6% at two radii, 1.1% at three, for twice the cost.
const FAR_ENOUGH: f32 = 2.0;

const FOUR_PI: f32 = 4.0 * std::f32::consts::PI;

/// The faces summarised for one piece of the parallel loop.
const PIECE: usize = 4096;

/// Signed solid angle in steradians that `triangle` subtends at `point` (Van Oosterom, Strackee
/// 1983).
pub fn solid_angle(point: Vec3, triangle: &Triangle) -> f32 {
    let a = triangle.a - point;
    let b = triangle.b - point;
    let c = triangle.c - point;
    let (la, lb, lc) = (a.length(), b.length(), c.length());

    let numerator = a.dot(b.cross(c));
    let denominator = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
    2.0 * numerator.atan2(denominator)
}

/// A hierarchy answering the generalised winding number [Jacobson et al., "Robust Inside-Outside
/// Segmentation using Generalized Winding Numbers", 2013] in log time, after Barill et al., "Fast
/// Winding Numbers for Soups and Clouds", 2018. Chosen because it still tells inside from outside
/// on shells that overlap and on meshes that are not closed.
#[derive(Debug, Clone, Default)]
pub struct Winding {
    nodes: Vec<Node>,
    /// Face indices, grouped so that every leaf owns one contiguous stretch.
    faces: Vec<u32>,
}

#[derive(Debug, Clone)]
struct Node {
    /// Point the node's faces are summarised at, weighted by their areas.
    center: Vec3,
    /// Covers every vertex of the node's faces, in millimetres.
    radius: f32,
    /// Sum of the node's face normals, each scaled by its own area.
    dipole: Vec3,
    /// First face of a leaf, or the right child of an inner node.
    at: u32,
    /// Faces in a leaf. Zero marks an inner node, whose left child is the next node.
    count: u32,
}

/// One face as the build sees it, summarised so that the build never touches the mesh
/// twice.
struct Item {
    face: u32,
    centroid: Vec3,
    /// Distance from `centroid` to the face's furthest vertex.
    radius: f32,
    /// The face normal scaled by its area, which is half its unnormalised normal.
    dipole: Vec3,
    area: f32,
}

impl Winding {
    /// Builds the hierarchy of `mesh`. Faces with no area contribute nothing and are kept
    /// so that face indices still line up with the mesh's own.
    pub fn build(mesh: &Mesh, task: &TaskContext) -> Result<Self, Cancelled> {
        let mut items = items(mesh, task)?;
        let mut nodes = Vec::with_capacity(2 * items.len() / LEAF_FACES + 1);
        if !items.is_empty() {
            split(&mut nodes, &mut items, 0, 0);
        }
        task.check()?;
        Ok(Self {
            faces: items.iter().map(|item| item.face).collect(),
            nodes,
        })
    }

    /// Generalised winding number of `mesh` at `point`: one well inside, zero well outside.
    /// `mesh` must be the one the hierarchy was built from; error is a few percent at two radii.
    pub fn at(&self, mesh: &Mesh, point: Vec3) -> f32 {
        let mut total: f32 = 0.0;
        let mut stack: Vec<u32> = Vec::with_capacity(MAX_DEPTH);
        if !self.nodes.is_empty() {
            stack.push(0);
        }

        while let Some(index) = stack.pop() {
            let node = &self.nodes[index as usize];
            let offset = node.center - point;
            let distance = offset.length();

            if distance > FAR_ENOUGH * node.radius {
                total += offset.dot(node.dipole) / (distance * distance * distance);
                continue;
            }

            if node.count == 0 {
                stack.push(node.at);
                stack.push(index + 1);
                continue;
            }

            let leaf = node.at as usize..(node.at + node.count) as usize;
            for &face in &self.faces[leaf] {
                total += solid_angle(point, &triangle(mesh, face as usize));
            }
        }

        total / FOUR_PI
    }

    /// Whether `point` is inside `mesh`, taking the half-winding as the boundary.
    ///
    /// A point exactly on the surface answers either way; a distance field does not care,
    /// because its value there is zero whichever sign it carries.
    pub fn is_inside(&self, mesh: &Mesh, point: Vec3) -> bool {
        self.at(mesh, point) > 0.5
    }
}

/// Every face, summarised.
fn items(mesh: &Mesh, task: &TaskContext) -> Result<Vec<Item>, Cancelled> {
    par_ranges(task, mesh.faces.len(), PIECE, |faces| {
        faces
            .map(|face| {
                let triangle = triangle(mesh, face);
                let centroid = (triangle.a + triangle.b + triangle.c) / 3.0;
                let dipole = triangle.normal_unnormalized() * 0.5;
                Item {
                    face: face as u32,
                    centroid,
                    radius: (triangle.a - centroid)
                        .length()
                        .max((triangle.b - centroid).length())
                        .max((triangle.c - centroid).length()),
                    area: dipole.length(),
                    dipole,
                }
            })
            .collect()
    })
}

/// Builds the subtree covering `items`, which start at `offset` in the final face order,
/// and returns the index of its root node.
///
/// `items` is reordered in place, so a leaf is a contiguous stretch of it.
fn split(nodes: &mut Vec<Node>, items: &mut [Item], offset: usize, depth: usize) -> usize {
    let index = nodes.len();
    nodes.push(summarise(items, offset));
    let Some(mid) = halve(items, depth) else {
        return index;
    };
    let (left, right) = items.split_at_mut(mid);
    nodes[index].count = 0;
    split(nodes, left, offset, depth + 1);
    let far = split(nodes, right, offset + mid, depth + 1);
    nodes[index].at = far as u32;
    index
}

/// Orders `items` about the median of their widest axis, and returns where
/// the halves meet, or `None` when they stay a leaf.
fn halve(items: &mut [Item], depth: usize) -> Option<usize> {
    if items.len() <= LEAF_FACES || depth == MAX_DEPTH {
        return None;
    }
    let axis = widest_axis(items);
    let (low, high) = items
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), item| {
            (low.min(item.centroid[axis]), high.max(item.centroid[axis]))
        });
    // Every face sitting on the same spot cannot be told apart by any split.
    if high - low <= 0.0 {
        return None;
    }
    let mid = items.len() / 2;
    items.select_nth_unstable_by(mid, |a, b| a.centroid[axis].total_cmp(&b.centroid[axis]));
    Some(mid)
}

/// Collapses `items` into the node that stands for them: the area-weighted centre of their
/// centroids, a radius covering every vertex, and the sum of their area-weighted normals.
fn summarise(items: &[Item], offset: usize) -> Node {
    let area: f32 = items.iter().map(|item| item.area).sum();
    let center = if area > 0.0 {
        items
            .iter()
            .map(|item| item.centroid * item.area)
            .fold(Vec3::ZERO, |sum, weighted| sum + weighted)
            / area
    } else {
        // Every face here has collapsed to a line or a point, and weighting by zero area
        // would divide by zero. They contribute no dipole either way.
        items
            .iter()
            .map(|item| item.centroid)
            .fold(Vec3::ZERO, |sum, centroid| sum + centroid)
            / items.len() as f32
    };

    Node {
        center,
        radius: items
            .iter()
            .map(|item| (item.centroid - center).length() + item.radius)
            .fold(0.0, f32::max),
        dipole: items
            .iter()
            .map(|item| item.dipole)
            .fold(Vec3::ZERO, |sum, dipole| sum + dipole),
        at: offset as u32,
        count: items.len() as u32,
    }
}

fn widest_axis(items: &[Item]) -> usize {
    let mut mins = Vec3::splat(f32::INFINITY);
    let mut maxs = Vec3::splat(f32::NEG_INFINITY);
    for item in items {
        mins = mins.min(item.centroid);
        maxs = maxs.max(item.centroid);
    }

    let extent = maxs - mins;
    if extent.x >= extent.y && extent.x >= extent.z {
        0
    } else if extent.y >= extent.z {
        1
    } else {
        2
    }
}
