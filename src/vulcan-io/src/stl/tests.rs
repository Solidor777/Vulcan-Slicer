// SPDX-License-Identifier: AGPL-3.0-only
use std::fs;
use std::path::PathBuf;

use super::read_stl;
use crate::MeshIoError;

/// Reads `bytes` as a file named `knob.stl` in a folder of its own.
fn read(test: &str, bytes: &[u8]) -> Result<vulcan_geom::Mesh, MeshIoError> {
    let folder: PathBuf =
        std::env::temp_dir().join(format!("vulcan-io-{test}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("knob.stl");
    fs::write(&path, bytes).unwrap();
    let mesh = read_stl(&path, &mut |_| true);
    trash::delete(&folder).unwrap();
    mesh
}

/// A binary file with the given header that claims and holds `count` triangles.
fn binary(header: &[u8], count: u32) -> Vec<u8> {
    let mut bytes = vec![0; 80];
    bytes[..header.len()].copy_from_slice(header);
    bytes.extend(count.to_le_bytes());
    bytes.resize(84 + 50 * count as usize, 0);
    bytes
}

#[test]
fn a_text_file_reads() {
    let text = "solid knob\n facet normal 0 0 1\n  outer loop\n   vertex 0 0 0\n   \
                vertex 1 0 0\n   vertex 0 1 0\n  endloop\n endfacet\nendsolid knob\n";
    let mesh = read("text", text.as_bytes()).unwrap();
    assert_eq!(mesh.faces, [[0, 1, 2]]);
    assert_eq!(mesh.vertices[1].to_array(), [1.0, 0.0, 0.0]);
}

#[test]
fn a_binary_file_that_starts_with_solid_reads() {
    let mesh = read("solid", &binary(b"solid knob", 2)).unwrap();
    assert_eq!(mesh.faces.len(), 2);
}

#[test]
fn a_cut_short_file_says_so() {
    let mut bytes = binary(b"knob", 2);
    bytes.truncate(150);
    let error = read("short", &bytes).unwrap_err();
    assert_eq!(
        error.to_string(),
        "knob.stl ends too early. It may be a broken download."
    );
}

#[test]
fn an_empty_file_says_so() {
    let error = read("empty", b"").unwrap_err();
    assert_eq!(error.to_string(), "knob.stl has no triangles.");
}
