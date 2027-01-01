// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::Arc;

use glam::Vec3;
use vulcan_geom::Mesh;
use vulcan_graph::scene::SLICE;
use vulcan_graph::{ParamName, Unit, Value};

use crate::slice::tests::{Folder, Plate, first, resin};
use crate::slice::{SliceState, SlicedBody};

fn sliced_body(plate: &mut Plate) -> Arc<SlicedBody> {
    let id = plate.plate;
    plate.engine.want_body(id, true);
    plate.pump_until(|engine| engine.sliced_body(id).is_some());
    plate.engine.sliced_body(id).unwrap()
}

/// The room inside a closed mesh, cubic millimetres.
fn volume_mm3(mesh: &Mesh) -> f32 {
    let cone = |face: &[u32; 3]| {
        let [a, b, c] = face.map(|corner| mesh.vertices[corner as usize]);
        a.dot(b.cross(c)) / 6.0
    };
    mesh.faces.iter().map(cone).sum()
}

fn leftmost(mesh: &Mesh) -> f32 {
    let x = mesh.vertices.iter().map(|at| at.x);
    x.fold(f32::INFINITY, f32::min)
}

fn rightmost(mesh: &Mesh) -> f32 {
    mesh.vertices.iter().map(|at| at.x).fold(0.0, f32::max)
}

#[test]
fn the_body_has_the_hollow_and_lacks_the_speck_that_is_not_printed() {
    let folder = Folder::new("body");
    // A box of 5 x 5 x 2 mm with a closed room of 3 x 3 x 1 mm, and a speck afloat beside it.
    let at = Vec3::new(8.0, 2.0, 1.0);
    let boxes = [
        (Vec3::ZERO, Vec3::new(5.0, 5.0, 2.0)),
        (Vec3::new(4.0, 1.0, 0.5), Vec3::new(1.0, 4.0, 1.5)),
        (at, at + Vec3::new(0.2262, 0.4458, 0.1)),
    ];
    let mut plate = Plate::holding(&folder, 2, &resin(""), &boxes);
    let machine = vulcan_profile::photon_p1_max();
    let pixels = ["pixels_x", "pixels_y"].map(|setting| {
        let value = machine.values[&ParamName::new(setting).unwrap()].clone();
        (setting, value)
    });
    plate.set_machine(&pixels);
    let step = first(&plate.engine, SLICE);
    let speck = Value::Number {
        value: 0.2,
        unit: Unit::SquareMillimetre,
    };
    plate.set_step(step, "remove_specks", speck);
    plate.settle();
    plate.slice();

    let body = sliced_body(&mut plate);

    // 50 cubic millimetres of box less 9 of room, in cells of about 0.15 mm.
    let volume = volume_mm3(&body.cured);
    assert!((39.0..45.0).contains(&volume), "{volume}");
    // The box is 5 mm wide and the speck starts 8 mm right of its left side.
    let left = leftmost(&body.cured);
    assert!(rightmost(&body.cured) - left < 6.0);
    assert!(rightmost(body.removed.as_ref().unwrap()) - left > 8.0);

    // The body stays while its plate is shown, and goes when another one is.
    let id = plate.plate;
    plate.engine.want_body(id, false);
    assert!(plate.engine.holds_body(id));
    plate.engine.want_body(step, false);
    assert!(!plate.engine.holds_body(id));
}

#[test]
fn an_edit_does_not_leave_the_old_body_as_the_new_one() {
    let folder = Folder::new("old_body");
    let cube = [(Vec3::ZERO, Vec3::new(5.0, 5.0, 2.0))];
    let mut plate = Plate::holding(&folder, 2, &resin(""), &cube);
    plate.slice();
    let old = sliced_body(&mut plate);

    plate.move_box(20.0);
    plate.settle();

    let id = plate.plate;
    assert!(matches!(
        plate.engine.slice(id).state,
        SliceState::OutOfDate { .. }
    ));
    plate.engine.want_body(id, true);
    assert!(plate.engine.sliced_body(id).is_none());
    plate.slice();
    let new = sliced_body(&mut plate);
    assert!(rightmost(&new.cured) > rightmost(&old.cured) + 10.0);
}
