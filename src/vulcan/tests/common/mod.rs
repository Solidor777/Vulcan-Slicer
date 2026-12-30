// SPDX-License-Identifier: AGPL-3.0-only
//! The session of the tests as a list of commands, the records it must leave and the files it
//! reads and writes.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The folder of one test, which holds the test's files and goes to the recycle bin when the
/// test ends.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(test: &str) -> Folder {
        let name = format!("vulcan-{test}-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&root).unwrap();
        Folder(root)
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A panic here would hide the failure of a test that is already unwinding.
        if let Err(error) = vulcan_cmd::recycle(&self.0) {
            eprintln!("{} stays: {error}", self.0.display());
        }
    }
}

/// The sizes of the two imported meshes.
pub const FIRST: [f64; 3] = [10.0, 20.0, 30.0];
pub const SECOND: [f64; 3] = [10.0, 20.0, 30.0];

/// Where Import puts the two meshes on the plate of a project without a printer, side by side
/// 5 mm apart.
const FIRST_SHIFT: [f64; 3] = [87.5, 90.0, 0.0];
const SECOND_SHIFT: [f64; 3] = [102.5, 90.0, 0.0];

/// The faces of the tetrahedron with its right angle at the origin and its other corners `size`
/// away along x, y and z.
pub fn tetrahedron(size: [f64; 3]) -> [[[f64; 3]; 3]; 4] {
    let o = [0.0, 0.0, 0.0];
    let x = [size[0], 0.0, 0.0];
    let y = [0.0, size[1], 0.0];
    let z = [0.0, 0.0, size[2]];
    [[o, y, x], [o, x, z], [o, z, y], [x, y, z]]
}

/// The corners of an export after the session, with `first` as the size of the first model's mesh.
/// That model turns about the middle of the first imported box, first about Z and then, in the step
/// moved behind it, about X, each by a quarter turn.
pub fn exported(first: [f64; 3]) -> Vec<[f64; 3]> {
    let centre = [5.0, 10.0, 15.0];
    let turned = tetrahedron(first).into_iter().flatten().map(|p| {
        let [dx, dy, dz]: [f64; 3] = std::array::from_fn(|i| p[i] - centre[i]);
        let by = [-dy, -dz, dx];
        std::array::from_fn(|i| centre[i] + FIRST_SHIFT[i] + by[i])
    });
    let moved = tetrahedron(SECOND)
        .into_iter()
        .flatten()
        .map(|p| std::array::from_fn(|i| p[i] + SECOND_SHIFT[i]));
    turned.chain(moved).collect()
}

/// The commands of the session up to the save: import, group, add, re-order, preview, jump and
/// branch. `first` and `second` are the STL files.
pub fn session(first: &Path, second: &Path) -> Vec<(&'static str, Value)> {
    let quarter = std::f64::consts::FRAC_PI_2;
    let turn = |step: u64, angles: [f64; 3]| {
        let value = json!({ "rotation_rad": angles });
        json!({ "step": { "ref": step }, "name": { "text": "turn" }, "value": value })
    };
    let rename =
        |object: u64, name: &str| json!({ "object": { "ref": object }, "name": { "text": name } });
    let paths = json!({ "list": [{ "path": first }, { "path": second }] });
    vec![
        ("file.import", json!({ "paths": paths })),
        (
            "object.group",
            json!({ "objects": { "refs": [5, 8] }, "name": { "text": "Pair" } }),
        ),
        (
            "step.add",
            json!({ "model": { "ref": 5 }, "kind": { "text": "step.place" } }),
        ),
        ("step.set", turn(4, [quarter, 0.0, 0.0])),
        ("step.set", turn(10, [0.0, 0.0, quarter])),
        (
            "step.move",
            json!({ "step": { "ref": 10 }, "to": { "int": 2 } }),
        ),
        (
            "step.show",
            json!({ "model": { "ref": 5 }, "step": { "ref": 10 } }),
        ),
        ("object.rename", rename(5, "Left")),
        ("history.jump", json!({ "entry": { "int": 6 } })),
        ("object.rename", rename(8, "Right")),
    ]
}

