// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The indexed triangle mesh.

use glam::Vec3;

use crate::Box3;

#[cfg(test)]
mod tests;

/// The hash of a mesh's corners and triangles.
pub type MeshHash = blake3::Hash;

/// An indexed triangle mesh in its own coordinates, millimetres.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    /// The corner positions, in millimetres.
    pub vertices: Vec<Vec3>,
    /// The triangles, each three indices into `vertices`.
    pub faces: Vec<[u32; 3]>,
}

impl Mesh {
    /// A mesh of the given corners and triangles.
    pub fn new(vertices: Vec<Vec3>, faces: Vec<[u32; 3]>) -> Mesh {
        Mesh { vertices, faces }
    }

    /// Whether the mesh has no triangles.
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// The three corners of triangle `face`, which must be in range.
    pub fn corners(&self, face: usize) -> [Vec3; 3] {
        self.faces[face].map(|corner| self.vertices[corner as usize])
    }

    /// The axis-aligned box around all corners, or `None` for a mesh without corners.
    pub fn bounds(&self) -> Option<Box3> {
        Box3::of(self.vertices.iter().map(|corner| corner.as_dvec3()))
    }

    /// The BLAKE3 hash of the corner count, the corners, the triangle count and the triangles,
    /// all little-endian, the counts as 64-bit numbers.
    pub fn hash(&self) -> MeshHash {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&(self.vertices.len() as u64).to_le_bytes());
        for corner in &self.vertices {
            for value in corner.to_array() {
                hasher.update(&value.to_le_bytes());
            }
        }
        hasher.update(&(self.faces.len() as u64).to_le_bytes());
        for face in &self.faces {
            for index in face {
                hasher.update(&index.to_le_bytes());
            }
        }
        hasher.finalize()
    }

    /// The memory the corners and triangles hold, in bytes.
    pub fn bytes(&self) -> u64 {
        (self.vertices.capacity() * size_of::<Vec3>()
            + self.faces.capacity() * size_of::<[u32; 3]>()) as u64
    }
}
