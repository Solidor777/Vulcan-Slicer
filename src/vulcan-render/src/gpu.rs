// SPDX-License-Identifier: AGPL-3.0-only
//! Drawing the 3D view into its own picture with 4x edge smoothing, and finding the objects under
//! its pixels.
//!
//! Meshes are drawn flat-shaded from blocks the caller builds on workers, solid, as glass or as
//! edges ([`Look`]). The picture is redrawn only when what it shows changes. Picking reads a second,
//! hidden picture of object numbers and depths, drawn when a pick is first asked for after a
//! redraw.
//!
//! The meshes on the graphics card are kept up to a limit of memory. Those in view always stay;
//! the others go, the least recently drawn first, once all together pass the limit.

mod blocks;
mod colours;
mod cut;
#[cfg(test)]
pub(crate) mod fixtures;
mod overlay;
mod pick;
#[cfg(test)]
mod tests;
mod wire;
mod xray;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use glam::{DAffine3, DMat4, DVec3, DVec4, UVec2};
use vulcan_geom::view::Projection;
use vulcan_geom::{Box3, Mesh};
use wgpu::util::DeviceExt;

#[cfg(feature = "profile")]
use crate::gpu_timer::GpuTimer;
use crate::screen::ScreenRect;
use crate::{Camera, GizmoDrawing, Palette, Rgb};

pub use blocks::{MeshBlock, block_count, build_block};
pub use colours::{Colours, Detail, LayerColours, PartColours, UndersideColours};
pub use cut::CutPlane;
pub use pick::PickHit;
pub use wire::{WireBlock, build_wire};

use blocks::GpuBlock;
use colours::LayerTable;
use cut::Cap;
use overlay::Overlay;
use pick::Readback;
use wire::Wire;
use xray::Xray;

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

/// The bytes of the view uniform: the matrix, then twelve vectors of four floats.
const UNIFORM_SIZE: u64 = 352;

/// The graphics memory, in bytes, the meshes of a view may fill before those out of view go.
pub const MESH_MEMORY_BYTES: u64 = 1 << 30;

/// The bytes of one instance: the placement as 4 x 3 floats, the colour as 4 x u8, the object
/// number plus 1 as u32 and the flags below as u32.
const INSTANCE_STRIDE: u64 = 60;

/// The flags of an instance.
const HOLDS_SUPPORTS: u32 = 1;
const IS_SELECTED: u32 = 2;
const IS_DIMMED: u32 = 4;
const IS_SUPPORTED: u32 = 8;
const IS_UNCUT: u32 = 16;

/// How far toward the eye a finding is drawn: enough to pass the face it lies on, far less than
/// the thickness of any wall.
const FINDING_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: -16,
    slope_scale: -1.0,
    clamp: 0.0,
};

/// The attributes of an instance.
const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
    1 => Float32x3, 2 => Float32x3, 3 => Float32x3, 4 => Float32x3, 5 => Unorm8x4, 6 => Uint32,
    7 => Uint32
];

/// How the solid objects of a picture are drawn. What a pick answers is that of the solid look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    /// Opaque, each surface hiding what lies behind it.
    #[default]
    Solid,
    /// Glass: every surface is see-through, so that what is inside shows.
    Xray,
    /// The edges of the triangles, [`Scene::wire_px`] wide, and nothing between them. A block
    /// whose edges are not yet added is drawn solid.
    Wire,
}

/// Where the light on the meshes comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Light {
    /// From the camera.
    #[default]
    Camera,
    /// From the upper left front, and weakly from behind, wherever the camera is.
    Studio,
    /// No shading: every face shows its colour as it is.
    Flat,
}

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
    /// A mesh that shows where something was found. It is drawn in full where nothing hides it
    /// and faint through what does. A pick leaves it out.
    Finding,
}

/// The `SceneItem::object` of a faint item that a pick passes over, so that it keeps nothing
/// behind it from being picked.
pub const UNPICKED: u32 = u32::MAX - 1;

