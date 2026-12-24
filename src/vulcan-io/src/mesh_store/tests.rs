// SPDX-License-Identifier: AGPL-3.0-only
use std::fs;
use std::sync::Arc;

use glam::Vec3;
use vulcan_geom::Mesh;

use super::MeshStore;
use crate::{MeshIoError, recycle};

#[test]
fn a_mesh_file_round_trips_and_a_changed_byte_is_damaged() {
    let folder = std::env::temp_dir().join(format!("vulcan-io-store-{}", std::process::id()));
    let mesh = Mesh::new(vec![Vec3::ZERO, Vec3::X, Vec3::Y], vec![[0, 1, 2]]);
    let hash = mesh.hash();
    let store = MeshStore::new(folder.clone());
    store.add(hash, Arc::new(mesh.clone()));
    store.write_waiting().unwrap();
    assert_eq!(*store.get(hash).unwrap(), mesh);

    let mut bytes = fs::read(store.file(hash)).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(store.file(hash), bytes).unwrap();
    let damaged = store.get(hash);
    recycle(&folder).unwrap();
    assert!(matches!(damaged, Err(MeshIoError::Damaged { .. })));
}
