// SPDX-License-Identifier: AGPL-3.0-only
//! Drawing the 3D view into its own picture with 4x edge smoothing, and finding the objects under
//! its pixels.
//!
//! Meshes are drawn flat-shaded from blocks the caller builds on workers. The picture is redrawn
//! only when what it shows changes. Picking reads a second, hidden picture of object numbers and
//! depths, drawn when a pick is first asked for after a redraw.

mod blocks;
#[cfg(test)]
pub(crate) mod fixtures;
mod overlay;
mod pick;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use glam::{DAffine3, DMat4, DVec3, UVec2};
use vulcan_geom::Mesh;
use vulcan_geom::view::Projection;
use wgpu::util::DeviceExt;

#[cfg(feature = "profile")]
use crate::gpu_timer::GpuTimer;
use crate::screen::ScreenRect;
use crate::{Camera, GizmoDrawing};

pub use blocks::{MeshBlock, block_count, build_block};
pub use pick::PickHit;

use blocks::GpuBlock;
use overlay::Overlay;
use pick::Readback;

vulcan_prof::group!(RENDER, "render");

/// The GPU time of drawing the picture.
#[cfg(feature = "profile")]
static VIEW_PASS: vulcan_prof::Site = vulcan_prof::site!("gpu.view_pass");

/// The GPU time of drawing the picture of object numbers and depths.
#[cfg(feature = "profile")]
static PICK_PASS: vulcan_prof::Site = vulcan_prof::site!("gpu.pick_pass");

/// The format of the drawn picture. Its values are gamma-encoded.
const COLOUR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The format of the depth buffers.
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// The samples per pixel of the drawn picture.
const SAMPLES: u32 = 4;

/// The colour behind everything.
const BACKGROUND: [f32; 3] = [0.16, 0.17, 0.19];

/// The colour of a selected object.
const SELECTED_COLOUR: [f32; 3] = [0.95, 0.65, 0.20];

/// The bytes of the view uniform: the matrix, then three vectors of four floats.
const UNIFORM_SIZE: u64 = 112;

/// The bytes of one instance: the placement as 4 x 3 floats, the colour as 4 x u8, the object
/// number plus 1 as u32.
const INSTANCE_STRIDE: u64 = 56;

/// The attributes of an instance.
const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    1 => Float32x3, 2 => Float32x3, 3 => Float32x3, 4 => Float32x3, 5 => Unorm8x4, 6 => Uint32
];

/// One object of the scene.
#[derive(Clone, Debug)]
pub struct SceneItem {
    /// The number a pick answers with; below `u32::MAX`.
    pub object: u32,
    /// The object's mesh; nothing is drawn once it is dropped.
    pub mesh: Weak<Mesh>,
    /// Takes the mesh's coordinates to world coordinates, millimetres.
    pub placement: DAffine3,
    /// Red, green and blue in [0, 1].
    pub colour: [f32; 3],
    /// Drawn in the selection colour.
    pub selected: bool,
}

impl SceneItem {
    /// Whether both cover the same pixels under the same number.
    fn same_shape(&self, other: &SceneItem) -> bool {
        self.object == other.object
            && Weak::ptr_eq(&self.mesh, &other.mesh)
            && self.placement == other.placement
    }

    /// Whether both draw in the same colour.
    fn same_look(&self, other: &SceneItem) -> bool {
        self.colour == other.colour && self.selected == other.selected
    }
}

/// The blocks of one mesh that are on the graphics card.
struct MeshBuffers {
    /// The mesh. While this is held no other mesh takes its address, which keys the entry.
    mesh: Weak<Mesh>,
    /// Each block, once added.
    blocks: Vec<Option<GpuBlock>>,
}

/// What the picture was drawn from.
struct Drawn {
    camera: Camera,
    size: UVec2,
    items: Vec<SceneItem>,
    plate: DVec3,
    handles: GizmoDrawing,
}

