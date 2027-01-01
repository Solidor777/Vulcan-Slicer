// SPDX-License-Identifier: AGPL-3.0-only
//! The camera, 3D drawing, picking and handles.
//!
//! World space is millimetres, right-handed, Z up: X runs right and Y to the back. Screen positions are points from the top-left
//! corner of the viewport.

mod camera;
mod gizmo;
pub mod gpu;
#[cfg(feature = "profile")]
pub mod gpu_timer;
pub mod navigate;
mod palette;
pub mod screen;

pub use camera::{Camera, Ray3};
pub use gizmo::{
    Axis, Gizmo, GizmoChange, GizmoDrawing, GizmoLine, GizmoMode, GizmoPointer, GizmoSnap,
    GizmoTriangle, Handle, Rgba,
};
pub use gpu::{
    Colours, CutPlane, Detail, ItemKind, LayerColours, Light, Look, MESH_MEMORY_BYTES, MeshBlock,
    PartColours, PickHit, Scene, SceneItem, UNPICKED, UndersideColours, ViewRenderer, WireBlock,
    block_count, build_block, build_wire, picture,
};
pub use palette::{Palette, Rgb};