/// The share of its colour a dimmed item keeps.
const DIMMED_SHARE: f32 = 0.55;

/// How opaque a ghost is, of 255.
const GHOST_OPACITY: u8 = 128;

/// One object of the scene.
#[derive(Clone, Debug)]
pub struct SceneItem {
    /// The number a pick answers with; below `u32::MAX`. An object has an even number, and its
    /// supports have that number or the next one.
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
    /// Holds supports, which x-ray draws denser than models.
    pub support: bool,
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
            && self.support == other.support
    }
}

/// What one picture shows.
#[derive(Clone, Debug)]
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
    /// How the solid objects are drawn.
    pub look: Look,
    /// Where the light comes from.
    pub light: Light,
    /// What colours the solid objects.
    pub colours: Colours,
    /// The width of the lines of [`Look::Wire`], in pixels of the picture.
    pub wire_px: f32,
    /// The colours of everything that is not an object's own.
    pub palette: Palette,
}

/// The blocks of one mesh that are on the graphics card.
struct MeshBuffers {
    /// The mesh. While this is held no other mesh takes its address, which keys the entry.
    mesh: Weak<Mesh>,
    /// Each block, once added.
    blocks: Vec<Option<GpuBlock>>,
    /// For each block, the corners of its triangles one after another, once added; given back by
    /// the first redraw of another look.
    wire: Vec<Option<wgpu::Buffer>>,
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
            .chain(self.wire.iter().flatten().map(wgpu::Buffer::size))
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
    look: Look,
    light: Light,
    colours: Colours,
    wire_px: f32,
    palette: Palette,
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
    /// Draws the blocks of findings where nothing hides them.
    finding_pipeline: wgpu::RenderPipeline,
    /// Blends the blocks of findings faint over what hides them.
    hidden_pipeline: wgpu::RenderPipeline,
    /// Draws the solids of the x-ray look.
    xray: Xray,
    /// Draws the solids of the wireframe look.
    edges: Wire,
    /// Blends what a cut takes away faint into the picture.
    cut_part_pipeline: wgpu::RenderPipeline,
    /// The colours of the layers.
    layers: LayerTable,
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
    bind_layout: wgpu::BindGroupLayout,
    /// The view uniform and the layer colours.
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
    /// Those of findings.
    findings: Vec<(GpuBlock, u32)>,
    /// The corners of the blocks of solids whose edges show, each with its instance.
    wire: Vec<(wgpu::Buffer, u32)>,
    /// The blocks of solids of the wireframe look whose corners are not yet added.
    unwired: Vec<(GpuBlock, u32)>,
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
/// from the top. It builds what the meshes need itself and waits for the graphics card, so it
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
    if scene.look == Look::Wire {
        for (mesh, index) in renderer.missing_wires(scene.items) {
            renderer.add_wire(&mesh, index, build_wire(&mesh, index));
        }
    }
    let view = renderer.draw(camera, size, scene);
    read_back(device, queue, view)
}

/// `colour` in [0, 1].
fn unit(colour: Rgb) -> [f32; 3] {
    colour.map(|c| f32::from(c) / 255.0)
}

/// The instance bytes of `item`, which shows `selected` when it is selected.
fn push_instance(
    bytes: &mut Vec<u8>,
    item: &SceneItem,
    look: Look,
    selected: Rgb,
    supported: bool,
    cut: Option<CutPlane>,
) {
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
        unit(selected)
    } else {
        item.colour
    };
    let share = if item.dimmed { DIMMED_SHARE } else { 1.0 };
    let [r, g, b] = base.map(|c| (c * share * 255.0).round() as u8);
    let opacity = match item.kind {
        ItemKind::Ghost | ItemKind::Faint => GHOST_OPACITY,
        ItemKind::Solid if look == Look::Xray => xray::opacity(item.support),
        ItemKind::Solid | ItemKind::Marking | ItemKind::Finding => 255,
    };
    bytes.extend_from_slice(&[r, g, b, opacity]);
    bytes.extend_from_slice(&(item.object + 1).to_ne_bytes());
    // A cut of one object leaves the other objects whole.
    let uncut = matches!(item.kind, ItemKind::Solid | ItemKind::Faint)
        && cut
            .and_then(|cut| cut.of)
            .is_some_and(|of| item.object / 2 != of / 2);
    let flags = [
        (uncut, IS_UNCUT),
        (item.support, HOLDS_SUPPORTS),
        (item.selected, IS_SELECTED),
        (item.dimmed, IS_DIMMED),
        (supported, IS_SUPPORTED),
    ];
    let flags: u32 = flags
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, flag)| flag)
        .sum();
    bytes.extend_from_slice(&flags.to_ne_bytes());
}

