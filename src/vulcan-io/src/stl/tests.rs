// SPDX-License-Identifier: AGPL-3.0-only
use std::fs;
use std::path::PathBuf;

use glam::DAffine3;
use vulcan_geom::{Mesh, weld};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::{read_stl, write_stl};
use crate::{MeshIoError, recycle};

/// Reads `bytes` as a file named `knob.stl` in a folder of its own.
fn read(test: &str, bytes: &[u8]) -> Result<Mesh, MeshIoError> {
    let folder: PathBuf =
        std::env::temp_dir().join(format!("vulcan-io-{test}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("knob.stl");
    fs::write(&path, bytes).unwrap();
    let mesh = read_stl(&path, &mut |_| true);
    recycle(&folder).unwrap();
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

/// A text facet with the given normal and its first corner at the origin.
fn facet(normal: &str) -> String {
    format!(
        "facet normal {normal}\n outer loop\n  vertex 0 0 0\n  vertex 1 0 0\n  \
         vertex 0 1 0\n endloop\nendfacet\n"
    )
}

#[test]
fn text_files_of_other_programs_read_and_faulty_files_say_why() {
    let up = facet("0 0 1");
    let solid = format!("solid a\n{up}endsolid a\n");
    let short = "knob.stl ends too early. It may be a broken download.";
    let not_stl = "knob.stl is not an STL file.";
    let mut name = b"solid Kn\xF6pfe\n".to_vec();
    name.extend(format!("{up}endsolid Kn\u{f6}pfe\n").bytes());
    let mut cut_binary = binary(b"solid knob", 20);
    cut_binary.truncate(700);
    let cases: [(&str, Vec<u8>, Result<usize, &str>); 9] = [
        ("several", format!("{solid}{solid}").into(), Ok(2)),
        ("bare", format!("solid\n{up}endsolid\n").into(), Ok(1)),
        (
            "capitals",
            format!("SOLID x\n{up}ENDSOLID x\n").into(),
            Ok(1),
        ),
        ("name", name, Ok(1)),
        (
            "normals",
            format!(
                "solid\n{}{}endsolid\n",
                facet("nan nan nan"),
                facet("-1.#IND -1.#IND -1.#IND")
            )
            .into(),
            Ok(2),
        ),
        ("cut-line", solid[..solid.len() / 2].into(), Err(short)),
        ("cut-after-facet", format!("solid\n{up}").into(), Err(short)),
        ("cut-binary", cut_binary, Err(short)),
        (
            "other",
            b"v 0 0 0\nv 1 0 0\nf 1 2 3\n".to_vec(),
            Err(not_stl),
        ),
    ];
    for (case, bytes, expected) in cases {
        let found = read(case, &bytes)
            .map(|mesh| mesh.faces.len())
            .map_err(|error| error.to_string());
        assert_eq!(found, expected.map_err(str::to_owned), "{case}");
    }
}

#[test]
fn a_triangle_with_a_corner_that_is_not_finite_is_left_out() {
    let mut bytes = binary(b"knob", 2);
    // The x of the second and third corner of the first triangle, then of those of the second.
    for (at, value) in [(108, 1.0), (124, 1.0), (158, f32::NAN), (174, 1.0)] {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let soup = read("nan", &bytes).unwrap();
    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "join", move |context| {
        weld::join_equal_corners(&soup, context)
    });
    let TaskEnd::Done(Ok(joined)) = task.wait() else {
        panic!("the join was neither cancelled nor broken");
    };
    assert_eq!(joined.left_out, 1);
    assert!(joined.mesh.vertices.iter().all(|corner| corner.is_finite()));
}

#[test]
fn a_text_corner_written_as_nan_with_a_note_leaves_its_triangle_out() {
    let up = facet("0 0 1");
    let broken = up.replace("vertex 1 0 0", "vertex -nan(ind) 0 0");
    let text = format!("solid\n{up}{broken}endsolid\n");
    let soup = read("noted-nan", text.as_bytes()).unwrap();
    assert_eq!(soup.faces.len(), 2);
    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "join", move |context| {
        weld::join_equal_corners(&soup, context)
    });
    let TaskEnd::Done(Ok(joined)) = task.wait() else {
        panic!("the join was neither cancelled nor broken");
    };
    assert_eq!(joined.left_out, 1);
}

#[test]
fn a_stopped_export_leaves_nothing() {
    let folder = std::env::temp_dir().join(format!("vulcan-io-stop-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let soup = read("stop-source", &binary(b"knob", 8192)).unwrap();
    let mut calls = 0;
    let stopped = write_stl(
        &folder.join("part.stl"),
        &[(soup.into(), DAffine3::IDENTITY)],
        &mut |_| {
            calls += 1;
            calls < 2
        },
    );
    let files = fs::read_dir(&folder).unwrap().count();
    recycle(&folder).unwrap();
    assert!(matches!(stopped, Err(MeshIoError::Stopped)));
    assert_eq!(files, 0);
}
