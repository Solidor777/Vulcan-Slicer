// SPDX-License-Identifier: AGPL-3.0-only
//! Drawing the 3D view into its own picture with 4x edge smoothing, and finding the objects under
//! its pixels.
//!
//! Meshes are drawn flat-shaded from blocks the caller builds on workers. The picture is redrawn
//! only when what it shows changes. Picking reads a second, hidden picture of object numbers and
//! depths, drawn when a pick is first asked for after a redraw.
//!
//! The meshes on the graphics card are kept up to a limit of memory. Those in view always stay;
//! the others go, the least recently drawn first, once all together pass the limit.

mod blocks;
mod cut;
#[cfg(test)]
pub(crate) mod fixtures;
mod overlay;
mod pick;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use glam::{DAffine3, DMat4, DVec3, UVec2};
use vulcan_geom::view::Projection;
use vulcan_geom::{Box3, Mesh};
use wgpu::util::DeviceExt;

#[cfg(feature = "profile")]
use crate::gpu_timer::GpuTimer;
use crate::screen::ScreenRect;
use crate::{Camera, GizmoDrawing};

pub use blocks::{MeshBlock, block_count, build_block};
pub use cut::CutPlane;
pub use pick::PickHit;

use blocks::GpuBlock;
use cut::Cap;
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

/// The bytes of the view uniform: the matrix, then five vectors of four floats.
const UNIFORM_SIZE: u64 = 144;

/// The graphics memory, in bytes, the meshes of a view may fill before those out of view go.
pub const MESH_MEMORY_BYTES: u64 = 1 << 30;

/// The bytes of one instance: the placement as 4 x 3 floats, the colour as 4 x u8, the object
/// number plus 1 as u32.
const INSTANCE_STRIDE: u64 = 56;

/// The attributes of an instance.
const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    1 => Float32x3, 2 => Float32x3, 3 => Float32x3, 4 => Float32x3, 5 => Unorm8x4, 6 => Uint32
];

/// How an item is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ItemKind {
    /// An object: it covers what lies behind it, is picked and is filled where a cut opens it.
    #[default]
    Solid,
    /// A mesh that lies on faces of solids and is drawn over them, such as a highlight. A pick
    /// and a cut leave it out.
    Marking,
    /// A mesh that shows what is not there yet, half see-through. A pick and a cut leave it out.
    Ghost,
    /// An object drawn half see-through, such as one that only shapes another. It is picked, and
    /// a cut opens it without a face.
    Faint,
}

/// The share of its colour a dimmed item keeps.
const DIMMED_SHARE: f32 = 0.55;

/// How opaque a ghost is, of 255.
const GHOST_OPACITY: u8 = 128;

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
    /// Drawn darker, as what is being worked out anew.
    pub dimmed: bool,
    /// How it is drawn.
    pub kind: ItemKind,
}

impl SceneItem {
    /// Whether both cover the same pixels under the same number.
    fn same_shape(&self, other: &SceneItem) -> bool {
        self.object == other.object
            && Weak::ptr_eq(&self.mesh, &other.mesh)
            && self.placement == other.placement
            && self.kind == other.kind
    }

    /// Whether both draw in the same colour.
    fn same_look(&self, other: &SceneItem) -> bool {
        self.colour == other.colour
            && self.selected == other.selected
            && self.dimmed == other.dimmed
    }
}

/// What one picture shows.
#[derive(Clone, Copy, Debug)]
pub struct Scene<'a> {
    /// The objects.
    pub items: &'a [SceneItem],
    /// The plate's width along x, depth along y and height along z, in millimetres. The plate
    /// lies on z = 0 with a corner at the origin.
    pub plate: DVec3,
    /// The handles, drawn over everything.
    pub handles: &'a GizmoDrawing,
    /// Where the objects are cut open, if they are.
    pub cut: Option<CutPlane>,
    /// Draws what lies outside the build volume in red with stripes.
    pub mark_outside: bool,
}

/// The blocks of one mesh that are on the graphics card.
struct MeshBuffers {
    /// The mesh. While this is held no other mesh takes its address, which keys the entry.
    mesh: Weak<Mesh>,
    /// Each block, once added.
    blocks: Vec<Option<GpuBlock>>,
    /// The number of the redraw that last had the mesh in view; 0 for never.
    drawn_at: u64,
    /// The mesh's box, in its own coordinates, while its blocks are gone for lack of memory.
    /// They are not asked for again until the box is in view.
    gone: Option<Box3>,
}

impl MeshBuffers {
    /// The box around the blocks held, in the mesh's coordinates.
    fn bounds(&self) -> Option<Box3> {
        self.blocks
            .iter()
            .flatten()
            .map(|block| block.bounds)
            .reduce(Box3::union)
    }