/// The eye of `camera` as the shaders take it: its position and 1, or for an orthographic view the
/// direction to it and 0.
fn toward_eye(camera: &Camera) -> DVec4 {
    match camera.projection {
        Projection::Perspective { .. } => camera.eye.extend(1.0),
        Projection::Orthographic { .. } => (-camera.axes().0).extend(0.0),
    }
}

/// The view uniform of `camera`, whose clip matrix is `to_clip`.
fn uniform_bytes(camera: &Camera, to_clip: &DMat4, drawn: &Drawn) -> Vec<u8> {
    let forward = camera.axes().0;
    let toward_eye = toward_eye(camera);
    let mut values = to_clip.as_mat4().to_cols_array().to_vec();
    let palette = &drawn.palette;
    let colour = |rgb| {
        let [r, g, b] = unit(rgb);
        [r, g, b, 1.0]
    };
    // Right after the matrix, where the shader of the cut face reads it.
    values.extend(colour(palette.cut_face));
    values.extend(toward_eye.as_vec4().to_array());
    values.extend(camera.eye.extend(0.0).as_vec4().to_array());
    values.extend(forward.extend(0.0).as_vec4().to_array());
    let mark = if drawn.mark_outside { 1.0 } else { 0.0 };
    values.extend(drawn.plate.extend(mark).as_vec4().to_array());
    // Without a cut, no point is beyond a plane of no direction.
    let planes = drawn.cut.map(|cut| cut.planes(toward_eye));
    let plane = planes
        .as_ref()
        .map_or(DVec4::ZERO, |p| p.normal.extend(p.upper));
    values.extend(plane.as_vec4().to_array());
    let (mode, layer_mm, count) = match &drawn.colours {
        Colours::Own => (0.0, 0.0, 0),
        Colours::Overhang => (1.0, 0.0, 0),
        Colours::Layers(layers) => (2.0, layers.layer_mm, layers.colours.len()),
    };
    values.extend([
        drawn.light as u8 as f32,
        mode,
        layer_mm as f32,
        count as f32,
    ]);
    let (lower, under) = planes.map_or((f32::MIN, false), |p| (p.lower as f32, p.under));
    values.extend([
        lower,
        f32::from(u8::from(under)),
        drawn.wire_px,
        DIMMED_SHARE,
    ]);
    for rgb in palette.overhang.into_iter().chain(palette.outside) {
        values.extend(colour(rgb));
    }
    values.extend(detail_values(&drawn.colours));
    values.into_iter().flat_map(f32::to_ne_bytes).collect()
}

/// What the shaders take of the detail of `colours`: its kind with two numbers, the size of a
/// cell, and four colours, each with a number beside it.
fn detail_values(colours: &Colours) -> [f32; 24] {
    let detail = match colours {
        Colours::Layers(layers) => &layers.detail,
        Colours::Own | Colours::Overhang => &Detail::None,
    };
    let mut values = [0.0; 24];
    let mut put = |at: usize, rgb: Rgb, beside: f32| {
        let [r, g, b] = unit(rgb);
        values[8 + at * 4..12 + at * 4].copy_from_slice(&[r, g, b, beside]);
    };
    match detail {
        Detail::None => {}
        Detail::Parts(parts) => {
            for (at, &(rgb, share)) in parts.ramp.iter().enumerate() {
                put(at, rgb, share);
            }
            values[..2].copy_from_slice(&[1.0, parts.whole as f32]);
            let cell = parts.cell_mm.map(|side| side as f32);
            values[4..7].copy_from_slice(&cell);
        }
        Detail::Undersides(under) => {
            put(0, under.on_plate, 0.0);
            put(1, under.low, 0.0);
            values[..2].copy_from_slice(&[2.0, under.low_mm as f32]);
        }
    }
    values
}