/// The textures of one picture size.
struct Targets {
    /// The multisampled colour the view is drawn into.
    samples: wgpu::TextureView,
    /// The depth buffer of `samples`.
    depth: wgpu::TextureView,
    /// The finished picture.
    colour: wgpu::TextureView,
    /// The picture of object numbers and depths.
    picture: wgpu::Texture,
    /// The depth buffer of `picture`.
    picture_depth: wgpu::TextureView,
}

impl Targets {
    fn new(device: &wgpu::Device, size: UVec2) -> Targets {
        let texture = |label, format, sample_count, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size.x,
                    height: size.y,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let view = |texture: wgpu::Texture| texture.create_view(&Default::default());
        let target = wgpu::TextureUsages::RENDER_ATTACHMENT;
        Targets {
            samples: view(texture("view samples", COLOUR_FORMAT, SAMPLES, target)),
            depth: view(texture("view depth", DEPTH_FORMAT, SAMPLES, target)),
            colour: view(texture(
                "view picture",
                COLOUR_FORMAT,
                1,
                target | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            )),
            picture: texture(
                "pick picture",
                pick::FORMAT,
                1,
                target | wgpu::TextureUsages::COPY_SRC,
            ),
            picture_depth: view(texture("pick depth", DEPTH_FORMAT, 1, target)),
        }
    }
}

/// Draws the 3D view and picks from it.
pub struct ViewRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// Draws mesh blocks into the multisampled picture.
    shade_pipeline: wgpu::RenderPipeline,
    /// Draws mesh blocks into the picture of object numbers and depths.
    pick_pipeline: wgpu::RenderPipeline,
    /// The plate grid and the handles.
    overlay: Overlay,
    /// The view uniform of all pipelines.
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// The meshes on the graphics card, by address.
    meshes: HashMap<usize, MeshBuffers>,
    /// The textures, from the first draw on.
    targets: Option<Targets>,
    /// What the picture shows; `None` when it must be redrawn.
    drawn: Option<Drawn>,
    /// The blocks in view in the picture, each with its instance.
    blocks: Vec<(GpuBlock, u32)>,
    /// One instance per scene item of the picture.
    instances: Option<wgpu::Buffer>,
    /// Whether the picture of object numbers matches the drawn one.
    pick_fresh: bool,
    /// The pick not yet answered.
    pick: Option<Readback>,
    /// The GPU times of the passes, when the device can write timestamps.
    #[cfg(feature = "profile")]
    timer: Option<GpuTimer>,
}

impl std::fmt::Debug for ViewRenderer {
    /// Writes the type name only; GPU handles carry no useful text.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewRenderer").finish_non_exhaustive()
    }
}

/// The instance bytes of `item`.
fn push_instance(bytes: &mut Vec<u8>, item: &SceneItem) {
    let placement = item.placement;
    for column in [
        placement.matrix3.x_axis,
        placement.matrix3.y_axis,
        placement.matrix3.z_axis,
        placement.translation,
    ] {
        for value in column.as_vec3().to_array() {
            bytes.extend_from_slice(&value.to_ne_bytes());
        }
    }
    let base = if item.selected {
        SELECTED_COLOUR
    } else {
        item.colour
    };
    let [r, g, b] = base.map(|c| (c * 255.0).round() as u8);
    bytes.extend_from_slice(&[r, g, b, 255]);
    bytes.extend_from_slice(&(item.object + 1).to_ne_bytes());
}

/// The view uniform of `camera`, whose clip matrix is `to_clip`.
fn uniform_bytes(camera: &Camera, to_clip: &DMat4) -> Vec<u8> {
    let forward = camera.axes().0;
    let toward_eye = match camera.projection {
        Projection::Perspective { .. } => camera.eye.extend(1.0),
        Projection::Orthographic { .. } => (-forward).extend(0.0),
    };
    let mut values = to_clip.as_mat4().to_cols_array().to_vec();
    values.extend(toward_eye.as_vec4().to_array());
    values.extend(camera.eye.extend(0.0).as_vec4().to_array());
    values.extend(forward.extend(0.0).as_vec4().to_array());
    values.into_iter().flat_map(f32::to_ne_bytes).collect()
}