    /// The graphics memory the blocks held fill, in bytes.
    fn bytes(&self) -> u64 {
        self.blocks
            .iter()
            .flatten()
            .map(|block| block.corners.size() + block.triangles.size())
            .sum()
    }
}

/// What the picture was drawn from.
struct Drawn {
    camera: Camera,
    size: UVec2,
    items: Vec<SceneItem>,
    plate: DVec3,
    handles: GizmoDrawing,
    cut: Option<CutPlane>,
    mark_outside: bool,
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
    /// The counts of surfaces a cut leaves, one per sample of `samples`.
    sum: wgpu::TextureView,
    /// Lets the cap read `sum`.
    sum_group: wgpu::BindGroup,
}

impl Targets {
    fn new(device: &wgpu::Device, size: UVec2, cap: &Cap) -> Targets {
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
        let sum = view(texture(
            "cut sum",
            cut::SUM_FORMAT,
            SAMPLES,
            target | wgpu::TextureUsages::TEXTURE_BINDING,
        ));
        Targets {
            sum_group: cap.bind(device, &sum),
            sum,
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
    /// Draws the blocks of markings over the faces they lie on.
    marking_pipeline: wgpu::RenderPipeline,
    /// Blends the blocks of ghosts into the picture.
    ghost_pipeline: wgpu::RenderPipeline,
    /// Draws mesh blocks into the picture of object numbers and depths.
    pick_pipeline: wgpu::RenderPipeline,
    /// The plate grid and the handles.
    overlay: Overlay,
    /// The flat face where the objects are cut open.
    cap: Cap,
    /// The bytes of graphics memory past which meshes out of view go.
    memory_bytes: u64,
    /// How often the picture has been redrawn.
    redraws: u64,
    /// The view uniform of all pipelines.
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// The meshes on the graphics card, by address.
    meshes: HashMap<usize, MeshBuffers>,
    /// The textures, from the first draw on.
    targets: Option<Targets>,
    /// What the picture shows; `None` when it must be redrawn.
    drawn: Option<Drawn>,
    /// The blocks of solids in view in the picture, each with its instance.
    blocks: Vec<(GpuBlock, u32)>,
    /// Those of markings.
    markings: Vec<(GpuBlock, u32)>,
    /// Those of ghosts.
    ghosts: Vec<(GpuBlock, u32)>,
    /// Those of faint objects.
    faint: Vec<(GpuBlock, u32)>,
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

/// The dots of `view`, a drawn picture, as red, green, blue and opacity, row by row from the top.
fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, view: &wgpu::TextureView) -> Vec<u8> {
    let size = view.texture().size();
    let row = (size.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("picture readback"),
        size: u64::from(row) * u64::from(size.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        view.texture().as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |result| {
        result.expect("the picture is read back");
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the graphics card answers");
    let data = buffer.get_mapped_range(..).expect("mapped above");
    data.chunks(row as usize)
        .flat_map(|line| &line[..size.width as usize * 4])
        .copied()
        .collect()
}

/// `scene` seen by `camera`, drawn once: `size` dots of red, green, blue and opacity, row by row
/// from the top. It builds the blocks of the meshes itself and waits for the graphics card, so it
/// belongs on a worker.
pub fn picture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    camera: &Camera,
    size: [u32; 2],
    scene: &Scene<'_>,
) -> Vec<u8> {
    let mut renderer = ViewRenderer::new(device, queue, u64::MAX);
    for (mesh, index) in renderer.missing_blocks(scene.items) {
        renderer.add_block(&mesh, index, build_block(&mesh, index));
    }
    let view = renderer.draw(camera, size, scene);
    read_back(device, queue, view)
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
    let share = if item.dimmed { DIMMED_SHARE } else { 1.0 };
    let [r, g, b] = base.map(|c| (c * share * 255.0).round() as u8);
    let opacity = match item.kind {
        ItemKind::Ghost | ItemKind::Faint => GHOST_OPACITY,
        ItemKind::Solid | ItemKind::Marking => 255,
    };
    bytes.extend_from_slice(&[r, g, b, opacity]);
    bytes.extend_from_slice(&(item.object + 1).to_ne_bytes());
}

/// The view uniform of `camera`, whose clip matrix is `to_clip`.
fn uniform_bytes(camera: &Camera, to_clip: &DMat4, drawn: &Drawn) -> Vec<u8> {
    let forward = camera.axes().0;
    let toward_eye = match camera.projection {
        Projection::Perspective { .. } => camera.eye.extend(1.0),
        Projection::Orthographic { .. } => (-forward).extend(0.0),
    };
    let mut values = to_clip.as_mat4().to_cols_array().to_vec();
    values.extend(toward_eye.as_vec4().to_array());
    values.extend(camera.eye.extend(0.0).as_vec4().to_array());
    values.extend(forward.extend(0.0).as_vec4().to_array());
    let mark = if drawn.mark_outside { 1.0 } else { 0.0 };
    values.extend(drawn.plate.extend(mark).as_vec4().to_array());
    // Without a cut, no point is beyond a plane of no direction.
    let plane = drawn.cut.map_or(Default::default(), |cut| {
        let normal = cut.normal.normalize();
        normal.extend(normal.dot(cut.at))
    });
    values.extend(plane.as_vec4().to_array());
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
    /// A renderer on `device`, with no meshes yet, whose meshes out of view go once all
    /// together fill more than `memory_bytes` of graphics memory. A profiling build times its passes on the GPU
    /// when `device` has the features `gpu_timer::timer_features` names, and tells the scope
    /// recorder whether it does.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, memory_bytes: u64) -> Self {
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
        let make = |label, fragment, format: wgpu::TextureFormat, samples, kind| {
            // A marking has the depth of the face it lies on, and a ghost hides nothing.
            let (depth_compare, depth_write, blend) = match kind {
                ItemKind::Solid => (wgpu::CompareFunction::Less, true, None),
                ItemKind::Marking => (wgpu::CompareFunction::LessEqual, true, None),
                ItemKind::Ghost | ItemKind::Faint => (
                    wgpu::CompareFunction::Less,
                    false,
                    Some(wgpu::BlendState::ALPHA_BLENDING),
                ),
            };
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
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                // Meshes may be open or turned inside out, so both sides are drawn.
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(depth_compare),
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
            shade_pipeline: make(
                "view meshes",
                "shade_fs",
                COLOUR_FORMAT,
                SAMPLES,
                ItemKind::Solid,
            ),
            marking_pipeline: make(
                "view markings",
                "marking_fs",
                COLOUR_FORMAT,
                SAMPLES,
                ItemKind::Marking,
            ),
            ghost_pipeline: make(
                "view ghosts",
                "shade_fs",
                COLOUR_FORMAT,
                SAMPLES,
                ItemKind::Ghost,
            ),
            pick_pipeline: make("view pick", "pick_fs", pick::FORMAT, 1, ItemKind::Solid),
            overlay: Overlay::new(device, &layout, COLOUR_FORMAT, DEPTH_FORMAT, SAMPLES),
            cap: Cap::new(device, &bind_layout, &layout, &module),
            memory_bytes,
            redraws: 0,
            uniform,
            bind_group,
            meshes: HashMap::new(),
            targets: None,
            drawn: None,
            blocks: Vec::new(),
            markings: Vec::new(),
            ghosts: Vec::new(),
            faint: Vec::new(),
            instances: None,
            pick_fresh: false,
            pick: None,
            #[cfg(feature = "profile")]
            timer,
        }
    }

    /// The blocks of the meshes of `items` that have not been added, each once. A mesh that
    /// went for lack of memory is listed again once a picture has it in view.
    pub fn missing_blocks(&self, items: &[SceneItem]) -> Vec<(Arc<Mesh>, usize)> {
        let mut seen = HashSet::new();
        let mut missing = Vec::new();
        for mesh in items.iter().filter_map(|item| item.mesh.upgrade()) {
            if !seen.insert(Arc::as_ptr(&mesh).addr()) {
                continue;
            }
            let held = self.meshes.get(&Arc::as_ptr(&mesh).addr());
            if held.is_some_and(|held| held.gone.is_some()) {
                continue;
            }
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
                drawn_at: 0,
                gone: None,
            });
        held.blocks[index] = Some(GpuBlock::new(&self.device, &block));
        self.drawn = None;
    }

    /// The picture, `size` pixels, of `scene` seen by `camera`: its objects, cut open where
    /// it says, the grid of its plate and its handles over it all. It is redrawn only when one
    /// of these, or the blocks held, has changed. Its format is `Rgba8Unorm`; the view is a new
    /// one after `size` changes.
    pub fn draw(
        &mut self,
        camera: &Camera,
        size: [u32; 2],
        scene: &Scene<'_>,
    ) -> &wgpu::TextureView {
        let Scene {
            items,
            plate,
            handles,
            cut,
            mark_outside,
        } = *scene;
        let size = UVec2::from(size).max(UVec2::ONE);
        let held = self.meshes.len();
        self.meshes.retain(|_, held| held.mesh.strong_count() > 0);
        let same_shapes = self.meshes.len() == held
            && self.drawn.as_ref().is_some_and(|drawn| {
                drawn.camera == *camera
                    && drawn.size == size
                    && drawn.cut == cut
                    && drawn.items.len() == items.len()
                    && drawn.items.iter().zip(items).all(|(a, b)| a.same_shape(b))
            });
        let unchanged = same_shapes
            && self.drawn.as_ref().is_some_and(|drawn| {
                drawn.plate == plate
                    && drawn.mark_outside == mark_outside
                    && drawn.handles == *handles
                    && drawn.items.iter().zip(items).all(|(a, b)| a.same_look(b))
            });
        if !unchanged {
            // Colours, the marking, the plate and the handles are not in the picture of object numbers.
            self.pick_fresh &= same_shapes;
            self.redraw(Drawn {
                camera: *camera,
                size,
                items: items.to_vec(),
                plate,
                handles: handles.clone(),
                cut,
                mark_outside,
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
            self.targets = Some(Targets::new(&self.device, size, &self.cap));
        }
        let aspect = f64::from(size.x) / f64::from(size.y);
        let to_clip = drawn.camera.projection(aspect) * drawn.camera.view();
        self.queue.write_buffer(
            &self.uniform,
            0,
            &uniform_bytes(&drawn.camera, &to_clip, &drawn),
        );
        self.overlay
            .prepare(&self.device, drawn.plate, &drawn.handles);
        self.blocks.clear();
        self.markings.clear();
        self.ghosts.clear();
        self.faint.clear();
        self.redraws += 1;
        // The box around the objects, in world millimetres.
        let mut around: Option<Box3> = None;
        let mut instances = Vec::new();
        for (instance, item) in drawn.items.iter().enumerate() {
            push_instance(&mut instances, item);
            let Some(held) = self.meshes.get_mut(&item.mesh.as_ptr().addr()) else {
                continue;
            };
            let to_clip = to_clip * DMat4::from(item.placement);
            if let Some(bounds) = held.gone {
                if blocks::in_view(&bounds, &to_clip) {
                    held.gone = None;
                    held.drawn_at = self.redraws;
                }
                continue;
            }
            let list = match item.kind {
                ItemKind::Solid => &mut self.blocks,
                ItemKind::Marking => &mut self.markings,
                ItemKind::Ghost => &mut self.ghosts,
                ItemKind::Faint => &mut self.faint,
            };
            for block in held.blocks.iter().flatten() {
                if blocks::in_view(&block.bounds, &to_clip) {
                    list.push((block.clone(), instance as u32));
                    held.drawn_at = self.redraws;
                }
            }
            if let Some(bounds) = held.bounds() {
                let corners = bounds.corners();
                let placed = corners.map(|corner| item.placement.transform_point3(corner));
                around = Box3::of(placed)
                    .into_iter()
                    .chain(around)
                    .reduce(Box3::union);
            }
        }
        self.free_memory();
        let cap = drawn.cut.zip(around);
        if let Some((plane, around)) = cap {
            self.cap.prepare(&self.queue, &plane, around);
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
        if cap.is_some() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cut sum pass"),
                color_attachments: &[cleared(&targets.sum, None, wgpu::Color::TRANSPARENT)],
                ..Default::default()
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            paint_blocks(
                &mut pass,
                &self.cap.sum_pipeline,
                self.instances.as_ref(),
                &self.blocks,
            );
        }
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
            paint_blocks(
                &mut pass,
                &self.marking_pipeline,
                self.instances.as_ref(),
                &self.markings,
            );
            if cap.is_some() {
                self.cap.paint(&mut pass, &targets.sum_group);
            }
            self.overlay.paint(&mut pass);
            // The overlay binds its own groups, and a ghost lies over the grid it hides in part.
            pass.set_bind_group(0, &self.bind_group, &[]);
            paint_blocks(
                &mut pass,
                &self.ghost_pipeline,
                self.instances.as_ref(),
                &self.ghosts,
            );
            paint_blocks(
                &mut pass,
                &self.ghost_pipeline,
                self.instances.as_ref(),
                &self.faint,
            );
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

    /// Drops the blocks of meshes the last redraw did not have in view, the least recently
    /// drawn first, while all blocks together fill more than the limit. Only whole meshes go.
    fn free_memory(&mut self) {
        let mut held: u64 = self.meshes.values().map(MeshBuffers::bytes).sum();
        if held <= self.memory_bytes {
            return;
        }
        let mut unseen: Vec<&mut MeshBuffers> = self
            .meshes
            .values_mut()
            .filter(|mesh| mesh.drawn_at < self.redraws && mesh.blocks.iter().all(Option::is_some))
            .collect();
        unseen.sort_by_key(|mesh| mesh.drawn_at);
        for mesh in unseen {
            if held <= self.memory_bytes {
                break;
            }
            held -= mesh.bytes();
            mesh.gone = mesh.bounds();
            mesh.blocks.fill(None);
        }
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
            paint_blocks(
                &mut pass,
                &self.pick_pipeline,
                self.instances.as_ref(),
                &self.faint,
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
