// SPDX-License-Identifier: AGPL-3.0-only
//! The session of the tests as a list of commands, and the records it must leave.

use std::path::Path;

use serde_json::{Value, json};

/// The sizes of the two imported meshes and of the one that replaces the first.
pub const FIRST: [f64; 3] = [10.0, 20.0, 30.0];
pub const SECOND: [f64; 3] = [10.0, 20.0, 30.0];
pub const REPLACEMENT: [f64; 3] = [4.0, 6.0, 8.0];

/// Where Import puts the two meshes on the default plate, side by side 5 mm apart.
const FIRST_SHIFT: [f64; 3] = [130.348, 97.136, 0.0];
const SECOND_SHIFT: [f64; 3] = [145.348, 97.136, 0.0];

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
        ("file.import_stl", json!({ "paths": paths })),
        (
            "object.group",
            json!({ "objects": { "refs": [4, 7] }, "name": { "text": "Pair" } }),
        ),
        (
            "step.add",
            json!({ "model": { "ref": 4 }, "kind": { "text": "step.place" } }),
        ),
        ("step.set", turn(3, [quarter, 0.0, 0.0])),
        ("step.set", turn(9, [0.0, 0.0, quarter])),
        (
            "step.move",
            json!({ "step": { "ref": 9 }, "to": { "int": 2 } }),
        ),
        (
            "step.show",
            json!({ "model": { "ref": 4 }, "step": { "ref": 9 } }),
        ),
        ("object.rename", rename(4, "Left")),
        ("history.jump", json!({ "entry": { "int": 6 } })),
        ("object.rename", rename(7, "Right")),
    ]
}

/// The objects the session leaves: the id, the kind and the settings that the session decides.
pub fn records() -> Value {
    let quarter = std::f64::consts::FRAC_PI_2;
    let to = |id: u64| json!({ "ref": id });
    let text = |text: &str| json!({ "text": text });
    let about = |angles: [f64; 3]| json!({ "rotation_rad": angles });
    json!([
        { "id": 1, "kind": "scene.plate", "values": {} },
        { "id": 2, "kind": "step.import", "values": { "file_name": text("first.stl") } },
        { "id": 3, "kind": "step.place",
          "values": { "input": to(9), "turn": about([quarter, 0.0, 0.0]) } },
        { "id": 4, "kind": "scene.model",
          "values": { "name": text("first"), "parent": to(8), "last": to(3) } },
        { "id": 5, "kind": "step.import", "values": { "file_name": text("second.stl") } },
        { "id": 6, "kind": "step.place", "values": { "input": to(5) } },
        { "id": 7, "kind": "scene.model",
          "values": { "name": text("Right"), "parent": to(8), "last": to(6) } },
        { "id": 8, "kind": "scene.group", "values": { "name": text("Pair") } },
        { "id": 9, "kind": "step.place",
          "values": { "input": to(2), "turn": about([0.0, 0.0, quarter]) } },
    ])
}
