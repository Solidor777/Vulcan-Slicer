// SPDX-License-Identifier: GPL-3.0-only
//! The plate grid and the handles, drawn as unlit coloured vertices.
//!
//! A vertex is 16 bytes, native endianness: the position in millimetres as 3 x f32, then the
//! colour as 4 x u8.

use glam::DVec3;
use wgpu::util::DeviceExt;

use crate::{GizmoDrawing, Rgb, Rgba};

/// The bytes of one vertex.
const FLAT_STRIDE: u64 = 16;

/// The distance between grid lines, in millimetres.
const GRID_STEP_MM: f64 = 10.0;

/// The attributes of a vertex: position, colour.
const FLAT_ATTRIBUTES: [wgpu::VertexAttribute; 2] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4];

/// A vertex buffer and how many vertices it holds, or nothing for an empty list.
type Vertices = Option<(wgpu::Buffer, u32)>;

/// The pipelines and vertex buffers of the grid and the handles.
pub(super) struct Overlay {
    /// The pipeline for the grid lines, hidden by nearer models.
    grid_pipeline: wgpu::RenderPipeline,
    /// The pipeline for handle lines, drawn over everything.
    line_pipeline: wgpu::RenderPipeline,
    /// The pipeline for handle triangles, drawn over everything.
    triangle_pipeline: wgpu::RenderPipeline,
    /// The grid line list.
    grid: Vertices,
    /// The handle line list.
    lines: Vertices,
    /// The handle triangle list.
    triangles: Vertices,
}

/// Appends `values` as native-endian bytes.
fn push_f32s(bytes: &mut Vec<u8>, values: [f32; 3]) {
    for value in values {
        bytes.extend_from_slice(&value.to_ne_bytes());
    }
}

/// The position of a vertex as `f32` millimetres.
fn narrow(point: DVec3) -> [f32; 3] {
    [point.x as f32, point.y as f32, point.z as f32]
}

/// The bytes of one flat vertex, 16.
fn push_flat(bytes: &mut Vec<u8>, point: DVec3, colour: Rgba) {
    push_f32s(bytes, narrow(point));
    bytes.extend_from_slice(&colour.0);
}

/// The grid of a plate of `plate` millimetres as a line list on z = 0: lines parallel to y at
/// each x from 0 to the width, then lines parallel to x at each y from 0 to the depth. The last
/// line of each set is the plate's edge. The lines are `colour`.
fn grid_bytes(plate: DVec3, colour: Rgb) -> Vec<u8> {
    let [r, g, b] = colour;
    let colour = Rgba([r, g, b, 255]);
    let steps = |length: f64| {
        (0..(length / GRID_STEP_MM).ceil() as u32)
            .map(|step| f64::from(step) * GRID_STEP_MM)
            .chain([length])
    };
    let mut bytes = Vec::new();
    for x in steps(plate.x) {
        push_flat(&mut bytes, DVec3::new(x, 0.0, 0.0), colour);
        push_flat(&mut bytes, DVec3::new(x, plate.y, 0.0), colour);
    }
    for y in steps(plate.y) {
        push_flat(&mut bytes, DVec3::new(0.0, y, 0.0), colour);
        push_flat(&mut bytes, DVec3::new(plate.x, y, 0.0), colour);
    }
    bytes
}

/// A vertex buffer holding `bytes`.
fn vertices(device: &wgpu::Device, label: &str, bytes: &[u8]) -> Vertices {
    (!bytes.is_empty()).then(|| {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        (buffer, (bytes.len() as u64 / FLAT_STRIDE) as u32)
    })
}

/// The depth state that tests with `compare` and writes depth when `write` is set.
fn depth_state(
    format: wgpu::TextureFormat,
    compare: wgpu::CompareFunction,
    write: bool,
) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format,
        depth_write_enabled: Some(write),
        depth_compare: Some(compare),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

impl Overlay {
    /// Builds the pipelines for the colour format, depth format and sample count of the pass
    /// they draw in. Bind group 0 of `layout` holds the view uniform.
    pub(super) fn new(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        samples: u32,
    ) -> Overlay {
        let module = device.create_shader_module(wgpu::include_wgsl!("overlay.wgsl"));
        let make = |label: &str,
                    topology: wgpu::PrimitiveTopology,
                    depth: wgpu::DepthStencilState,
                    blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("flat_vs"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: FLAT_STRIDE,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &FLAT_ATTRIBUTES,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("flat_fs"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..wgpu::PrimitiveState::default()
                },
                depth_stencil: Some(depth),
                multisample: wgpu::MultisampleState {
                    count: samples,
                    ..wgpu::MultisampleState::default()
                },
                multiview_mask: None,
                cache: None,
            })
        };
        let tested = depth_state(depth_format, wgpu::CompareFunction::Less, true);
        let over = depth_state(depth_format, wgpu::CompareFunction::Always, false);
        Overlay {
            grid_pipeline: make("view grid", wgpu::PrimitiveTopology::LineList, tested, None),
            line_pipeline: make(
                "view handle lines",
                wgpu::PrimitiveTopology::LineList,
                over.clone(),
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            ),
            triangle_pipeline: make(
                "view handle triangles",
                wgpu::PrimitiveTopology::TriangleList,
                over,
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            ),
            grid: None,
            lines: None,
            triangles: None,
        }
    }

    /// Replaces the vertices with the grid of a plate of `plate` millimetres in `grid` and with
    /// `handles`.
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        plate: DVec3,
        grid: Rgb,
        handles: &GizmoDrawing,
    ) {
        let mut lines = Vec::new();
        for line in &handles.lines {
            push_flat(&mut lines, line.from, line.colour);
            push_flat(&mut lines, line.to, line.colour);
        }
        let mut triangles = Vec::new();
        for triangle in &handles.triangles {
            for corner in triangle.corners {
                push_flat(&mut triangles, corner, triangle.colour);
            }
        }
        self.grid = vertices(device, "view grid", &grid_bytes(plate, grid));
        self.lines = vertices(device, "view handle lines", &lines);
        self.triangles = vertices(device, "view handle triangles", &triangles);
    }

    /// Draws the grid, then the handles, into `pass`, whose bind group 0 holds the view
    /// uniform.
    pub(super) fn paint(&self, pass: &mut wgpu::RenderPass<'_>) {
        for (pipeline, list) in [
            (&self.grid_pipeline, &self.grid),
            (&self.triangle_pipeline, &self.triangles),
            (&self.line_pipeline, &self.lines),
        ] {
            if let Some((buffer, count)) = list {
                pass.set_pipeline(pipeline);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..*count, 0..1);
            }
        }
    }
}
