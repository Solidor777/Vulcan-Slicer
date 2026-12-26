// SPDX-License-Identifier: AGPL-3.0-only
//! The description of a skin: the texture that pushes the surface of a model sideways.

use std::f32::consts::TAU;

use glam::{DVec2, DVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::paint::{Painted, Reach};
use crate::{FaceSet, Mesh};

pub use holes::hole_faces;
pub use refine::skinned;

mod holes;
mod noise;
mod refine;
#[cfg(test)]
mod tests;

/// How far beyond the radius of a calm place the skin is full again, mm.
const FADE_MM: f32 = 0.5;

/// What a skin looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pattern {
    /// Random bumps at points along the surface.
    Classic,
    /// Perlin noise.
    Perlin,
    /// Billow noise.
    Billow,
    /// Ridged noise.
    Ridged,
    /// Cells.
    Cells,
    /// Waves.
    Ripple,
}

/// The settings of a skin. Each pattern reads the ones it needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkinSettings {
    /// The pattern.
    pub pattern: Pattern,
    /// How far the surface is pushed, inwards and outwards, mm.
    pub depth_mm: f32,
    /// The distance between the points of the classic pattern, mm.
    pub point_mm: f32,
    /// The size of the features of a noise or of cells, mm.
    pub feature_mm: f32,
    /// How many layers of noise are added up.
    pub detail: u32,
    /// How strong each further layer of noise is, from 0 to 1.
    pub roughness: f32,
    /// The length of a ripple's wave, mm.
    pub wave_mm: f32,
    /// How far a ripple's waves shift, as a share of a wave.
    pub shift: f32,
    /// The height after which a ripple's waves shift, mm.
    pub every_mm: f32,
    /// Whether the first layer has a skin too.
    pub first_layer: bool,
    /// The number the random values come from.
    pub seed: u64,
}

/// A place round which the skin fades out, in sized coordinates: imported ones times the model's
/// size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Calm {
    /// The middle of the place.
    pub at: Vec3,
    /// There is no skin within this radius and the full skin 0.5 mm further out, mm.
    pub radius_mm: f32,
}

/// The skin of one body of a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skin {
    /// What it looks like.
    pub settings: SkinSettings,
    /// What takes imported coordinates to sized ones, axis by axis.
    pub size: DVec3,
    /// The middle of the model's box, sized.
    pub middle: Vec3,
    /// Half the longer side of that box across the upright axis, sized, mm.
    pub half_width_mm: f32,
    /// The faces of the body's mesh that may have a skin.
    pub faces: FaceSet,
    /// The painted area, where the skin is limited to one.
    pub paint: Option<Painted>,
    /// The places the skin fades out round.
    pub calm: Vec<Calm>,
}

impl SkinSettings {
    /// How far the point `at` is pushed, in millimetres outwards, never beyond `depth_mm` either
    /// way. `at` and `middle`, the middle of the model's box, are sized; `half_width_mm` is half
    /// the longer side of that box across the upright axis.
    pub fn push_mm(&self, at: Vec3, middle: Vec3, half_width_mm: f32) -> f32 {
        let value = match self.pattern {
            Pattern::Classic => noise::classic(self, at),
            Pattern::Perlin => noise::perlin(self, at),
            Pattern::Billow => noise::billow(self, at),
            Pattern::Ridged => noise::ridged(self, at),
            Pattern::Cells => noise::cells(self, at),
            Pattern::Ripple => self.ripple(at - middle, half_width_mm),
        };
        value.clamp(-1.0, 1.0) * self.depth_mm
    }

    /// How close points must stand to show the pattern, mm.
    pub fn step_mm(&self) -> f32 {
        let step = match self.pattern {
            Pattern::Classic => self.point_mm / 2.0,
            Pattern::Perlin | Pattern::Billow | Pattern::Ridged => {
                self.feature_mm / 2_f32.powi(self.detail as i32 - 1) / 4.0
            }
            Pattern::Cells => self.feature_mm / 4.0,
            Pattern::Ripple => self.wave_mm / 16.0,
        };
        step.clamp(0.05, 1.0)
    }

