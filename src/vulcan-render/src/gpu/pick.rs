// SPDX-License-Identifier: AGPL-3.0-only
//! Reading the picture of object numbers and depths back from the graphics card.
//!
//! A pixel is two u32: the object number plus 1 (0 where nothing is drawn) and the bits of the
//! f32 distance from the eye plane along the view direction, in millimetres.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use glam::{DVec2, DVec3, UVec2};

use crate::Camera;
use crate::screen::ScreenRect;

/// The format of the picture.
pub(super) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Uint;

/// The bytes of one pixel, two words.
const PIXEL: u32 = 8;

/// An object found in a picked rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickHit {
    /// The object's number, as its scene item gave it.
    pub object: u32,
    /// The point of the object seen at the found pixel, in world millimetres.
    pub point: DVec3,
}

/// A rectangle of the picture on its way back from the graphics card.
pub(super) struct Readback {
    /// Where the pixels are copied to.
    buffer: wgpu::Buffer,
    /// Set once the buffer is mapped, or has failed to.
    mapped: Arc<OnceLock<Result<(), wgpu::BufferAsyncError>>>,
    /// The camera the picture was drawn with.
    camera: Camera,
    /// The size of the whole picture, in pixels.
    size: UVec2,
    /// The first pixel of the rectangle.
    first: UVec2,
    /// The size of the rectangle, in pixels.
    extent: UVec2,
    /// The centre of the asked rectangle, in pixels.
    centre: DVec2,
    /// The bytes from one row of the buffer to the next.
    row: u32,
}

impl Readback {
    /// Copies the pixels of `picture` that `rect` (pixels from its top-left corner) touches and
    /// submits `encoder`. A rectangle of no size is the one pixel it lies in.
    pub(super) fn start(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut encoder: wgpu::CommandEncoder,
        picture: &wgpu::Texture,
        camera: Camera,
        rect: ScreenRect,
    ) -> Readback {
        let size = UVec2::new(picture.width(), picture.height());
        let pixel = |p: DVec2| p.floor().max(DVec2::ZERO).as_uvec2().min(size - 1);
        let first = pixel(rect.min);
        let extent = pixel(rect.max) - first + 1;
        let row = (extent.x * PIXEL).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pick readback"),
            size: u64::from(row) * u64::from(extent.y),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut source = picture.as_image_copy();
        source.origin = wgpu::Origin3d {
            x: first.x,
            y: first.y,
            z: 0,
        };
        encoder.copy_texture_to_buffer(
            source,
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: extent.x,
                height: extent.y,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let mapped = Arc::new(OnceLock::new());
        let done = Arc::clone(&mapped);
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            // The cell is set only here, once.
            let _ = done.set(result);
        });
        Readback {
            buffer,
            mapped,
            camera,
            size,
            first,
            extent,
            centre: (rect.min + rect.max) / 2.0,
            row,
        }
    }

    /// Whether the graphics card has answered.
    pub(super) fn ready(&self) -> bool {
        self.mapped.get().is_some()
    }

    /// One hit per object in the rectangle, each at its pixel nearest the rectangle's centre,
    /// nearest object first. Empty when the buffer could not be mapped. Call once [`ready`].
    ///
    /// [`ready`]: Readback::ready
    pub(super) fn hits(self) -> Vec<PickHit> {
        if !matches!(self.mapped.get(), Some(Ok(()))) {
            return Vec::new();
        }
        let Ok(data) = self.buffer.get_mapped_range(..) else {
            return Vec::new();
        };
        let mut nearest: HashMap<u32, (f64, UVec2, f32)> = HashMap::new();
        for (y, row) in data.chunks(self.row as usize).enumerate() {
            let words = row.as_chunks::<4>().0;
            let pixels = &words.as_chunks::<2>().0[..self.extent.x as usize];
            // One lookup for each run of pixels of one object, not one for each pixel.
            let mut start = 0;
            for run in pixels.chunk_by(|a, b| a[0] == b[0]) {
                let first = start;
                start += run.len();
                let Some(object) = u32::from_ne_bytes(run[0][0]).checked_sub(1) else {
                    continue;
                };
                // The pixel of the run whose centre is nearest the rectangle's.
                let across = self.centre.x.floor() - f64::from(self.first.x);
                let x = (across.max(first as f64) as usize).min(start - 1);
                let at = self.first + UVec2::new(x as u32, y as u32);
                let off = (at.as_dvec2() + 0.5).distance_squared(self.centre);
                let entry = nearest.entry(object).or_insert((f64::INFINITY, at, 0.0));
                if off < entry.0 {
                    *entry = (off, at, f32::from_ne_bytes(pixels[x][1]));
                }
            }
        }
        let mut found: Vec<_> = nearest.into_iter().collect();
        found.sort_by(|a, b| a.1.0.total_cmp(&b.1.0).then(a.0.cmp(&b.0)));
        let forward = self.camera.axes().0;
        found
            .into_iter()
            .map(|(object, (_, at, depth))| {
                let ray = self.camera.ray(at.as_dvec2() + 0.5, self.size.as_dvec2());
                PickHit {
                    object,
                    point: ray.at(f64::from(depth) / ray.dir.dot(forward)),
                }
            })
            .collect()
    }
}