/// One pipeline that draws mesh blocks.
#[derive(Clone, Copy)]
struct MeshPipeline {
    label: &'static str,
    /// The vertex shader's name.
    vertex: &'static str,
    /// The fragment shader's name.
    fragment: &'static str,
    /// The format of the picture drawn into.
    format: wgpu::TextureFormat,
    /// The samples per pixel of that picture.
    samples: u32,
    depth_compare: wgpu::CompareFunction,
    depth_write: bool,
    blend: Option<wgpu::BlendState>,
    write_mask: wgpu::ColorWrites,
    bias: wgpu::DepthBiasState,
}

impl MeshPipeline {
    /// Builds the pipeline from the module of the mesh shaders, with `layout`, which holds the
    /// view uniform.
    fn build(
        self,
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        module: &wgpu::ShaderModule,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(self.label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(self.vertex),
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
                module,
                entry_point: Some(self.fragment),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: self.format,
                    blend: self.blend,
                    write_mask: self.write_mask,
                })],
            }),
            // Meshes may be open or turned inside out, so both sides are drawn.
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(self.depth_write),
                depth_compare: Some(self.depth_compare),
                stencil: wgpu::StencilState::default(),
                bias: self.bias,
            }),
            multisample: wgpu::MultisampleState {
                count: self.samples,
                ..wgpu::MultisampleState::default()
            },
            multiview_mask: None,
            cache: None,
        })
    }
}