/// Draws `blocks` with `pipeline` into `pass`, whose bind group 0 holds the view uniform.
fn paint_blocks(
    pass: &mut wgpu::RenderPass<'_>,
    pipeline: &wgpu::RenderPipeline,
    instances: Option<&wgpu::Buffer>,
    blocks: &[(GpuBlock, u32)],
) {
    let Some(instances) = instances else {
        return;
    };
    pass.set_pipeline(pipeline);
    pass.set_vertex_buffer(1, instances.slice(..));
    for (block, instance) in blocks {
        pass.set_vertex_buffer(0, block.corners.slice(..));
        pass.set_index_buffer(block.triangles.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..block.indices, 0, *instance..*instance + 1);
    }
}

/// A colour attachment that is cleared to `clear`.
fn cleared<'a>(
    view: &'a wgpu::TextureView,
    resolve_target: Option<&'a wgpu::TextureView>,
    clear: wgpu::Color,
) -> Option<wgpu::RenderPassColorAttachment<'a>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(clear),
            store: wgpu::StoreOp::Store,
        },
    })
}

/// A depth attachment that is cleared to the far plane.
fn cleared_depth(view: &wgpu::TextureView) -> wgpu::RenderPassDepthStencilAttachment<'_> {
    wgpu::RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(wgpu::Operations {
            load: wgpu::LoadOp::Clear(1.0),
            store: wgpu::StoreOp::Discard,
        }),
        stencil_ops: None,
    }
}

