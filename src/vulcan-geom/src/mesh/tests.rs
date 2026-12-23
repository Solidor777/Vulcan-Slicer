// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Tests for the triangle mesh.

use glam::{DVec3, Vec3};

use super::*;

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
