// SPDX-License-Identifier: GPL-3.0-only
//! The GPU devices the tests share. A graphics driver can hang while it opens a device, so the
//! tests open as few as they can.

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

/// The shared device without extra features.
pub(crate) fn device() -> Gpu {
    static DEVICE: LazyLock<Gpu> = LazyLock::new(|| open(|_| wgpu::Features::empty()));
    DEVICE.clone()
}

/// The shared device with the features the GPU timer needs, where the adapter has them. Tests
/// that wait for its work hold a profiler session, so one of them runs at a time.
#[cfg(feature = "profile")]
pub(crate) fn timed_device() -> Gpu {
    static DEVICE: LazyLock<Gpu> = LazyLock::new(|| open(crate::gpu_timer::timer_features));
    DEVICE.clone()
}

/// Opens a device on the first adapter wgpu offers, then on the fallback adapter. The device has
/// the features `features` picks from those of its adapter.
fn open(features: fn(wgpu::Features) -> wgpu::Features) -> Gpu {
    let instance = wgpu::Instance::default();
    for force_fallback_adapter in [false, true] {
        let options = wgpu::RequestAdapterOptions {
            force_fallback_adapter,
            ..wgpu::RequestAdapterOptions::default()
        };
        let Ok(adapter) = block_on(instance.request_adapter(&options)) else {
            continue;
        };
        let descriptor = wgpu::DeviceDescriptor {
            required_features: features(adapter.features()),
            ..wgpu::DeviceDescriptor::default()
        };
        if let Ok(pair) = block_on(adapter.request_device(&descriptor)) {
            return pair;
        }
    }
    panic!("no GPU adapter; on Linux install the Mesa software Vulkan driver");
}
