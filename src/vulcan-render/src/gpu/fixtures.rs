// SPDX-License-Identifier: GPL-3.0-only
//! A GPU device for tests.

use std::future::Future;
use std::pin::pin;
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

/// Requests a device from the first adapter wgpu offers, then from the fallback adapter. The
/// device has the features `features` picks from those of its adapter, or none without a pick.
pub(crate) fn request_device(
    features: Option<fn(wgpu::Features) -> wgpu::Features>,
) -> (wgpu::Device, wgpu::Queue) {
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
            required_features: features
                .map_or_else(wgpu::Features::empty, |pick| pick(adapter.features())),
            ..wgpu::DeviceDescriptor::default()
        };
        if let Ok(pair) = block_on(adapter.request_device(&descriptor)) {
            return pair;
        }
    }
    panic!("no GPU adapter; on Linux install the Mesa software Vulkan driver");
}
