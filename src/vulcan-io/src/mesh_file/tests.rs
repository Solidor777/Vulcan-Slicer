// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the mesh file.

use glam::Vec3;
use vulcan_geom::Mesh;

use super::*;

/// A cube 10 mm across with its lowest corner at the origin.
fn cube() -> Mesh {
    let vertices = (0..8)
        .map(|i: u32| Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32) * 10.0)
        .collect();
    let faces = vec![
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    Mesh::new(vertices, faces)
}

/// The hash of [`cube`], whose faces have no numbers.
const PLAIN_CUBE: &str = "a6d9ea903f64ece920a09934bbea4d02d19265f477c8d8c28b237efcbb76c0d7";

#[test]
fn numbers_are_part_of_a_mesh_and_read_back_from_its_file() {
    let plain = cube();
    assert_eq!(plain.hash().to_hex().as_str(), PLAIN_CUBE);
    let numbered = cube().with_origins(vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7, 7]);
    assert_ne!(numbered.hash(), plain.hash());

    for mesh in [plain, numbered] {
        let mut bytes = Vec::new();
        write_mesh(&mut bytes, &mesh).expect("written to memory");
        let read = read_mesh(&mut bytes.as_slice()).expect("just written");
        assert_eq!(read, mesh);
        assert_eq!(read.hash(), mesh.hash());
    }
}
