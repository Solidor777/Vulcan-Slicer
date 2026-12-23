// SPDX-License-Identifier: AGPL-3.0-only
//! The axis-aligned box.

use glam::{DAffine3, DVec3};

use crate::Mesh;

#[cfg(test)]
mod tests;

/// An axis-aligned box, millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Box3 {
    /// The lowest corner, in millimetres.
    pub min: DVec3,
    /// The highest corner, in millimetres.
    pub max: DVec3,
}

impl Box3 {
    /// The smallest box around `points`, or `None` for none.
    pub fn of(points: impl IntoIterator<Item = DVec3>) -> Option<Box3> {
        let mut points = points.into_iter();
        let first = points.next()?;
        let start = Box3 {
            min: first,
            max: first,
        };
        Some(points.fold(start, |bounds, point| Box3 {
            min: bounds.min.min(point),
            max: bounds.max.max(point),
        }))
    }

    /// The box around both boxes.
    pub fn union(self, other: Box3) -> Box3 {
        Box3 {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    /// The middle of the box, in millimetres.
    pub fn centre(self) -> DVec3 {
        (self.min + self.max) * 0.5
    }

    /// The edge lengths along the three axes, in millimetres.
    pub fn size(self) -> DVec3 {
        self.max - self.min
    }

    /// The eight corners; bit 0, 1 and 2 of the index picks the highest x, y and z.
    pub fn corners(self) -> [DVec3; 8] {
        std::array::from_fn(|at| {
            let high = glam::BVec3::new(at & 1 != 0, at & 2 != 0, at & 4 != 0);
            DVec3::select(high, self.max, self.min)
        })
    }

    /// The box around this box's corners after `by`.
    pub fn transformed(self, by: &DAffine3) -> Box3 {
        let moved = self.corners().map(|corner| by.transform_point3(corner));
        moved.into_iter().fold(
            Box3 {
                min: moved[0],
                max: moved[0],
            },
            |bounds, point| {
                bounds.union(Box3 {
                    min: point,
                    max: point,
                })
            },
        )
    }
}

/// The exact box around the corners of `mesh` after `placement`, or `None` for a mesh without
/// corners. It reads every corner.
pub fn placed_bounds(mesh: &Mesh, placement: &DAffine3) -> Option<Box3> {
    Box3::of(
        mesh.vertices
            .iter()
            .map(|corner| placement.transform_point3(corner.as_dvec3())),
    )
}
