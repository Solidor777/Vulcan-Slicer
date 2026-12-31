// SPDX-License-Identifier: GPL-3.0-only
//! The GPU devices the tests share. A graphics driver can hang or crash while several devices are
//! opened at once, so the tests open as few as they can, one after the other.

use std::future::Future;
use std::pin::pin;
use std::sync::LazyLock;
use std::task::{Context, Poll, Waker};

/// Runs `f` to completion by polling it with a no-op waker.
fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = f.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::yield_now();
    }
}

/// What a test draws with.
type Gpu = (wgpu::Device, wgpu::Queue);

/// The devices of a test run.
struct Devices {
    plain: Gpu,
    #[cfg(windows)]
    direct3d: Gpu,
    #[cfg(feature = "profile")]
    timed: Gpu,
}

/// Opened by the first test that needs one; the others wait until all are open.
static DEVICES: LazyLock<Devices> = LazyLock::new(|| Devices {
    plain: open(|_| wgpu::Features::empty()),
    #[cfg(windows)]
    direct3d: open_on(wgpu::Backends::DX12, false, |_| wgpu::Features::empty())
        .expect("Windows brings a Direct3D 12 adapter"),
    #[cfg(feature = "profile")]
    timed: open(crate::gpu_timer::timer_features),
});

/// The shared device without extra features.
pub(crate) fn device() -> Gpu {
    DEVICES.plain.clone()
}

/// The shared device on Direct3D 12, whose shader compiler refuses code that Vulkan takes.
#[cfg(windows)]
pub(crate) fn direct3d_device() -> Gpu {
    DEVICES.direct3d.clone()
}

/// The shared device with the features the GPU timer needs, where the adapter has them. Tests
/// that wait for its work hold a profiler session, so one of them runs at a time.
#[cfg(feature = "profile")]
pub(crate) fn timed_device() -> Gpu {
    DEVICES.timed.clone()
}

/// Opens a device on the first adapter of Vulkan, Metal or Direct3D, then of OpenGL, then on the
/// fallback adapter, so that a test loads no second driver it does not need. The device has the
/// features `features` picks from those of its adapter.
fn open(features: fn(wgpu::Features) -> wgpu::Features) -> Gpu {
    let tries = [
        (wgpu::Backends::PRIMARY, false),
        (wgpu::Backends::GL, false),
        (wgpu::Backends::PRIMARY, true),
    ];
    tries
        .into_iter()
        .find_map(|(backends, fallback)| open_on(backends, fallback, features))
        .expect("no GPU adapter; on Linux install the Mesa software Vulkan driver")
}

/// Opens a device on the first adapter of `backends`, or on their fallback adapter.
fn open_on(
    backends: wgpu::Backends,
    force_fallback_adapter: bool,
    features: fn(wgpu::Features) -> wgpu::Features,
) -> Option<Gpu> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let options = wgpu::RequestAdapterOptions {
        force_fallback_adapter,
        ..wgpu::RequestAdapterOptions::default()
    };
    let adapter = block_on(instance.request_adapter(&options)).ok()?;
    let descriptor = wgpu::DeviceDescriptor {
        required_features: features(adapter.features()),
        ..wgpu::DeviceDescriptor::default()
    };
    block_on(adapter.request_device(&descriptor)).ok()
}