impl ViewRenderer {
    /// A renderer on `device`, with no meshes yet. A profiling build times its passes on the GPU
    /// when `device` has the features `gpu_timer::timer_features` names, and tells the scope
    /// recorder whether it does.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        #[cfg(feature = "profile")]
        let timer = {
            let timer = GpuTimer::new(device, queue);
            vulcan_prof::set_gpu_timing(match timer {
                Some(_) => vulcan_prof::GpuTiming::Yes,
                None => vulcan_prof::GpuTiming::Unavailable,
            });
            timer
        };
        let module = device.create_shader_module(wgpu::include_wgsl!("gpu/mesh.wgsl"));
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("view layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(UNIFORM_SIZE),
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("view pipeline layout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let make = |label, fragment, format: wgpu::TextureFormat, samples| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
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
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(format.into())],
                }),
                // Meshes may be open or turned inside out, so both sides are drawn.
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: samples,
                    ..wgpu::MultisampleState::default()
                },
                multiview_mask: None,
                cache: None,
            })
        };
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("view uniform"),
            contents: &[0u8; UNIFORM_SIZE as usize],
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view uniform group"),
            layout: &bind_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        ViewRenderer {
            device: device.clone(),
            queue: queue.clone(),
            shade_pipeline: make("view meshes", "shade_fs", COLOUR_FORMAT, SAMPLES),
            pick_pipeline: make("view pick", "pick_fs", pick::FORMAT, 1),
            overlay: Overlay::new(device, &layout, COLOUR_FORMAT, DEPTH_FORMAT, SAMPLES),
            uniform,
            bind_group,
            meshes: HashMap::new(),
            targets: None,
            drawn: None,
            blocks: Vec::new(),
            instances: None,
            pick_fresh: false,
            pick: None,
            #[cfg(feature = "profile")]
            timer,
        }
    }

    /// The blocks of the meshes of `items` that have not been added, each once.
    pub fn missing_blocks(&self, items: &[SceneItem]) -> Vec<(Arc<Mesh>, usize)> {
        let mut seen = HashSet::new();
        let mut missing = Vec::new();
        for mesh in items.iter().filter_map(|item| item.mesh.upgrade()) {
            if !seen.insert(Arc::as_ptr(&mesh).addr()) {
                continue;
            }
            let held = self.meshes.get(&Arc::as_ptr(&mesh).addr());
            for index in 0..block_count(&mesh) {
                if held.is_none_or(|held| held.blocks[index].is_none()) {
                    missing.push((Arc::clone(&mesh), index));
                }
            }
        }
        missing
    }

    /// Puts `block`, built as block `index` of `mesh`, on the graphics card.
    pub fn add_block(&mut self, mesh: &Arc<Mesh>, index: usize, block: MeshBlock) {
        vulcan_prof::scope!(RENDER, "render.add_block");
        let held = self
            .meshes
            .entry(Arc::as_ptr(mesh).addr())
            .or_insert_with(|| MeshBuffers {
                mesh: Arc::downgrade(mesh),
                blocks: vec![None; block_count(mesh)],
            });
        held.blocks[index] = Some(GpuBlock::new(&self.device, &block));
        self.drawn = None;
    }

    /// The picture, `size` pixels, of `items` seen by `camera`, with the grid of a plate of
    /// `plate` millimetres (width along x, depth along y, on z = 0) and `handles` over it all.
    /// It is redrawn only when one of these, or the blocks held, has changed. Its format is
    /// `Rgba8Unorm`; the view is a new one after `size` changes.
    pub fn draw(
        &mut self,
        camera: &Camera,
        size: [u32; 2],
        items: &[SceneItem],
        plate: DVec3,
        handles: &GizmoDrawing,
    ) -> &wgpu::TextureView {
        let size = UVec2::from(size).max(UVec2::ONE);
        let held = self.meshes.len();
        self.meshes.retain(|_, held| held.mesh.strong_count() > 0);
        let same_shapes = self.meshes.len() == held
            && self.drawn.as_ref().is_some_and(|drawn| {
                drawn.camera == *camera
                    && drawn.size == size
                    && drawn.items.len() == items.len()
                    && drawn.items.iter().zip(items).all(|(a, b)| a.same_shape(b))
            });
        let unchanged = same_shapes
            && self.drawn.as_ref().is_some_and(|drawn| {
                drawn.plate == plate
                    && drawn.handles == *handles
                    && drawn.items.iter().zip(items).all(|(a, b)| a.same_look(b))
            });
        if !unchanged {
            // Colours, the plate and the handles are not in the picture of object numbers.
            self.pick_fresh &= same_shapes;
            self.redraw(Drawn {
                camera: *camera,
                size,
                items: items.to_vec(),
                plate,
                handles: handles.clone(),
            });
        }
        &self.targets.as_ref().expect("set by the first draw").colour
    }

    fn redraw(&mut self, drawn: Drawn) {
        vulcan_prof::scope!(RENDER, "render.draw");
        let size = drawn.size;
        if self
            .targets
            .as_ref()
            .is_none_or(|t| UVec2::new(t.picture.width(), t.picture.height()) != size)
        {
            self.targets = Some(Targets::new(&self.device, size));
        }
        let aspect = f64::from(size.x) / f64::from(size.y);
        let to_clip = drawn.camera.projection(aspect) * drawn.camera.view();
        self.queue
            .write_buffer(&self.uniform, 0, &uniform_bytes(&drawn.camera, &to_clip));
        self.overlay
            .prepare(&self.device, drawn.plate, &drawn.handles);
        self.blocks.clear();
        let mut instances = Vec::new();
        for (instance, item) in drawn.items.iter().enumerate() {
            push_instance(&mut instances, item);
            let Some(held) = self.meshes.get(&item.mesh.as_ptr().addr()) else {
                continue;
            };
            let to_clip = to_clip * DMat4::from(item.placement);
            for block in held.blocks.iter().flatten() {
                if block.in_view(&to_clip) {
                    self.blocks.push((block.clone(), instance as u32));
                }
            }
        }
        self.instances = (!instances.is_empty()).then(|| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("view instances"),
                    contents: &instances,
                    usage: wgpu::BufferUsages::VERTEX,
                })
        });
        let targets = self.targets.as_ref().expect("set above");
        let [r, g, b] = BACKGROUND.map(f64::from);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("view pass"),
                color_attachments: &[cleared(
                    &targets.samples,
                    Some(&targets.colour),
                    wgpu::Color { r, g, b, a: 1.0 },
                )],
                depth_stencil_attachment: Some(cleared_depth(&targets.depth)),
                ..Default::default()
            });
            #[cfg(feature = "profile")]
            let scope = self
                .timer
                .as_ref()
                .map(|timer| timer.scope(&mut pass, &VIEW_PASS));
            pass.set_bind_group(0, &self.bind_group, &[]);
            paint_blocks(
                &mut pass,
                &self.shade_pipeline,
                self.instances.as_ref(),
                &self.blocks,
            );
            self.overlay.paint(&mut pass);
            #[cfg(feature = "profile")]
            if let Some(scope) = scope {
                scope.end(&mut pass);
            }
        }
        #[cfg(feature = "profile")]
        if let Some(timer) = &self.timer {
            timer.begin_frame(&mut encoder);
        }
        self.queue.submit([encoder.finish()]);
        self.drawn = Some(drawn);
    }

    /// Records the GPU times that have been read back.
    #[cfg(feature = "profile")]
    fn record_gpu_times(&self) {
        if let Some(timer) = &self.timer {
            // A failed poll means a lost device, which leaves nothing to record.
            let _ = self.device.poll(wgpu::PollType::Poll);
            // With no scope open since the last resolve, this adds no commands to the encoder.
            timer.begin_frame(&mut self.device.create_command_encoder(&Default::default()));
        }
    }

    /// Asks which objects of the last drawn picture are seen in `pixels`, a rectangle in its
    /// pixels from the top-left corner; a rectangle of no size is the one pixel it lies in.
    /// [`ViewRenderer::take_pick`] gives the answer. A new request replaces one not yet
    /// answered. Before the first draw there is nothing to ask about and nothing happens.
    pub fn request_pick(&mut self, pixels: ScreenRect) {
        vulcan_prof::scope!(RENDER, "render.pick");
        let (Some(targets), Some(drawn)) = (&self.targets, &self.drawn) else {
            return;
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        if !self.pick_fresh {
            let view = targets.picture.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("pick pass"),
                color_attachments: &[cleared(&view, None, wgpu::Color::TRANSPARENT)],
                depth_stencil_attachment: Some(cleared_depth(&targets.picture_depth)),
                ..Default::default()
            });
            #[cfg(feature = "profile")]
            let scope = self
                .timer
                .as_ref()
                .map(|timer| timer.scope(&mut pass, &PICK_PASS));
            pass.set_bind_group(0, &self.bind_group, &[]);
            paint_blocks(
                &mut pass,
                &self.pick_pipeline,
                self.instances.as_ref(),
                &self.blocks,
            );
            #[cfg(feature = "profile")]
            if let Some(scope) = scope {
                scope.end(&mut pass);
            }
            self.pick_fresh = true;
        }
        #[cfg(feature = "profile")]
        if let Some(timer) = &self.timer {
            timer.begin_frame(&mut encoder);
        }
        self.pick = Some(Readback::start(
            &self.device,
            &self.queue,
            encoder,
            &targets.picture,
            drawn.camera,
            pixels,
        ));
    }

    /// The answer to the last request, once: one hit per object in the rectangle, each at its
    /// pixel nearest the rectangle's centre, nearest object first. `None` while the graphics
    /// card has not answered, or with nothing asked. Call it each frame until it answers.
    pub fn take_pick(&mut self) -> Option<Vec<PickHit>> {
        #[cfg(feature = "profile")]
        self.record_gpu_times();
        self.pick.as_ref()?;
        // A failed poll means a lost device, which the mapping result reports.
        let _ = self.device.poll(wgpu::PollType::Poll);
        self.pick.take_if(|pick| pick.ready()).map(Readback::hits)
    }
}