    /// A sine of the angle round the upright axis, from -1 to 1, a whole number of waves on the
    /// way round at `half_width_mm`. The waves shift by `shift` of a wave for each full
    /// `every_mm` of height. `from_middle` is measured from the middle of the model's box.
    fn ripple(&self, from_middle: Vec3, half_width_mm: f32) -> f32 {
        let waves = (TAU * half_width_mm / self.wave_mm).round().max(1.0);
        let band = (from_middle.z / self.every_mm).floor();
        // Only the part of a wave counts, which keeps the sine precise far up.
        let shifted = (self.shift * band).fract();
        (waves * from_middle.y.atan2(from_middle.x) + TAU * shifted).sin()
    }
}

impl Skin {
    /// How far the point `at` on face `face`, which faces `facing`, is pushed, in millimetres
    /// outwards; `at` and `facing` are sized. Zero on a face that has no skin and outside the
    /// painted area, and fading out towards a calm place.
    pub fn push_mm(&self, face: u32, at: Vec3, facing: Vec3) -> f32 {
        self.push_by(None, face, at, facing)
    }

    /// The balls of the painted area by place, for asking about many points.
    pub(crate) fn reach(&self) -> Option<Reach> {
        self.paint.as_ref().map(Painted::reach)
    }

    /// [`Skin::push_mm`], with the painted area asked by `reach` where one is given.
    pub(crate) fn push_by(&self, reach: Option<&Reach>, face: u32, at: Vec3, facing: Vec3) -> f32 {
        if self.covers(reach, face, at, facing) {
            self.amount_mm(at)
        } else {
            0.0
        }
    }

    /// Whether the point `at` on face `face`, which faces `facing`, has the skin.
    pub(crate) fn covers(&self, reach: Option<&Reach>, face: u32, at: Vec3, facing: Vec3) -> bool {
        let painted = |paint: &Painted| match reach {
            Some(reach) => paint.covers_by(reach, face, at, facing),
            None => paint.covers(face, at, facing),
        };
        self.faces.contains(face) && self.paint.as_ref().is_none_or(painted)
    }

    /// Whether the skin may move a point of the triangle `corners` of face `face`, which faces
    /// `facing`; all sized, `reach` as [`Skin::reach`] gives it.
    pub(crate) fn may_cover(
        &self,
        reach: Option<&Reach>,
        face: u32,
        corners: [Vec3; 3],
        facing: Vec3,
    ) -> bool {
        self.faces.contains(face)
            && self
                .paint
                .as_ref()
                .zip(reach)
                .is_none_or(|(paint, reach)| paint.may_cover(reach, face, corners, facing))
    }

    /// How far a point that has the skin is pushed, with the fading towards calm places.
    pub(crate) fn amount_mm(&self, at: Vec3) -> f32 {
        let share = self.calm.iter().fold(1.0_f32, |share, calm| {
            share.min(((at.distance(calm.at) - calm.radius_mm) / FADE_MM).clamp(0.0, 1.0))
        });
        share * self.settings.push_mm(at, self.middle, self.half_width_mm)
    }

    /// The skin of another mesh: `from` has for each of its faces the face of this mesh that it
    /// comes from, or `None`.
    pub fn carried(&self, from: &[Option<u32>]) -> Skin {
        Skin {
            faces: self.faces.carried(from),
            paint: self.paint.as_ref().map(|paint| paint.carried(from)),
            calm: self.calm.clone(),
            settings: self.settings.clone(),
            size: self.size,
            middle: self.middle,
            half_width_mm: self.half_width_mm,
        }
    }
}

/// The way a triangle with `corners`, millimetres on the plate, looks, level and of length 1;
/// `None` for a level triangle and one without an area.
pub(crate) fn level([a, b, c]: [DVec3; 3]) -> Option<DVec2> {
    let normal = (b - a).cross(c - a);
    let flat = normal.truncate();
    (flat.length() > 1e-6 * normal.length()).then(|| flat.normalize())
}

/// The way face `face` of `mesh` looks in sized coordinates.
pub(crate) fn sized_facing(mesh: &Mesh, face: u32, size: DVec3) -> Vec3 {
    let [a, b, c] = mesh
        .corners(face as usize)
        .map(|corner| corner.as_dvec3() * size);
    (b - a).cross(c - a).normalize_or_zero().as_vec3()
}
