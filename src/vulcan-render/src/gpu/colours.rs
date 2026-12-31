// SPDX-License-Identifier: AGPL-3.0-only
//! What the solid objects are coloured by, and the table of layer colours on the graphics card.
//!
//! The table is a texture and not a storage buffer, which some graphics cards cannot read while
//! drawing.

use std::sync::Arc;

use wgpu::util::DeviceExt;

/// The colours of the layers of one row of the table.
const ROW: usize = 1024;

/// What colours the solid objects of a picture, selected and dimmed ones too.
#[derive(Clone, Debug, Default)]
pub enum Colours {
    /// Each object's own colour.
    #[default]
    Own,
    /// Faces that look down are yellow to red, the more the flatter; the rest keep their own
    /// colour.
    Overhang,
    /// Each height has the colour of its layer.
    Layers(Arc<LayerColours>),
}

/// Equal tables are one and the same: a change of colours is a new `Arc`.
impl PartialEq for Colours {
    fn eq(&self, other: &Colours) -> bool {
        match (self, other) {
            (Colours::Own, Colours::Own) | (Colours::Overhang, Colours::Overhang) => true,
            (Colours::Layers(a), Colours::Layers(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// A colour for each layer.
#[derive(Clone, Debug)]
pub struct LayerColours {
    /// The height of one layer, in millimetres. The first layer starts at z = 0.
    pub layer_mm: f64,
    /// Red, green, blue and opacity of each layer, from the plate up. An opacity of 0 leaves an
    /// object its own colour. A height below the first layer takes the first colour, one above the
    /// last layer the last.
    pub colours: Vec<[u8; 4]>,
}

/// The table of layer colours a renderer has on the graphics card.
pub(super) struct LayerTable {
    /// The colours uploaded; `None` before any.
    held: Option<Arc<LayerColours>>,
    /// The texture the shaders read.
    pub view: wgpu::TextureView,
}

impl LayerTable {
    /// A table with no layers.
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> LayerTable {
        LayerTable {
            held: None,
            view: upload(device, queue, &[]),
        }
    }

    /// Uploads the table of `colours`, unless it is held already or there is none. Whether
    /// `view` is a new one.
    pub(super) fn hold(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        colours: &Colours,
    ) -> bool {
        let Colours::Layers(layers) = colours else {
            return false;
        };
        if self
            .held
            .as_ref()
            .is_some_and(|held| Arc::ptr_eq(held, layers))
        {
            return false;
        }
        self.view = upload(device, queue, &layers.colours);
        self.held = Some(Arc::clone(layers));
        true
    }
}

/// A texture of `colours`, row by row, filled up with transparent ones.
fn upload(device: &wgpu::Device, queue: &wgpu::Queue, colours: &[[u8; 4]]) -> wgpu::TextureView {
    let rows = colours.len().div_ceil(ROW).max(1);
    let mut bytes = colours.as_flattened().to_vec();
    bytes.resize(rows * ROW * 4, 0);
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("layer colours"),
            size: wgpu::Extent3d {
                width: ROW as u32,
                height: rows as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &bytes,
    );
    texture.create_view(&Default::default())
}
