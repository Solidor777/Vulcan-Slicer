// SPDX-License-Identifier: GPL-3.0-only
//! Tests for the GPU health flag.

use super::*;

/// A fault turns the flag off for every clone, a second fault changes nothing, and a flag made
/// unavailable is off.
#[test]
fn a_gpu_fault_turns_gpu_drawing_off() {
    let health = GpuHealth::available();
    let shared = health.clone();
    assert!(shared.is_available());
    health.fault("device lost");
    assert!(!shared.is_available());
    health.fault("device lost again");
    assert!(!shared.is_available());
    assert!(!GpuHealth::unavailable().is_available());
}

/// Without a render state the flag is off.
#[test]
fn no_render_state_means_no_gpu() {
    assert!(!attach(None).is_available());
}
