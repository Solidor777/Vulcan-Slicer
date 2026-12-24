// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Tests for the triangle mesh.

use glam::{DVec3, Vec3};

use super::*;

#[test]
fn the_hash_is_that_of_the_documented_bytes() {
    // More bytes of corners and of triangles than are hashed at a time.
    let corners = 6000;
    let mesh = Mesh::new(
        (0..corners)
            .map(|i| Vec3::new(i as f32, 0.5, -1.0))
            .collect(),
        (0..corners).map(|i| [i, (i + 1) % corners, 0]).collect(),
    );
    let mut bytes = u64::from(corners).to_le_bytes().to_vec();
    let values = mesh.vertices.iter().flat_map(Vec3::to_array);
    bytes.extend(values.flat_map(f32::to_le_bytes));
    bytes.extend(u64::from(corners).to_le_bytes());
    bytes.extend(mesh.faces.iter().flatten().flat_map(|i| i.to_le_bytes()));
    assert_eq!(mesh.hash(), blake3::hash(&bytes));
}

#[test]
fn bounds_cover_every_vertex() {
    let quad = Mesh::new(
        vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 2.0),
            Vec3::new(0.0, 1.0, 2.0),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
    );
    let bounds = quad.bounds().expect("the mesh has vertices");
    assert_eq!(bounds.min, DVec3::ZERO);
    assert_eq!(bounds.max, DVec3::new(1.0, 1.0, 2.0));
}

#[test]
fn an_empty_mesh_has_no_bounds() {
    assert!(Mesh::default().bounds().is_none());
}