/// The objects the session leaves: the id, the kind and the settings that the session decides.
pub fn records() -> Value {
    let quarter = std::f64::consts::FRAC_PI_2;
    let to = |id: u64| json!({ "ref": id });
    let text = |text: &str| json!({ "text": text });
    let about = |angles: [f64; 3]| json!({ "rotation_rad": angles });
    json!([
        { "id": 1, "kind": "step.slice", "values": {} },
        { "id": 2, "kind": "scene.plate", "values": { "last": to(1) } },
        { "id": 3, "kind": "step.import", "values": { "file_name": text("first.stl") } },
        { "id": 4, "kind": "step.place",
          "values": { "input": to(10), "turn": about([quarter, 0.0, 0.0]) } },
        { "id": 5, "kind": "scene.model",
          "values": { "name": text("first"), "parent": to(9), "last": to(4) } },
        { "id": 6, "kind": "step.import", "values": { "file_name": text("second.stl") } },
        { "id": 7, "kind": "step.place", "values": { "input": to(6) } },
        { "id": 8, "kind": "scene.model",
          "values": { "name": text("Right"), "parent": to(9), "last": to(7) } },
        { "id": 9, "kind": "scene.group", "values": { "name": text("Pair") } },
        { "id": 10, "kind": "step.place",
          "values": { "input": to(3), "turn": about([0.0, 0.0, quarter]) } },
    ])
}

/// Writes the tetrahedron of `size` as a binary STL file.
pub fn write_stl(path: &Path, size: [f64; 3]) {
    let faces = tetrahedron(size);
    let mut bytes = vec![0_u8; 80];
    bytes.extend(u32::try_from(faces.len()).unwrap().to_le_bytes());
    for face in faces {
        bytes.extend([0_u8; 12]);
        for value in face.into_iter().flatten() {
            bytes.extend((value as f32).to_le_bytes());
        }
        bytes.extend([0_u8; 2]);
    }
    std::fs::write(path, bytes).unwrap();
}

/// Writes a closed box from the origin to `size` as an ASCII STL.
pub fn write_box(path: &Path, size: [f64; 3]) {
    let corner = |index: usize| [0, 1, 2].map(|axis| [0.0, size[axis]][index >> axis & 1]);
    let mut text = String::from("solid box\n");
    for [a, b, c, d] in [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ] {
        for triangle in [[a, b, c], [a, c, d]] {
            text.push_str("facet normal 0 0 0\nouter loop\n");
            for [x, y, z] in triangle.map(corner) {
                text.push_str(&format!("vertex {x} {y} {z}\n"));
            }
            text.push_str("endloop\nendfacet\n");
        }
    }
    text.push_str("endsolid box\n");
    std::fs::write(path, text).unwrap();
}

/// Checks that the binary STL file at `path` has the corners `expected`, in any order, each
/// within 1e-4 mm.
pub fn assert_corners(path: &Path, mut expected: Vec<[f64; 3]>) {
    let bytes = std::fs::read(path).unwrap();
    let corners = bytes[84..].as_chunks::<50>().0.iter().flat_map(|face| {
        face[12..48].as_chunks::<12>().0.iter().map(|corner| {
            let at = |i: usize| f32::from_le_bytes(corner[4 * i..4 * i + 4].try_into().unwrap());
            [0, 1, 2].map(|i| f64::from(at(i)))
        })
    });
    for corner in corners {
        let near = |wanted: &[f64; 3]| (0..3).all(|i| (wanted[i] - corner[i]).abs() <= 1e-4);
        let found = expected.iter().position(near);
        let found = found.unwrap_or_else(|| panic!("an unexpected corner {corner:?}"));
        expected.swap_remove(found);
    }
    assert!(expected.is_empty(), "missing corners: {expected:?}");
}
