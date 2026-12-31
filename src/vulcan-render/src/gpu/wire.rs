// SPDX-License-Identifier: AGPL-3.0-only
//! The wireframe look: the solid objects as the edges of their triangles.
//!
//! An edge is found in the fragment shader by how near a pixel lies to a side of its triangle, so
//! no list of edges is made. Source: Baerentzen, Munk-Lund, Gjoel and Larsen, "Single-pass
//! wireframe drawing", SIGGRAPH 2006, sketches. That needs each triangle's corners one after
//! another, which the indexed blocks of the other looks do not give, so the corners are a second
//! buffer per block, built for the blocks that are shown so.

use vulcan_geom::Mesh;
use wgpu::util::DeviceExt;

use super::{MeshPipeline, blocks};

/// The bytes of one corner: the position as 3 x f32.
const CORNER_STRIDE: u64 = 12;

/// The corners of one block of a mesh, ready to go to the graphics card.
#[derive(Clone, Debug)]
pub struct WireBlock {
    /// The corners of the block's triangles one after another, in the mesh's coordinates,
    /// millimetres: 3 x f32 each, native endianness.
    corners: Vec<u8>,
}

/// Builds the corners of block `index` of `mesh`, which must be below
/// [`block_count`](super::block_count). It takes long enough for a large mesh to belong on a
/// worker.
pub fn build_wire(mesh: &Mesh, index: usize) -> WireBlock {
    vulcan_prof::scope!(super::RENDER, "render.build_wire");
    let faces = blocks::faces(mesh, index);
    let mut corners = Vec::with_capacity(faces.len() * 3 * CORNER_STRIDE as usize);
    for &corner in faces.iter().flatten() {
        for value in mesh.vertices[corner as usize].to_array() {
            corners.extend_from_slice(&value.to_ne_bytes());
        }
    }
    WireBlock { corners }
}

/// Puts `block` on the graphics card.
pub(super) fn upload(device: &wgpu::Device, block: &WireBlock) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("mesh edge corners"),
        contents: &block.corners,
        usage: wgpu::BufferUsages::VERTEX,
    })
}

/// The pipeline of the wireframe look.
pub(super) struct Wire {
    pipeline: wgpu::RenderPipeline,
}

impl Wire {
    /// Builds the pipeline from the module of the mesh shaders, with `layout`, which holds the
    /// view uniform. `base` says what it draws into.
    pub(super) fn new(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        mesh: &wgpu::ShaderModule,
        base: MeshPipeline,
    ) -> Wire {
        let lines = MeshPipeline {
            label: "view edges",
            vertex: "wire_vs",
            fragment: "wire_fs",
            depth_compare: wgpu::CompareFunction::Less,
            depth_write: true,
            // The rim of a line covers its pixels in part.
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            ..base
        };
        Wire {
            pipeline: lines.build(device, layout, mesh),
        }
    }

    /// Draws the edges of `blocks`, each its corners and its instance, into `pass`, whose bind
    /// group 0 holds the view uniform.
    pub(super) fn paint(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        instances: Option<&wgpu::Buffer>,
        blocks: &[(wgpu::Buffer, u32)],
    ) {
        let Some(instances) = instances else {
            return;
        };
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(1, instances.slice(..));
        for (corners, instance) in blocks {
            pass.set_vertex_buffer(0, corners.slice(..));
            let count = (corners.size() / CORNER_STRIDE) as u32;
            pass.draw(0..count, *instance..*instance + 1);
        }
    }
}
