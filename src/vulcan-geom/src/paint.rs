// SPDX-License-Identifier: AGPL-3.0-only
//! Areas painted on a model: what a person did, and where it was found.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::{FaceSet, Spot};

/// One thing done while painting, its places in imported coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PaintMark {
    /// A brush drawn over the surface.
    Stroke {
        /// The places the brush passed.
        spots: Vec<Spot>,
        /// Half the width of the brush, mm.
        radius_mm: f64,
        /// Whether it takes paint away.
        erase: bool,
    },
    /// A fill from one place.
    Fill {
        /// Where the fill starts.
        spot: Spot,
        /// The angle of the fill, degrees.
        angle_deg: f64,
        /// Whether it takes paint away.
        erase: bool,
    },
}

/// A painted area of a model, in sized coordinates: imported ones times the model's size.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Painted {
    /// The marks as found; later ones lie over earlier ones.
    pub marks: Vec<FoundMark>,
}

/// One mark as found on a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FoundMark {
    /// The balls of a stroke.
    Balls {
        /// The middle of each ball and the direction the surface faces there.
        balls: Vec<(Vec3, Vec3)>,
        /// The radius of every ball, mm.
        radius_mm: f32,
        /// Whether it takes paint away.
        erase: bool,
    },
    /// The faces of a fill.
    Faces {
        /// The faces.
        faces: FaceSet,
        /// Whether it takes paint away.
        erase: bool,
    },
}
