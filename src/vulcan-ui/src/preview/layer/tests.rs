// SPDX-License-Identifier: AGPL-3.0-only

use egui::epaint::Shape;
use vulcan_cmd::JobState;
use vulcan_cmd::engine::Ran;
use vulcan_graph::scene::{PLATE, SLICE};
use vulcan_graph::{KindId, ObjectId, Value};

use super::*;
use crate::fixtures::{PanelBench, scratch_dir};

/// Runs a job command and waits for it.
fn job(bench: &mut PanelBench, command: &str, settings: &[(&str, Value)]) {
    let Ran::Job(id) = bench.run(command, settings) else {
        panic!("{command} is a job");
    };
    bench.wait_until("the job ends", |engine| {
        !engine
            .jobs()
            .iter()
            .any(|job| job.id == id && job.state == JobState::Running)
    });
    bench.wait_for_steps();
}

fn first(bench: &PanelBench, kind: &str) -> ObjectId {
    let kind = KindId::parse(kind).unwrap();
    let document = bench.engine().session().editor().document();
    document.objects_of_kind(&kind).next().unwrap().id()
}

/// The layer panel over a disc 20 mm across on a machine whose pixels are longer than wide, with
/// the picture of one layer.
fn disc() -> (PanelBench, Arc<SeenLayer>) {
    let mut bench = PanelBench::new(Box::<LayerPanel>::default());
    let folder = scratch_dir();
    let path = folder.join("disc.stl");
    let rim = |at: u32| {
        let angle = f64::from(at) / 90.0 * std::f64::consts::TAU;
        [10.0 * angle.cos(), 10.0 * angle.sin()]
    };
    let mut text = String::from("solid disc\n");
    let mut face = |corners: [[f64; 3]; 3]| {
        text.push_str("facet normal 0 0 0\nouter loop\n");
        for [x, y, z] in corners {
            text.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        text.push_str("endloop\nendfacet\n");
    };
    for at in 0..90 {
        let ([ax, ay], [bx, by]) = (rim(at), rim((at + 1) % 90));
        face([[0.0, 0.0, 0.0], [bx, by, 0.0], [ax, ay, 0.0]]);
        face([[0.0, 0.0, 2.0], [ax, ay, 2.0], [bx, by, 2.0]]);
        face([[ax, ay, 0.0], [bx, by, 0.0], [bx, by, 2.0]]);
        face([[ax, ay, 0.0], [bx, by, 2.0], [ax, ay, 2.0]]);
    }
    text.push_str("endsolid disc\n");
    std::fs::write(&path, text).unwrap();
    job(
        &mut bench,
        "file.import",
        &[("paths", Value::List(vec![Value::Path(path)]))],
    );

    let plate = first(&bench, PLATE);
    let on_plate = |name: &str| {
        [
            ("plate", Value::Ref(Some(plate))),
            ("name", Value::Text(name.to_owned())),
        ]
    };
    bench.run("plate.set_machine", &on_plate("Elegoo Saturn 3"));
    job(
        &mut bench,
        "plate.arrange",
        &[("plate", Value::Ref(Some(plate)))],
    );
    let resin = [
        ("kind", Value::Choice("resin".to_owned())),
        ("name", Value::Text("My grey".to_owned())),
    ];
    bench.run("profile.new", &resin);
    bench.run("plate.set_resin", &on_plate("My grey"));
    let step = Value::Ref(Some(first(&bench, SLICE)));
    let height = [
        ("step", step),
        ("name", Value::Text("layer_height".to_owned())),
        ("value", Value::mm(0.05)),
    ];
    bench.run("step.set", &height);
    bench.wait_until("the layers are counted", |engine| {
        engine.slice(plate).layers > 0
    });
    bench.harness.state_mut().engine_mut().look_at(plate, 5);
    bench.wait_until("the layer is drawn", |engine| {
        engine.seen_layer(plate).is_some()
    });
    let seen = bench.engine().seen_layer(plate).unwrap();
    (bench, seen)
}

/// The sides of the edge drawn round the build area, screen points.
fn build_area(bench: &PanelBench) -> [f32; 2] {
    let grey = Color32::from_gray(110);
    let found = bench
        .harness
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(shape) if shape.stroke.color == grey => Some(shape.rect),
            _ => None,
        });
    let rect = found.expect("the build area has an edge");
    [rect.width(), rect.height()]
}

/// The first and the last lit column and row of a picture of `dots` dots a side.
fn lit(grey: &[u8], dots: usize) -> [[usize; 2]; 2] {
    let at: Vec<[usize; 2]> = (0..grey.len())
        .filter(|&dot| grey[dot] > 0)
        .map(|dot| [dot % dots, dot / dots])
        .collect();
    [0, 1].map(|axis| {
        let along = at.iter().map(|at| at[axis]);
        [along.clone().min().unwrap(), along.max().unwrap()]
    })
}

#[test]
fn long_pixels_are_shown_as_long_as_they_are() {
    let (bench, seen) = disc();
    // The pixels of the Saturn 3 are 19 µm wide and 24 µm long.
    let tall = 24.0 / 19.0;

    // The build area has the shape of the plate, 218.88 mm by 122.88 mm.
    let [width, height] = build_area(&bench);
    assert!(
        (width / height - 218.88 / 122.88).abs() < 0.01,
        "{width} by {height}"
    );

    let mut look = Look {
        zoom: 0.3,
        centre: middle(&seen),
    };
    let part = look.part([600.0, 600.0], tall, false);
    let [columns, rows] = lit(&greys(&seen, part), 600);
    let across = columns[1] - columns[0];
    let down = rows[1] - rows[0];
    assert!(
        across > 300 && across.abs_diff(down) <= 2,
        "{across} by {down}"
    );

    // Zooming keeps still what is under the pointer, and a drag moves by what was dragged.
    let off = [100.0, -200.0];
    let under = |look: Look| {
        let part = look.part([600.0, 600.0], tall, false);
        let scale = [look.zoom, look.zoom * tall];
        [0, 1].map(|axis| part.from[axis] + (300.0 + off[axis]) / scale[axis])
    };
    let before = under(look);
    look.zoom_by(2.0, off, [0.1, 64.0], tall);
    let after = under(look);
    look.pan([60.0, 60.0], tall);
    let panned = under(look);
    for (axis, scale) in [0.6, 0.6 * tall].into_iter().enumerate() {
        assert!((after[axis] - before[axis]).abs() < 1e-9, "axis {axis}");
        assert!(
            (panned[axis] - after[axis] - 60.0 / scale).abs() < 1e-9,
            "axis {axis}"
        );
    }
}
