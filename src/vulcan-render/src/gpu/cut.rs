// SPDX-License-Identifier: AGPL-3.0-only
//! The flat face on the objects where they are cut open.
//!
//! A first pass counts, for each sample, +1 for every surface seen from behind and -1 for every
//! surface seen from the front among what the cut leaves. Where the count is above 0 the cut
//! plane lies inside a body, so it is drawn there, at its own depth: cavities stay open and
//! overlapping bodies join. Source: the winding number along the ray, filled where positive, the
//! rule by which slicers fill a layer (Vatti, "A Generic Solution to Polygon Clipping").
//!
//! A slab has a second face. A camera sees at most one of the two, so only that one is counted
//! and drawn.

use glam::{DVec3, DVec4};
use vulcan_geom::Box3;

use super::{COLOUR_FORMAT, DEPTH_FORMAT, INSTANCE_ATTRIBUTES, INSTANCE_STRIDE, SAMPLES};

/// The format of the counts.
pub(super) const SUM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;

/// The bytes of one corner of the face: the position as 3 x f32.
const CORNER_STRIDE: u64 = 12;

/// The corners of the face's two triangles.
const CORNERS: u32 = 6;

/// A plane that cuts the objects open. It keeps the side against the normal, all of it or a
/// slab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CutPlane {
    /// Points to the side that is cut away; need not be a unit vector.
    pub normal: DVec3,
    /// A point of the plane, in millimetres.
    pub at: DVec3,
    /// Keeps only this much under the plane, in millimetres; `None` keeps the whole side.
    pub slab_mm: Option<f64>,
    /// Draws what is cut away faintly.
    pub ghost: bool,
    /// The even `SceneItem::object` of the one object that is cut, with its supports; `None`
    /// cuts every object.
    pub of: Option<u32>,
}

/// The planes of a cut as a picture seen one way needs them.
pub(super) struct Planes {
    /// The unit normal.
    pub normal: DVec3,
    /// What the normal's product with a kept point is at most.
    pub upper: f64,
    /// What it is at least: far below everything without a slab.
    pub lower: f64,
    /// Whether the face to fill is the one at `lower`.
    pub under: bool,
    /// The plane of the face to fill.
    pub face: CutPlane,
}

impl CutPlane {
    /// The planes, for a camera whose eye is `toward_eye`: the eye's position and 1, or the
    /// direction to it and 0.
    pub(super) fn planes(&self, toward_eye: DVec4) -> Planes {
        let normal = self.normal.normalize();
        let upper = normal.dot(self.at);
        let lower = self
            .slab_mm
            .map_or(f64::from(f32::MIN), |slab| upper - slab);
        let under =
            self.slab_mm.is_some() && normal.dot(toward_eye.truncate()) < lower * toward_eye.w;
        let at = match self.slab_mm {
            Some(slab) if under => self.at - normal * slab,
            _ => self.at,
        };
        Planes {
            normal,
            upper,
            lower,
            under,
            face: CutPlane { at, ..*self },
        }
    }
}

/// The pipelines and the face of a cut.
pub(super) struct Cap {
    /// Draws mesh blocks into the counts.
    pub sum_pipeline: wgpu::RenderPipeline,
    /// Draws the face where the counts are above 0.
    face_pipeline: wgpu::RenderPipeline,
    /// The layout of the bind group through which the face reads the counts.
    sum_layout: wgpu::BindGroupLayout,
    /// The corners of the face.
    corners: wgpu::Buffer,
}

impl Cap {
    /// Builds the pipelines. `view_layout` is the layout of bind group 0, the view uniform,
    /// which `layout` holds alone, and `mesh` the module of the mesh shaders.
    pub(super) fn new(
        device: &wgpu::Device,
        view_layout: &wgpu::BindGroupLayout,
        layout: &wgpu::PipelineLayout,
        mesh: &wgpu::ShaderModule,
    ) -> Cap {
        let multisample = wgpu::MultisampleState {
            count: SAMPLES,
            ..wgpu::MultisampleState::default()
        };
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let sum_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cut sum"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: mesh,
                entry_point: Some("mesh_vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 12,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: INSTANCE_STRIDE,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &INSTANCE_ATTRIBUTES,
                    }),
                ],
            },
            fragment: Some(wgpu::FragmentState {
                module: mesh,
                entry_point: Some("sum_fs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SUM_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: add,
                        alpha: add,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            // Every surface counts, so there is no culling and no depth test.
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample,
            multiview_mask: None,
            cache: None,
        });
        let sum_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cut sum layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: true,
                },
                count: None,
            }],
        });
        let face_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cut face layout"),
            bind_group_layouts: &[Some(view_layout), Some(&sum_layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::include_wgsl!("cut.wgsl"));
        let face_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cut face"),
            layout: Some(&face_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("face_vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: CORNER_STRIDE,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("face_fs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(COLOUR_FORMAT.into())],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample,
            multiview_mask: None,
            cache: None,
        });
        let corners = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cut face corners"),
            size: u64::from(CORNERS) * CORNER_STRIDE,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Cap {
            sum_pipeline,
            face_pipeline,
            sum_layout,
            corners,
        }
    }

    /// The bind group through which the face reads the counts in `sum`.
    pub(super) fn bind(&self, device: &wgpu::Device, sum: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cut sum group"),
            layout: &self.sum_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(sum),
            }],
        })
    }

    /// Lays the face on `plane`, large enough to cover all of it that lies inside `around`, a
    /// box in world millimetres.
    pub(super) fn prepare(&self, queue: &wgpu::Queue, plane: &CutPlane, around: Box3) {
        let normal = plane.normal.normalize();
        let middle = around.centre();
        let middle = middle - normal * normal.dot(middle - plane.at);
        let half = around.size().length() / 2.0;
        let across = normal.any_orthonormal_vector();
        let (u, v) = (across * half, normal.cross(across) * half);
        let bytes: Vec<u8> = [-u - v, u - v, u + v, -u - v, u + v, v - u]
            .into_iter()
            .flat_map(|corner| (middle + corner).as_vec3().to_array())
            .flat_map(f32::to_ne_bytes)
            .collect();
        queue.write_buffer(&self.corners, 0, &bytes);
    }

    /// Draws the face into `pass`, whose bind group 0 holds the view uniform, where the counts
    /// behind `sum` are above 0.
    pub(super) fn paint(&self, pass: &mut wgpu::RenderPass<'_>, sum: &wgpu::BindGroup) {
        pass.set_pipeline(&self.face_pipeline);
        pass.set_bind_group(1, sum, &[]);
        pass.set_vertex_buffer(0, self.corners.slice(..));
        pass.draw(0..CORNERS, 0..1);
    }
}
