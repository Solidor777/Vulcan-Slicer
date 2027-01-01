// SPDX-License-Identifier: AGPL-3.0-only
//! The preview pictures of print files, drawn as the 3D view draws the plate.

use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll, Waker};

use eframe::egui_wgpu::wgpu;
use glam::{DAffine3, DVec3};
use vulcan_cmd::slice::PlatePictures;
use vulcan_geom::{Box3, Mesh};
use vulcan_render::{
    Camera, Colours, GizmoDrawing, ItemKind, Light, Look, Palette, Scene, SceneItem, navigate,
    picture,
};

#[cfg(test)]
mod tests;

/// The device of the pictures, opened when the first one is asked for; `None` when there is none
/// to be had. The program has one, since a graphics driver can crash while several are opened at
/// once.
static DEVICE: OnceLock<Option<(wgpu::Device, wgpu::Queue)>> = OnceLock::new();

/// Draws the preview pictures of print files on a graphics device apart from the window's. It
/// needs no window.
#[derive(Debug)]
pub struct ViewPictures;

impl PlatePictures for ViewPictures {
    /// The plate and the bodies from the direction of a new 3D view, framed to fill the picture.
    fn draw(
        &self,
        bodies: &[(Arc<Mesh>, DAffine3, [f32; 3])],
        plate_mm: DVec3,
        size: [u32; 2],
    ) -> Option<Vec<u8>> {
        let (device, queue) = DEVICE.get_or_init(open).as_ref()?;
        let items: Vec<SceneItem> = bodies
            .iter()
            .zip(0..)
            .map(|((mesh, placement, colour), object)| SceneItem {
                object,
                mesh: Arc::downgrade(mesh),
                placement: *placement,
                colour: *colour,
                selected: false,
                dimmed: false,
                kind: ItemKind::Solid,
                support: false,
            })
            .collect();
        let mut around = Box3 {
            min: DVec3::ZERO,
            max: plate_mm.with_z(0.0),
        };
        for (mesh, placement, _) in bodies {
            if let Some(bounds) = mesh.bounds() {
                let corners = bounds.corners();
                let placed = corners.map(|corner| placement.transform_point3(corner));
                around = Box3::of(placed).map_or(around, |placed| around.union(placed));
            }
        }
        let camera = navigate::frame(
            &Camera::fixed(),
            around.centre(),
            around.size().length() / 2.0,
            f64::from(size[0]) / f64::from(size[1]),
        );
        let scene = Scene {
            items: &items,
            plate: plate_mm,
            handles: &GizmoDrawing::default(),
            cut: None,
            mark_outside: false,
            look: Look::Solid,
            light: Light::Camera,
            colours: Colours::Own,
            wire_px: 1.0,
            palette: Palette::PRINT,
        };
        Some(picture(device, queue, &camera, size, &scene))
    }
}

/// A device on the first adapter of Vulkan, Metal or Direct3D, then of OpenGL, then on the
/// fallback adapter. OpenGL is opened only where the others are missing: a driver that holds both
/// can block a thread that ends its OpenGL while another opens Vulkan.
fn open() -> Option<(wgpu::Device, wgpu::Queue)> {
    let tries = [
        (wgpu::Backends::PRIMARY, false),
        (wgpu::Backends::GL, false),
        (wgpu::Backends::PRIMARY, true),
    ];
    for (backends, force_fallback_adapter) in tries {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let options = wgpu::RequestAdapterOptions {
            force_fallback_adapter,
            ..wgpu::RequestAdapterOptions::default()
        };
        let Ok(adapter) = block_on(instance.request_adapter(&options)) else {
            continue;
        };
        let descriptor = wgpu::DeviceDescriptor::default();
        if let Ok(pair) = block_on(adapter.request_device(&descriptor)) {
            return Some(pair);
        }
    }
    tracing::warn!("no graphics device for the pictures of a print file");
    None
}

/// Runs `future` to completion by polling it with a waker that does nothing.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        std::thread::yield_now();
    }
}
