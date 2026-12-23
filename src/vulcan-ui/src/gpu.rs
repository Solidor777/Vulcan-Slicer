// SPDX-License-Identifier: GPL-3.0-only
//! GPU access for panels: the shared health flag that a device error turns off.
//!
//! The window is created with an `egui_wgpu` render state when a GPU adapter started. The state
//! holds the device the canvas draws with. Without a render state (a headless harness, or a GPU
//! that failed to start) the health flag stays off and panels draw on the CPU.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui_wgpu::{CallbackResources, RenderState, WgpuConfiguration};
use eframe::wgpu;
#[cfg(feature = "profile")]
use vulcan_render::gpu_timer::{GpuTimer, timer_features};

#[cfg(test)]
mod tests;

/// The format of the window's colour target, kept in the render state's callback resources so a
/// paint callback can create a renderer that draws into it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GpuTarget {
    /// The texture format of the window surface.
    pub(crate) format: wgpu::TextureFormat,
}

/// Whether GPU drawing can be used. Every clone shares one flag, so a device callback on
/// another thread turns it off for every reader.
#[derive(Clone, Debug)]
pub(crate) struct GpuHealth {
    /// True while GPU drawing may be used.
    available: Arc<AtomicBool>,
}

impl GpuHealth {
    /// A flag that says no GPU is in use.
    pub(crate) fn unavailable() -> GpuHealth {
        GpuHealth {
            available: Arc::new(AtomicBool::new(false)),
        }
    }

    /// A flag that says the GPU is in use.
    pub(crate) fn available() -> GpuHealth {
        GpuHealth {
            available: Arc::new(AtomicBool::new(true)),
        }
    }

    /// Whether GPU drawing may be used.
    pub(crate) fn is_available(&self) -> bool {
        self.available.load(Ordering::SeqCst)
    }

    /// Turns GPU drawing off for every clone and logs `reason` as an error. Only the call that
    /// turns it off logs, so a burst of device errors is reported once.
    pub(crate) fn fault(&self, reason: &str) {
        if self.available.swap(false, Ordering::SeqCst) {
            tracing::error!(reason, "the GPU failed; drawing continues on the CPU");
        }
    }
}

/// How the window's GPU device is set up. A build that times the GPU asks the device for the
/// features of the GPU timer when the adapter has them; any other build uses the defaults.
#[cfg(feature = "profile")]
pub(crate) fn wgpu_options() -> WgpuConfiguration {
    use eframe::egui_wgpu::WgpuSetup;

    let mut options = WgpuConfiguration::default();
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_setup {
        let base = Arc::clone(&setup.device_descriptor);
        setup.device_descriptor = Arc::new(move |adapter| {
            let mut descriptor = base(adapter);
            descriptor.required_features |= timer_features(adapter.features());
            descriptor
        });
    }
    options
}

/// How the window's GPU device is set up. A build that times the GPU asks the device for the
/// features of the GPU timer when the adapter has them; any other build uses the defaults.
#[cfg(not(feature = "profile"))]
pub(crate) fn wgpu_options() -> WgpuConfiguration {
    WgpuConfiguration::default()
}

/// Starts the GPU timing of a frame when `resources` hold a GPU timer: every paint callback
/// calls this from its prepare step, and the first call of a frame adds the timer's commands to
/// `encoder`.
#[cfg(feature = "profile")]
pub(crate) fn begin_timing(resources: &CallbackResources, encoder: &mut wgpu::CommandEncoder) {
    if let Some(timer) = resources.get::<GpuTimer>() {
        timer.begin_frame(encoder);
    }
}

/// Starts the GPU timing of a frame. A build without the GPU timer has nothing to start.
#[cfg(not(feature = "profile"))]
pub(crate) fn begin_timing(_resources: &CallbackResources, _encoder: &mut wgpu::CommandEncoder) {}

/// Puts a GPU timer into the callback resources of `state` when its device can time, and tells
/// the scope recorder whether GPU time is measured.
#[cfg(feature = "profile")]
fn attach_timer(state: &RenderState) {
    use vulcan_prof::GpuTiming;

    let timing = match GpuTimer::new(&state.device, &state.queue) {
        Some(timer) => {
            state.renderer.write().callback_resources.insert(timer);
            GpuTiming::Yes
        }
        None => GpuTiming::Unavailable,
    };
    vulcan_prof::set_gpu_timing(timing);
}

/// Prepares the GPU side of a new window.
///
/// With a render state it installs the uncaptured-error handler and the device-lost callback of
/// the device so that each turns the returned flag off, and returns a flag that is on. Without
/// one it returns a flag that is off.
pub(crate) fn attach(state: Option<&RenderState>) -> GpuHealth {
    let Some(state) = state else {
        return GpuHealth::unavailable();
    };
    state.renderer.write().callback_resources.insert(GpuTarget {
        format: state.target_format,
    });
    #[cfg(feature = "profile")]
    attach_timer(state);
    let health = GpuHealth::available();
    let on_error = health.clone();
    state
        .device
        .on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            on_error.fault(&error.to_string());
        }));
    let on_lost = health.clone();
    state
        .device
        .set_device_lost_callback(move |reason, message| {
            on_lost.fault(&format!("device lost ({reason:?}): {message}"));
        });
    health
}
