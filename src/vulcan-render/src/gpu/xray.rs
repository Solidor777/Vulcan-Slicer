// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! The x-ray look: the solid objects as glass.
//!
//! Every triangle of them is blended from both sides with no depth test, in any order: for
//! surfaces of one colour the order hardly shows, so none are sorted. Then the markings are drawn,
//! while the depth buffer is still empty, so that they show in full inside the glass. Last comes
//! the depth of the solids, for what is drawn after them. Source:
//! the x-ray view of UVtools (`LayerModel3DView`). A surface seen edge-on is denser, so that the
//! outline of a body stands out from a dark and from a light background.

use super::blocks::GpuBlock;
use super::{COLOUR_FORMAT, MeshPipeline, SAMPLES, paint_blocks};

/// How opaque each surface of a model is in x-ray.
const GLASS: f32 = 0.18;

/// How opaque each surface of a support is in x-ray, so that it reads as one.
const GLASS_SUPPORT: f32 = 0.6;

/// The opacity, of 255, of each surface of a solid item in x-ray.
pub(super) fn opacity(support: bool) -> u8 {
    let share = if support { GLASS_SUPPORT } else { GLASS };
    (share * 255.0).round() as u8
}

/// The pipelines of the x-ray look.
pub(super) struct Xray {
    /// Draws the depth of the blocks and no colour.
    depth_pipeline: wgpu::RenderPipeline,
    /// Blends the blocks into the picture, whatever lies in front of them.
    glass_pipeline: wgpu::RenderPipeline,
}

impl Xray {
    /// Builds the pipelines from the module of the mesh shaders, with `layout`, which holds the
    /// view uniform.
    pub(super) fn new(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        mesh: &wgpu::ShaderModule,
    ) -> Xray {
        let depth = MeshPipeline {
            label: "x-ray depth",
            vertex: "mesh_vs",
            fragment: "depth_fs",
            format: COLOUR_FORMAT,
            samples: SAMPLES,
            depth_compare: wgpu::CompareFunction::Less,
            depth_write: true,
            blend: None,
            write_mask: wgpu::ColorWrites::empty(),
            bias: wgpu::DepthBiasState::default(),
        };
        let glass = MeshPipeline {
            label: "x-ray glass",
            fragment: "glass_fs",
            depth_compare: wgpu::CompareFunction::Always,
            depth_write: false,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
            ..depth
        };
        Xray {
            depth_pipeline: depth.build(device, layout, mesh),
            glass_pipeline: glass.build(device, layout, mesh),
        }
    }

    /// Draws `blocks` as glass into `pass`, whose bind group 0 holds the view uniform. Their
    /// instances carry [`opacity`].
    pub(super) fn paint_glass(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        instances: Option<&wgpu::Buffer>,
        blocks: &[(GpuBlock, u32)],
    ) {
        paint_blocks(pass, &self.glass_pipeline, instances, blocks);
    }

    /// Writes the depth of `blocks` and no colour.
    pub(super) fn paint_depth(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        instances: Option<&wgpu::Buffer>,
        blocks: &[(GpuBlock, u32)],
    ) {
        paint_blocks(pass, &self.depth_pipeline, instances, blocks);
    }
}
