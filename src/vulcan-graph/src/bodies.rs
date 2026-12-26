// SPDX-License-Identifier: AGPL-3.0-only
//! What travels between steps: meshes placed on the plate and the description of their supports.

use std::sync::Arc;

use glam::DAffine3;
use vulcan_geom::Mesh;
use vulcan_geom::skin::Skin;
use vulcan_support::SupportSet;

use crate::eval::MeshSource;

/// The bodies one step hands to the next.
#[derive(Debug, Clone, PartialEq)]
pub struct Bodies {
    /// The bodies.
    pub bodies: Vec<Body>,
    /// Pieces that are not the model any more, for an Other piece step.
    pub spare: Vec<Body>,
    /// What the support bodies are made from; `None` without supports.
    pub supports: Option<Supports>,
    /// Takes imported coordinates to the plate, in millimetres.
    pub frame: DAffine3,
}

/// The description of the supports, and where it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Supports {
    /// The description, in the coordinates the step that made it worked in.
    pub set: Arc<SupportSet>,
    /// Takes the set's coordinates to the plate, in millimetres.
    pub placement: DAffine3,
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
    /// The skin of its surface, when it has one.
    pub skin: Option<Arc<Skin>>,
}

/// A [`Body`] whose mesh may not be in memory.
#[derive(Debug, Clone)]
pub struct BodyPart {
    /// Where the mesh is.
    pub mesh: MeshSource,
    /// Takes mesh coordinates to the plate, in millimetres.
    pub placement: DAffine3,
    /// What the body is for.
    pub role: BodyRole,
    /// The skin of its surface, when it has one.
    pub skin: Option<Arc<Skin>>,
}

/// What a body is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyRole {
    /// A part to print.
    Part,
    /// A closed shell that faces inwards, which takes a hollow space out of the parts.
    Cavity,
    /// Material that fills a cavity in part.
    Infill,
    /// The supports that hold parts while they print.
    Support,
}

impl BodyRole {
    /// The id the role is saved under.
    pub(crate) fn id(self) -> &'static str {
        match self {
            BodyRole::Part => "part",
            BodyRole::Cavity => "cavity",
            BodyRole::Infill => "infill",
            BodyRole::Support => "support",
        }
    }

    /// The role saved under `id`.
    pub(crate) fn from_id(id: &str) -> Option<BodyRole> {
        use BodyRole::{Cavity, Infill, Part, Support};
        [Part, Cavity, Infill, Support]
            .into_iter()
            .find(|role| role.id() == id)
    }
}