/// The bind group of the view uniform and the layer colours.
fn bind_view(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    layers: &LayerTable,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("view group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&layers.view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&layers.cells),
            },
        ],
    })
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
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(UNIFORM_SIZE),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("view pipeline layout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let make = |label, fragment, format: wgpu::TextureFormat, samples, kind| {
            // A marking has the depth of the face it lies on, and so may a finding. A finding's
            // triangles need not be those of that face, whose depth differs from theirs by a
            // rounding at some pixels, so a finding is drawn a little toward the eye (polygon
            // offset; Akenine-Moller et al., Real-Time Rendering, 4th ed., 2018, "Layering").
            // A ghost hides nothing.
            let (depth_compare, depth_write, blend) = match kind {
                ItemKind::Solid => (wgpu::CompareFunction::Less, true, None),
                ItemKind::Marking | ItemKind::Finding => {
                    (wgpu::CompareFunction::LessEqual, true, None)
                }
                ItemKind::Ghost | ItemKind::Faint => (
                    wgpu::CompareFunction::Less,
                    false,
                    Some(wgpu::BlendState::ALPHA_BLENDING),
                ),
            };
            MeshPipeline {
                label,
                vertex: "mesh_vs",
                fragment,
                format,
                samples,
                depth_compare,
                depth_write,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
                bias: match kind {
                    ItemKind::Finding => FINDING_BIAS,
                    _ => wgpu::DepthBiasState::default(),
                },
            }
            .build(device, &layout, &module)
        };
        let hidden = MeshPipeline {
            label: "view hidden findings",
            vertex: "mesh_vs",
            fragment: "hidden_fs",
            format: COLOUR_FORMAT,
            samples: SAMPLES,
            depth_compare: wgpu::CompareFunction::Always,
            depth_write: false,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
            bias: wgpu::DepthBiasState::default(),
        };
        let cut_part = MeshPipeline {
            label: "view cut part",
            fragment: "cut_part_fs",
            depth_compare: wgpu::CompareFunction::Less,
            ..hidden
        };
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("view uniform"),
            contents: &[0u8; UNIFORM_SIZE as usize],
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let layers = LayerTable::new(device, queue);
        let bind_group = bind_view(device, &bind_layout, &uniform, &layers);
        ViewRenderer {
            device: device.clone(),
            queue: queue.clone(),
            shade_pipeline: make(
                "view meshes",
                "solid_fs",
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
            finding_pipeline: make(
                "view findings",
                "marking_fs",
                COLOUR_FORMAT,
                SAMPLES,
                ItemKind::Finding,
            ),
            hidden_pipeline: hidden.build(device, &layout, &module),
            xray: Xray::new(device, &layout, &module),
            edges: Wire::new(device, &layout, &module, hidden),
            cut_part_pipeline: cut_part.build(device, &layout, &module),
            pick_pipeline: make("view pick", "pick_fs", pick::FORMAT, 1, ItemKind::Solid),
            overlay: Overlay::new(device, &layout, COLOUR_FORMAT, DEPTH_FORMAT, SAMPLES),
            cap: Cap::new(device, &bind_layout, &layout, &module),
            memory_bytes,
            redraws: 0,
            layers,
            uniform,
            bind_layout,
            bind_group,
            meshes: HashMap::new(),
            targets: None,
            drawn: None,
            blocks: Vec::new(),
            markings: Vec::new(),
            ghosts: Vec::new(),
            faint: Vec::new(),
            findings: Vec::new(),
            wire: Vec::new(),
            unwired: Vec::new(),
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
                wire: vec![None; block_count(mesh)],
                drawn_at: 0,
                gone: None,
            });
        held.blocks[index] = Some(GpuBlock::new(&self.device, &block));
        self.drawn = None;
    }

    /// The blocks of the solid objects of `items` that are on the graphics card without the
    /// corners [`Look::Wire`] draws them from, each once.
    pub fn missing_wires(&self, items: &[SceneItem]) -> Vec<(Arc<Mesh>, usize)> {
        let mut seen = HashSet::new();
        let mut missing = Vec::new();
        let solids = items.iter().filter(|item| item.kind == ItemKind::Solid);
        for mesh in solids.filter_map(|item| item.mesh.upgrade()) {
            let address = Arc::as_ptr(&mesh).addr();
            if !seen.insert(address) {
                continue;
            }
            let Some(held) = self.meshes.get(&address) else {
                continue;
            };
            for (index, (block, wire)) in held.blocks.iter().zip(&held.wire).enumerate() {
                if block.is_some() && wire.is_none() {
                    missing.push((Arc::clone(&mesh), index));
                }
            }
        }
        missing
    }

    /// Puts `wire`, built as the corners of block `index` of `mesh`, on the graphics card. The
    /// block itself must have been added.
    pub fn add_wire(&mut self, mesh: &Arc<Mesh>, index: usize, wire: WireBlock) {
        vulcan_prof::scope!(RENDER, "render.add_wire");
        if let Some(held) = self.meshes.get_mut(&Arc::as_ptr(mesh).addr()) {
            held.wire[index] = Some(wire::upload(&self.device, &wire));
            self.drawn = None;
        }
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
            look,
            light,
            ref colours,
            wire_px,
            palette,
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
                    && drawn.look == look
                    && drawn.light == light
                    && drawn.colours == *colours
                    && drawn.wire_px == wire_px
                    && drawn.palette == palette
                    && drawn.items.iter().zip(items).all(|(a, b)| a.same_look(b))
            });
        if !unchanged {
            // Colours, the look, the light, the marking, the plate and the handles are not in the
            // picture of object numbers.
            self.pick_fresh &= same_shapes;
            self.redraw(Drawn {
                camera: *camera,
                size,
                items: items.to_vec(),
                plate,
                handles: handles.clone(),
                cut,
                mark_outside,
                look,
                light,
                colours: colours.clone(),
                wire_px,
                palette,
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
        if self.layers.hold(&self.device, &self.queue, &drawn.colours) {
            self.bind_group =
                bind_view(&self.device, &self.bind_layout, &self.uniform, &self.layers);
        }
        self.overlay.prepare(
            &self.device,
            drawn.plate,
            drawn.palette.grid,
            &drawn.handles,
        );
        self.blocks.clear();
        self.markings.clear();
        self.ghosts.clear();
        self.faint.clear();
        self.findings.clear();
        self.wire.clear();
        self.unwired.clear();
        if drawn.look != Look::Wire {
            for held in self.meshes.values_mut() {
                held.wire.fill(None);
            }
        }
        self.redraws += 1;
        // The box around the objects, in world millimetres.
        let mut around: Option<Box3> = None;
        let mut instances = Vec::new();
        let supports = drawn.items.iter().filter(|item| item.support);
        let supported: HashSet<u32> = supports.map(|item| item.object / 2).collect();
        for (instance, item) in drawn.items.iter().enumerate() {
            let held = supported.contains(&(item.object / 2));
            push_instance(
                &mut instances,
                item,
                drawn.look,
                drawn.palette.selected,
                held,
                drawn.cut,
            );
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
                ItemKind::Finding => &mut self.findings,
            };
            for (index, block) in held.blocks.iter().enumerate() {
                let Some(block) = block else {
                    continue;
                };
                if blocks::in_view(&block.bounds, &to_clip) {
                    list.push((block.clone(), instance as u32));
                    held.drawn_at = self.redraws;
                    if drawn.look == Look::Wire && item.kind == ItemKind::Solid {
                        match &held.wire[index] {
                            Some(corners) => self.wire.push((corners.clone(), instance as u32)),
                            None => self.unwired.push((block.clone(), instance as u32)),
                        }
                    }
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
        if let Some((cut, around)) = cap {
            let face = cut.planes(toward_eye(&drawn.camera)).face;
            self.cap.prepare(&self.queue, &face, around);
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
        let [r, g, b] = unit(drawn.palette.background).map(f64::from);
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
            match drawn.look {
                Look::Solid => paint_blocks(
                    &mut pass,
                    &self.shade_pipeline,
                    self.instances.as_ref(),
                    &self.blocks,
                ),
                Look::Xray => {
                    self.xray
                        .paint_glass(&mut pass, self.instances.as_ref(), &self.blocks);
                }
                Look::Wire => {
                    paint_blocks(
                        &mut pass,
                        &self.shade_pipeline,
                        self.instances.as_ref(),
                        &self.unwired,
                    );
                    self.edges
                        .paint(&mut pass, self.instances.as_ref(), &self.wire);
                }
            }
            paint_blocks(
                &mut pass,
                &self.marking_pipeline,
                self.instances.as_ref(),
                &self.markings,
            );
            if drawn.look == Look::Xray {
                // Ahead of the depth of the solids, so that a finding inside one shows in full.
                paint_blocks(
                    &mut pass,
                    &self.finding_pipeline,
                    self.instances.as_ref(),
                    &self.findings,
                );
                self.xray
                    .paint_depth(&mut pass, self.instances.as_ref(), &self.blocks);
            }
            if cap.is_some() {
                self.cap.paint(&mut pass, &targets.sum_group);
            }
            // Faint first, so that the full colour lies over it where nothing hides the finding.
            if drawn.look != Look::Xray {
                for pipeline in [&self.hidden_pipeline, &self.finding_pipeline] {
                    paint_blocks(&mut pass, pipeline, self.instances.as_ref(), &self.findings);
                }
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
            if drawn.cut.is_some_and(|cut| cut.ghost) {
                for blocks in [&self.blocks, &self.faint] {
                    paint_blocks(
                        &mut pass,
                        &self.cut_part_pipeline,
                        self.instances.as_ref(),
                        blocks,
                    );
                }
            }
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
            mesh.wire.fill(None);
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
            let picked: Vec<_> = self
                .faint
                .iter()
                .filter(|(_, instance)| drawn.items[*instance as usize].object != UNPICKED)
                .cloned()
                .collect();
            paint_blocks(
                &mut pass,
                &self.pick_pipeline,
                self.instances.as_ref(),
                &picked,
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
