// SPDX-License-Identifier: AGPL-3.0-only
//! Sets of faces of one mesh.

use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// Faces of one mesh, by their numbers, kept as sorted runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaceSet {
    /// Each run's first face and the face after its last. The runs rise and neither overlap nor
    /// touch.
    runs: Vec<[u32; 2]>,
}

impl FaceSet {
    /// The faces `0..count`; `count` is at most `u32::MAX`.
    pub fn all(count: usize) -> FaceSet {
        let end = count as u32;
        let runs = if end == 0 { Vec::new() } else { vec![[0, end]] };
        FaceSet { runs }
    }

    /// The faces `faces` gives, which must rise.
    pub fn of(faces: impl Iterator<Item = u32>) -> FaceSet {
        let mut runs: Vec<[u32; 2]> = Vec::new();
        for face in faces {
            match runs.last_mut() {
                Some(run) if run[1] == face => run[1] = face + 1,
                _ => runs.push([face, face + 1]),
            }
        }
        FaceSet { runs }
    }

    /// Whether `face` is in the set.
    pub fn contains(&self, face: u32) -> bool {
        let next = self.runs.partition_point(|run| run[1] <= face);
        self.runs.get(next).is_some_and(|run| run[0] <= face)
    }

    /// Whether the set has no faces.
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// The faces of another mesh whose source is in the set: `from` has for each of its faces the
    /// face of this mesh that it comes from, or `None`.
    pub fn carried(&self, from: &[Option<u32>]) -> FaceSet {
        let held = |source: &Option<u32>| source.is_some_and(|face| self.contains(face));
        FaceSet::of(
            (0..)
                .zip(from)
                .filter(|(_, source)| held(source))
                .map(|(face, _)| face),
        )
    }
}
