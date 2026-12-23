// SPDX-License-Identifier: AGPL-3.0-only
//! What travels between steps: meshes placed on the plate.

use std::sync::Arc;

use glam::DAffine3;
use vulcan_geom::Mesh;

/// The bodies one step hands to the next.
#[derive(Debug, Clone, PartialEq)]
pub struct Bodies {
    /// The bodies.
    pub bodies: Vec<Body>,
    /// Takes imported coordinates to the plate, in millimetres.
    pub frame: DAffine3,
}

/// One mesh and where it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    /// The mesh, in its own coordinates.
    pub mesh: Arc<Mesh>,
    /// Takes mesh coordinates to the plate, in millimetres.
    pub placement: DAffine3,
    /// What the body is for.
    pub role: BodyRole,
}

/// What a body is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyRole {
    /// A part to print.
    Part,
}
