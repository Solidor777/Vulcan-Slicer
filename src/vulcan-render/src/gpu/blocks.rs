// SPDX-License-Identifier: AGPL-3.0-only
//! Meshes on the graphics card, in blocks of 65,536 triangles, each with its own corners, triangle
//! numbers and box.

use std::collections::HashMap;

use glam::{DMat4, DVec4};
use vulcan_geom::{Box3, Mesh};
use wgpu::util::DeviceExt;

/// The triangles of one block.
const BLOCK_TRIANGLES: usize = 65_536;

/// One block of a mesh, ready to go to the graphics card.
#[derive(Clone, Debug)]
pub struct MeshBlock {
    /// The corners the block's triangles use, in the mesh's coordinates, millimetres: 3 x f32
    /// each, native endianness.
    corners: Vec<u8>,
    /// Three indices into the block's corners per triangle, u32, native endianness.
    triangles: Vec<u8>,
    /// The box around the block's corners, in the mesh's coordinates.
    bounds: Box3,
}

/// How many blocks `mesh` is drawn as.
pub fn block_count(mesh: &Mesh) -> usize {
    mesh.faces.len().div_ceil(BLOCK_TRIANGLES)
}

/// The triangles of block `index` of `mesh`, which must be below [`block_count`].
pub(super) fn faces(mesh: &Mesh, index: usize) -> &[[u32; 3]] {
    let first = index * BLOCK_TRIANGLES;
    &mesh.faces[first..mesh.faces.len().min(first + BLOCK_TRIANGLES)]
}

/// Builds block `index` of `mesh`, which must be below [`block_count`]. It takes long enough
/// for a large mesh to belong on a worker.
pub fn build_block(mesh: &Mesh, index: usize) -> MeshBlock {
    vulcan_prof::scope!(super::RENDER, "render.build_block");
    let faces = faces(mesh, index);
    let mut local = HashMap::new();
    let mut corners = Vec::new();
    let mut points = Vec::new();
    let mut triangles = Vec::with_capacity(faces.len() * 12);
    for &corner in faces.iter().flatten() {
        let at = *local.entry(corner).or_insert_with(|| {
            let point = mesh.vertices[corner as usize];
            for value in point.to_array() {
                corners.extend_from_slice(&value.to_ne_bytes());
            }
            points.push(point.as_dvec3());
            points.len() as u32 - 1
        });
        triangles.extend_from_slice(&at.to_ne_bytes());
    }
    MeshBlock {
        corners,
        triangles,
        bounds: Box3::of(points).expect("a block has at least one triangle"),
    }
}

/// The buffers of one block. A clone shares them.
#[derive(Clone)]
pub(super) struct GpuBlock {
    /// The vertex buffer of corners.
    pub corners: wgpu::Buffer,
    /// The index buffer of triangles.
    pub triangles: wgpu::Buffer,
    /// How many indices `triangles` holds.
    pub indices: u32,
    /// The box around the corners, in the mesh's coordinates.
    pub bounds: Box3,
}

impl GpuBlock {
    /// Puts `block` on the graphics card.
    pub(super) fn new(device: &wgpu::Device, block: &MeshBlock) -> GpuBlock {
        let buffer = |label, contents, usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        GpuBlock {
            corners: buffer("mesh corners", &block.corners, wgpu::BufferUsages::VERTEX),
            triangles: buffer(
                "mesh triangles",
                &block.triangles,
                wgpu::BufferUsages::INDEX,
            ),
            indices: (block.triangles.len() / 4) as u32,
            bounds: block.bounds,
        }
    }
}

/// Whether any of what `bounds` surrounds can be in view, with `to_clip` taking the box's
/// coordinates to clip space: false when all corners of the box are outside one clip plane.
/// Source: the clip-space box test of Gribb and Hartmann, "Fast Extraction of Viewing Frustum
/// Planes".
pub(super) fn in_view(bounds: &Box3, to_clip: &DMat4) -> bool {
    let corners = bounds.corners().map(|c| *to_clip * c.extend(1.0));
    let planes: [fn(DVec4) -> f64; 6] = [
        |c| c.w + c.x,
        |c| c.w - c.x,
        |c| c.w + c.y,
        |c| c.w - c.y,
        |c| c.z,
        |c| c.w - c.z,
    ];
    planes
        .iter()
        .all(|inside| corners.iter().any(|&c| inside(c) >= 0.0))
}
