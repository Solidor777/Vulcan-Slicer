// SPDX-License-Identifier: AGPL-3.0-only
//! Changing the shape of a model: closed solids, their booleans, and the pieces that come of them.

use vulcan_geom::Mesh;
use vulcan_task::Cancelled;

pub mod distance;
pub mod fill;
pub mod holes;
pub mod hollow;
pub mod infill;
pub mod larger;
pub mod plane;
pub mod rebuild;
pub mod solid;
mod stand_off;

/// Why a shape could not be changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ShapeError {
    /// The task was cancelled.
    #[error("cancelled")]
    Cancelled,
    /// A mesh does not close a volume.
    #[error("the mesh is not closed")]
    NotClosed,
    /// The library that works on solids gave up, in its own words.
    #[error("{0}")]
    Refused(String),
}

impl From<Cancelled> for ShapeError {
    fn from(_: Cancelled) -> ShapeError {
        ShapeError::Cancelled
    }
}

/// Where a face of a result came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceFrom {
    /// The tag of the solid that brought the face.
    pub solid: u32,
    /// The index of the body in that solid.
    pub body: u32,
    /// The face of that body's mesh.
    pub face: u32,
}

/// What a piece of a model is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceKind {
    /// Material of the model.
    Part,
    /// An empty space inside the model.
    Cavity,
    /// The pattern that fills a cavity.
    Infill,
}

/// One mesh of a changed model.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// What the mesh is.
    pub kind: PieceKind,
    /// The triangles, in millimetres.
    pub mesh: Mesh,
    /// For each face of `mesh`, where it came from. `None` for a face that no input had.
    pub from: Vec<Option<FaceFrom>>,
}
