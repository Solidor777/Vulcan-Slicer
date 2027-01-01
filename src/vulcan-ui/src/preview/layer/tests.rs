// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::BTreeSet;
use std::time::Instant;

use egui::epaint::Shape;
use egui_kittest::kittest::Queryable;
use glam::DVec3;
use vulcan_cmd::checks::CheckState;
use vulcan_cmd::engine::Ran;
use vulcan_cmd::slice::{LayerRepair, PixelRun, Run, distance_mm, wall_mm};
use vulcan_cmd::{Issue, IssueKind, JobState, Mod};
use vulcan_graph::scene::{MODEL, PLATE, SLICE};
use vulcan_graph::{KindId, ObjectId, Value};

use super::*;
use crate::View3dUiMod;
use crate::fixtures::{PanelBench, scratch_dir};
use crate::lists::issues::kind_colour;
use crate::preview::PreviewUiMod;
use crate::theme::{Base, Role, contrast_ratio, stock};

/// The colours of the dark theme's layer picture.
fn inks() -> Inks {
    Inks::new(|role| stock(Base::Dark, role))
}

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
    on_saturn(&text, 5)
}

/// The layer panel over the ASCII STL `text` on a Saturn 3, with the picture of layer `layer`.
fn on_saturn(text: &str, layer: u32) -> (PanelBench, Arc<SeenLayer>) {
    let commands: Vec<Box<dyn Mod>> =
        vec![Box::new(PreviewUiMod), Box::new(View3dUiMod::default())];
    let mut bench = PanelBench::with_mods(Box::<LayerPanel>::default(), commands);
    let folder = scratch_dir();
    let path = folder.join("model.stl");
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
    bench.harness.state_mut().engine_mut().look_at(plate, layer);
    bench.wait_until("the layer is drawn", |engine| {
        engine.seen_layer(plate).is_some()
    });
    let seen = bench.engine().seen_layer(plate).unwrap();
    (bench, seen)
}

/// The sides of the edge drawn round the build area, screen points.
fn build_area(bench: &PanelBench) -> [f32; 2] {
    let grey = theme::colour(&bench.harness.ctx, Role::Grid);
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
fn a_layer_not_drawn_yet_is_named_and_the_picture_of_another_dimmed() {
    // Nothing here asks the engine for a picture, so that of layer 6 stays.
    let (mut bench, _) = disc();
    bench.run("view.layer", &[("layer", Value::Int(9))]);
    let deadline = Instant::now() + Duration::from_secs(60);
    // A worker makes the picture, so how many frames pass before it shows is not known.
    let dimmed = loop {
        bench.harness.step();
        let dimmed = bench.harness.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Mesh(mesh)
                if mesh.vertices.iter().all(|at| at.color == Color32::from_gray(OLD_TINT)))
        });
        if dimmed || Instant::now() > deadline {
            break dimmed;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(dimmed, "the picture of another layer is not dimmed");
    bench.harness.get_by_label("Layer 10 of 40");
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
    let [columns, rows] = lit(&greys(&seen.runs, part), 600);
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

/// The layer panel over a slab with a second slab floating beside it, which is an island on its
/// lowest layer, with the picture of that layer, and the island.
fn island() -> (PanelBench, Arc<SeenLayer>, Issue) {
    let mut text = String::from("solid two\n");
    for [x0, x1, z0, z1] in [[0.0, 10.0, 0.0, 2.0], [20.0, 26.0, 1.0, 2.0]] {
        let corner = |at: usize| {
            let x = if at & 1 == 0 { x0 } else { x1 };
            let y = if at & 2 == 0 { 0.0 } else { 6.0 };
            let z = if at & 4 == 0 { z0 } else { z1 };
            format!("vertex {x} {y} {z}\n")
        };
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
                text.extend(triangle.map(corner));
                text.push_str("endloop\nendfacet\n");
            }
        }
    }
    text.push_str("endsolid two\n");
    // The floating slab starts 1 mm up, the 21st layer of 0.05 mm.
    let (mut bench, seen) = on_saturn(&text, 20);
    let plate = first(&bench, PLATE);
    bench.wait_until("the layers are checked", |engine| {
        let list = engine.issues(plate);
        list.state == CheckState::Ready && !list.issues.is_empty()
    });
    let list = bench.engine().issues(plate);
    let island = list
        .issues
        .iter()
        .find(|issue| issue.kind == IssueKind::Island);
    let island = island.expect("the floating slab is an island").clone();
    (bench, seen, island)
}

/// A layer of 8 by 4 pixels in which the columns `lit` are cured, with what was removed from it.
fn layer(lit: &[u32], removed: Vec<PixelRun>) -> Arc<SeenLayer> {
    let grey = |at: u32| if lit.contains(&(at % 8)) { 255 } else { 0 };
    let runs = (0..32).map(|at| Run {
        length: 1,
        grey: grey(at),
    });
    Arc::new(SeenLayer {
        index: 5,
        z_mm: 0.275,
        area_mm2: 0.0,
        runs: LayerRuns::from_runs(8, 4, runs),
        later: Vec::new(),
        models: BTreeSet::new(),
        repair: LayerRepair {
            removed,
            ..LayerRepair::default()
        },
        old: false,
    })
}

/// All of `seen`, a dot to a pixel, compared as `compare` says with `near`.
fn scene(seen: Arc<SeenLayer>, compare: Compare, near: Vec<(i32, Arc<SeenLayer>)>) -> Scene {
    Scene {
        seen,
        near,
        compare,
        split: 4,
        layers: 100,
        issues: Arc::new(IssueList {
            state: CheckState::Ready,
            issues: Vec::new(),
            unchecked: Vec::new(),
        }),
        chosen: None,
        pixel_mm: [1.0; 2],
        heights: LayerHeights::default(),
        part: Part {
            from: [0.0; 2],
            zoom: 1.0,
            tall: 1.0,
            size: [8, 4],
            mirrored: false,
            turn: Turn::default(),
        },
        outlines: [false; 8],
        filter: LayerFilter::None,
        map: false,
        inks: inks(),
    }
}

#[test]
fn a_layer_stays_black_and_white_in_the_light_theme() {
    let seen = layer(&[1], Vec::new());
    let mut scene = scene(seen, Compare::default(), Vec::new());
    scene.inks = Inks::new(|role| stock(Base::Light, role));
    let dots = scene.colours();
    let [uncured_dot, cured_dot] = [dots[0], dots[1]].map(|dot| [dot.r(), dot.g(), dot.b()]);
    assert_eq!(uncured_dot, [0, 0, 0]);
    assert_eq!(cured_dot, [255, 255, 255]);
}

/// The mark of every kind of issue, chosen or not, can be seen on the black or white pixels it
/// covers, and so can the lines to it on both.
#[test]
fn the_mark_of_an_issue_can_be_seen_on_the_layer() {
    for base in [Base::Dark, Base::Light] {
        for kind in IssueKind::ALL {
            let colour = stock(base, theme::issue_role(kind));
            for chosen in [false, true] {
                if let Some((under, tint)) = marks::tint(kind, colour, chosen) {
                    let ratio = contrast_ratio(tint.on(under), under);
                    assert!(ratio >= 3.0, "{base:?} {kind:?} {chosen}: {ratio}");
                }
            }
            for under in [Color32::BLACK, Color32::WHITE] {
                let ratio = contrast_ratio(marks::line_colour(colour), under);
                assert!(ratio >= 3.0, "{base:?} {kind:?} line on {under:?}: {ratio}");
            }
        }
    }
}

#[test]
fn a_pixel_only_in_the_layer_below_is_blue() {
    let compare = Compare {
        with: With::Below,
        layers: 0,
    };
    let below = layer(&[1, 2], Vec::new());
    let dots = scene(layer(&[2, 3], Vec::new()), compare, vec![(-1, below)]).colours();
    let blue = stock(Base::Dark, Role::Below);
    let (white, black) = (Color32::from_gray(255), Color32::from_gray(0));
    assert_eq!(dots[..5], [black, blue, white, white, black]);
}

#[test]
fn a_removed_pixel_is_red() {
    let removed = PixelRun {
        row: 1,
        x0: 6,
        x1: 7,
        grey: 80,
    };
    let dots = scene(layer(&[1], vec![removed]), Compare::default(), Vec::new()).colours();
    assert_eq!(dots[8 + 6], stock(Base::Dark, Role::Removed));
    assert_eq!(dots[8 + 5], Color32::from_gray(0));
    assert_eq!(dots[6], Color32::from_gray(0));
}

#[test]
fn the_split_follows_its_line() {
    let compare = Compare {
        with: With::Split,
        layers: -1,
    };
    let near = vec![(-1, layer(&[1, 6], Vec::new()))];
    let mut split = scene(layer(&[2, 5], Vec::new()), compare, near);
    let lit = |scene: &Scene| -> Vec<usize> {
        let dots = scene.colours();
        (0..8)
            .filter(|&x| dots[x] != Color32::from_gray(0))
            .collect()
    };
    assert_eq!(lit(&split), [2, 6]);
    split.split = 6;
    assert_eq!(lit(&split), [2, 5, 6]);

    // In the panel the other layer is drawn and the line goes where it is dragged.
    let (mut bench, _) = disc();
    let settings = [
        ("with", Value::Choice("split".to_owned())),
        ("layers", Value::Int(-1)),
    ];
    bench.run("preview.compare", &settings);
    let plate = first(&bench, PLATE);
    bench.wait_until("the layer below is drawn", |engine| {
        engine.seen_near(plate, -1).is_some()
    });
    assert_eq!(bench.engine().seen_near(plate, -1).unwrap().index, 4);
    let line = |bench: &PanelBench| bench.harness.get_by_label("Split line").rect().center();
    let from = line(&bench);
    bench.harness.drag_at(from);
    bench.draw();
    bench.harness.drop_at(from + egui::vec2(100.0, 0.0));
    bench.draw();
    let moved = line(&bench).x - from.x;
    assert!((moved - 100.0).abs() < 1.0, "{moved}");
}

#[test]
fn a_click_on_a_marked_pixel_chooses_the_issue() {
    let (mut bench, seen, island) = island();
    let [across, long] = [
        218.88 / f64::from(seen.runs.width()),
        122.88 / f64::from(seen.runs.height()),
    ];
    let middle_mm = (island.around.min + island.around.max) / 2.0;
    let at = [
        middle_mm.x / across,
        f64::from(seen.runs.height()) - middle_mm.y / long,
    ];
    // The whole layer is fitted into the picture.
    let rect = bench.harness.get_by_label("Layer picture").rect();
    let layer = [seen.runs.width(), seen.runs.height()].map(f64::from);
    let tall = long / across;
    let zoom =
        (f64::from(rect.width()) / layer[0]).min(f64::from(rect.height()) / (layer[1] * tall));
    let off = egui::vec2(
        ((at[0] - layer[0] / 2.0) * zoom) as f32,
        ((at[1] - layer[1] / 2.0) * zoom * tall) as f32,
    );
    let whole = build_area(&bench)[0];
    assert_eq!(bench.engine().session().issue(), None);
    let position = rect.center() + off;
    bench.harness.hover_at(position);
    bench.harness.drag_at(position);
    bench.harness.drop_at(position);
    bench.draw();
    assert_eq!(bench.engine().session().issue(), Some(island.key.as_str()));
    // The picture has moved to it.
    let near = build_area(&bench)[0];
    assert!(near > 5.0 * whole, "{whole} to {near}");
}

#[test]
fn an_issue_is_marked_on_a_mirrored_screen_too() {
    let (bench, seen, island) = island();
    let issues = bench.engine().issues(first(&bench, PLATE));
    let pixel_mm = [
        218.88 / f64::from(seen.runs.width()),
        122.88 / f64::from(seen.runs.height()),
    ];
    let marks = Marks {
        issues: &issues,
        chosen: None,
        pixel_mm,
        heights: LayerHeights::default(),
    };
    // A dot to each pixel of the box round the island, on the Saturn 3's mirrored screen.
    let corners = marks.box_px(&island, seen.runs.height());
    let size = [0, 1].map(|axis| (corners[1][axis] - corners[0][axis]).round() as u32);
    let part = Part {
        from: corners[0].map(f64::round),
        zoom: 1.0,
        tall: 1.0,
        size,
        mirrored: true,
        turn: Turn::default(),
    };
    let grey = greys(&seen.runs, part);
    let mut dots: Vec<Color32> = grey.iter().map(|&grey| Color32::from_gray(grey)).collect();
    marks.colour(&mut dots, &grey, &seen, part, &inks());
    let marked = dots.iter().filter(|dot| dot.r() > dot.b()).count();
    assert!(marked * 10 > dots.len() * 9, "{marked} of {}", dots.len());
    let inside = corners[0].map(|corner| corner + 5.0);
    assert_eq!(
        marks.at(&seen, inside, true).map(|issue| &issue.key),
        Some(&island.key)
    );
}

#[test]
fn a_measured_distance_holds_when_turned() {
    let pixel_mm = [0.05, 0.1];
    let [a, b] = [[10.0, 20.0], [40.0, 60.0]];
    for (turned, flipped, across) in [
        (false, false, 120.0),
        (true, false, -320.0),
        (false, true, -120.0),
        (true, true, 320.0),
    ] {
        let frame = Frame {
            part: Part {
                from: [3.0, 7.0],
                zoom: 4.0,
                tall: 2.0,
                size: [400, 600],
                mirrored: false,
                turn: Turn { turned, flipped },
            },
            rect: Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 600.0)),
            ppp: 1.0,
        };
        let shown = [frame.at(a), frame.at(b)];
        assert!((shown[1].x - shown[0].x - across).abs() < 1e-3, "{shown:?}");
        let [from, to] = shown.map(|at| frame.place(at));
        let length = distance_mm(from, to, pixel_mm);
        assert!((length - 1.5_f64.hypot(4.0)).abs() < 1e-4, "{length}");
    }
}

/// A layer of `size` pixels in which those that `lit` accepts are cured.
fn drawn([width, height]: [u32; 2], lit: impl Fn(u32, u32) -> bool) -> LayerRuns {
    let runs = (0..width * height).map(|at| Run {
        length: 1,
        grey: if lit(at % width, at / width) { 255 } else { 0 },
    });
    LayerRuns::from_runs(width, height, runs)
}

#[test]
fn a_wall_of_ten_pixels_measures_its_width() {
    let wall = drawn([20, 40], |x, _| (5..15).contains(&x));
    let across = wall_mm(&wall, false, [7.5, 20.5], [0.05, 0.1]).unwrap();
    assert!((across - 0.5).abs() < 1e-9, "{across}");
    assert_eq!(wall_mm(&wall, false, [2.5, 20.5], [0.05, 0.1]), None);
}

#[test]
fn the_distance_filter_is_brightest_in_the_middle() {
    let square = |x| (4..15).contains(&x);
    let seen = SeenLayer {
        runs: drawn([20, 20], |x, y| square(x) && square(y)),
        ..(*layer(&[], Vec::new())).clone()
    };
    let part = Part {
        from: [0.0; 2],
        zoom: 1.0,
        tall: 1.0,
        size: [20, 20],
        mirrored: false,
        turn: Turn::default(),
    };
    let made = filters::filtered(&seen, part, LayerFilter::Distance, [1.0; 2]);
    let row: Vec<u8> = (0..20).map(|x| made[9 * 20 + x]).collect();
    assert_eq!(row[9], 255);
    assert!(
        row[3] == 0 && (4..9).all(|x| row[x] < row[x + 1]),
        "{row:?}"
    );
}

/// How many lines of the colour of an island the panel draws.
fn island_lines(bench: &PanelBench) -> usize {
    let colour = marks::line_colour(kind_colour(&bench.harness.ctx, IssueKind::Island));
    let shapes = &bench.harness.output().shapes;
    shapes
        .iter()
        .filter(|clipped| {
            matches!(&clipped.shape, Shape::LineSegment { stroke, .. } if stroke.color == colour)
        })
        .count()
}

#[test]
fn a_hidden_issue_has_no_lines_to_it() {
    let (mut bench, _, island) = island();
    let key = [("key", Value::Text(island.key.clone()))];
    bench.run("issue.go_to", &key);
    bench.draw();
    assert_eq!(island_lines(&bench), 4);
    bench.run("issue.hide", &key);
    bench.draw();
    assert_eq!(bench.engine().session().issue(), Some(island.key.as_str()));
    assert_eq!(island_lines(&bench), 0);
}

#[test]
fn an_issue_smaller_than_a_dot_colours_the_lit_dot() {
    let (bench, seen, island) = island();
    let issues = bench.engine().issues(first(&bench, PLATE));
    let pixel_mm = [
        218.88 / f64::from(seen.runs.width()),
        122.88 / f64::from(seen.runs.height()),
    ];
    let marks = Marks {
        issues: &issues,
        chosen: None,
        pixel_mm,
        heights: LayerHeights::default(),
    };
    // One dot four times as wide and deep as the island, whose middle is beside the island.
    let [from, past] = marks.box_px(&island, seen.runs.height());
    let [wide, long] = [0, 1].map(|axis| past[axis] - from[axis]);
    let part = Part {
        from: [from[0] - 3.0 * wide, from[1] - 3.0 * long],
        zoom: 1.0 / (4.0 * wide),
        tall: wide / long,
        size: [1, 1],
        mirrored: true,
        turn: Turn::default(),
    };
    let grey = greys(&seen.runs, part);
    assert!(grey[0] > 0);
    let mut dots = vec![Color32::from_gray(grey[0])];
    marks.colour(&mut dots, &grey, &seen, part, &inks());
    assert!(dots[0].r() > dots[0].b(), "{:?}", dots[0]);
}

#[test]
fn an_issue_is_marked_at_the_layer_of_an_outdated_slice() {
    let (mut bench, _, island) = island();
    let plate = first(&bench, PLATE);
    job(&mut bench, "slice.run", &[]);
    let step = Value::Ref(Some(first(&bench, SLICE)));
    let height = [
        ("step", step),
        ("name", Value::Text("layer_height".to_owned())),
        ("value", Value::mm(0.1)),
    ];
    bench.run("step.set", &height);
    bench.wait_until("the layers are checked again", |engine| {
        let list = engine.issues(plate);
        let layers = list.issues.iter().filter_map(|issue| issue.layers.as_ref());
        list.state == CheckState::Ready && layers.map(|layers| layers.start).eq([10])
    });
    // The middle of the island's lowest layer of 0.1 mm, 1.05 mm up, is in the 22nd layer of the
    // picture, which is still sliced at 0.05 mm.
    bench.harness.state_mut().engine_mut().look_at(plate, 21);
    bench.wait_until("the layer is drawn", |engine| {
        engine
            .seen_layer(plate)
            .is_some_and(|seen| seen.index == 21)
    });
    let seen = bench.engine().seen_layer(plate).unwrap();
    let issues = bench.engine().issues(plate);
    let marks = Marks {
        issues: &issues,
        chosen: None,
        pixel_mm: [
            218.88 / f64::from(seen.runs.width()),
            122.88 / f64::from(seen.runs.height()),
        ],
        heights: bench.engine().layer_heights(plate),
    };
    let found = &issues.issues[0];
    let inside = marks.box_px(found, seen.runs.height())[0].map(|corner| corner + 5.0);
    assert_eq!(found.kind, island.kind);
    assert_eq!(
        marks.at(&seen, inside, true).map(|issue| &issue.key),
        Some(&found.key)
    );
}

/// Clicks the screen point `at`.
fn click_at(bench: &mut PanelBench, at: Pos2) {
    bench.harness.hover_at(at);
    bench.harness.drag_at(at);
    bench.harness.drop_at(at);
    bench.draw();
}

/// Where the pixel `at` of a layer of `seen` is in the layer picture with the whole layer fitted
/// into it, on a screen of pixels `tall` times as long as wide.
fn fitted(bench: &PanelBench, seen: &SeenLayer, at: [f64; 2], tall: f64) -> Pos2 {
    let rect = bench.harness.get_by_label("Layer picture").rect();
    let layer = [seen.runs.width(), seen.runs.height()].map(f64::from);
    let zoom =
        (f64::from(rect.width()) / layer[0]).min(f64::from(rect.height()) / (layer[1] * tall));
    rect.center()
        + egui::vec2(
            ((at[0] - layer[0] / 2.0) * zoom) as f32,
            ((at[1] - layer[1] / 2.0) * zoom * tall) as f32,
        )
}

#[test]
fn a_model_at_the_edge_of_the_screen_is_marked_there_and_a_click_chooses_its_issue() {
    let (mut bench, seen) = disc();
    let pixel_mm = [
        218.88 / f64::from(seen.runs.width()),
        122.88 / f64::from(seen.runs.height()),
    ];
    // The Saturn 3 is mirrored, so the leftmost pixel seen from above is the last one stored.
    let [_, [x1, _]] = seen.runs.lit_bounds().unwrap();
    let left_mm = f64::from(seen.runs.width() - x1) * pixel_mm[0];
    let plate = first(&bench, PLATE);
    let model = first(&bench, MODEL);
    let by = [
        ("objects", Value::RefList(vec![model])),
        ("by", Value::Point3(DVec3::new(0.02 - left_mm, 0.0, 0.0))),
    ];
    bench.run("object.move", &by);
    bench.wait_until("the disc is found at the edge", |engine| {
        let issues = engine.issues(plate);
        issues
            .issues
            .iter()
            .any(|issue| issue.kind == IssueKind::Bounds)
    });
    bench.harness.state_mut().engine_mut().look_at(plate, 5);
    bench.wait_until("the moved layer is drawn", |engine| {
        let seen = engine.seen_layer(plate);
        seen.is_some_and(|seen| !seen.old && seen.runs.lit_bounds().unwrap()[1][0] > x1)
    });
    let list = bench.engine().issues(plate);
    let issue = list
        .issues
        .iter()
        .find(|issue| issue.kind == IssueKind::Bounds);
    let issue = issue.unwrap();

    // The third column of pixels, halfway up the disc, is cured and nearer the edge than a model
    // may stand.
    let row = f64::from(seen.runs.height()) - issue.at.y / pixel_mm[1];
    let at = fitted(
        &bench,
        &seen,
        [2.5, row.floor() + 0.5],
        pixel_mm[1] / pixel_mm[0],
    );
    assert_eq!(bench.engine().session().issue(), None);
    click_at(&mut bench, at);

    assert_eq!(bench.engine().session().issue(), Some(issue.key.as_str()));
}

/// The widths of the boxes outlined in the colour of `role`.
fn boxes_in(bench: &PanelBench, role: Role) -> Vec<f32> {
    let colour = theme::colour(&bench.harness.ctx, role);
    let shapes = bench.harness.output().shapes.iter();
    shapes
        .filter_map(|clipped| match &clipped.shape {
            Shape::Rect(shape)
                if shape.stroke.color == colour
                    && shape.stroke.width == 1.0
                    && shape.stroke_kind == egui::StrokeKind::Outside =>
            {
                Some(shape.rect.width())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_print_box_is_round_more_than_the_box_of_a_lower_layer() {
    let (mut bench, _, _) = island();
    let plate = first(&bench, PLATE);
    job(
        &mut bench,
        "slice.run",
        &[("plate", Value::Ref(Some(plate)))],
    );
    // Below the floating slab, only the slab on the plate is cured.
    bench.run("view.layer", &[("layer", Value::Int(5))]);
    bench.harness.state_mut().engine_mut().look_at(plate, 5);
    bench.wait_until("the lower layer is drawn", |engine| {
        engine.seen_layer(plate).is_some_and(|seen| seen.index == 5)
    });
    for what in ["layer_box", "print_box"] {
        let settings = [
            ("what", Value::Choice(what.to_owned())),
            ("on", Value::Bool(true)),
        ];
        bench.run("preview.outlines", &settings);
    }
    bench.draw();

    let (layer, print) = (
        boxes_in(&bench, Role::Focus),
        boxes_in(&bench, Role::Warning),
    );

    assert_eq!([layer.len(), print.len()], [1, 1]);
    assert!(print[0] > 2.0 * layer[0], "{layer:?} {print:?}");
}

#[test]
fn measuring_tells_across_deep_and_angle() {
    let (mut bench, _) = disc();
    bench.run("preview.measure", &[]);
    let middle = bench.harness.get_by_label("Layer picture").rect().center();

    click_at(&mut bench, middle);
    click_at(&mut bench, middle + egui::vec2(40.0, 30.0));

    let told = bench.harness.output().shapes.iter().find_map(|clipped| {
        let Shape::Text(text) = &clipped.shape else {
            return None;
        };
        let text = text.galley.text();
        text.contains("Angle").then(|| text.to_owned())
    });
    let told = told.expect("the distance is told");
    assert!(
        told.contains("Across ") && told.contains("Angle 36.9°"),
        "{told}"
    );
}

#[test]
fn copy_picture_puts_the_layer_picture_on_the_clipboard() {
    let (mut bench, _) = disc();
    let picture = bench.harness.get_by_label("Layer picture").rect();
    bench.harness.get_by_label("Copy picture").click();

    // The bench draws no window, so the test answers the request for its picture.
    let window = Arc::new(egui::ColorImage::filled([1000, 1000], Color32::RED));
    let mut copied = None;
    for _ in 0..10 {
        bench.harness.step();
        let output = bench.harness.output();
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyImage(image) = command {
                copied = Some(image.resolution());
            }
        }
        let viewports = output.viewport_output.values();
        let commands: Vec<_> = viewports.flat_map(|of| of.commands.clone()).collect();
        for command in commands {
            if let egui::ViewportCommand::Screenshot(callback) = command {
                callback.complete(Arc::clone(&window));
            }
        }
    }

    let size = copied.expect("a picture is copied").map(|side| side as f32);
    assert!(
        (size[0] - picture.width()).abs() <= 1.0,
        "{size:?} {picture:?}"
    );
    assert!(
        (size[1] - picture.height()).abs() <= 1.0,
        "{size:?} {picture:?}"
    );
}

#[test]
fn a_layer_lit_twice_is_tinted_and_named() {
    let commands: Vec<Box<dyn Mod>> =
        vec![Box::new(PreviewUiMod), Box::new(View3dUiMod::default())];
    let mut bench = PanelBench::with_mods(Box::<LayerPanel>::default(), commands);
    // A slab on the plate, and one floating beside it that a support holds.
    let model = bench.import_boxes(&[
        [[0.0, 0.0, 0.0], [10.0, 10.0, 6.0]],
        [[20.0, 0.0, 4.0], [30.0, 10.0, 6.0]],
    ]);
    bench.pick_resin();
    let spot = Value::Spot {
        at: DVec3::new(25.0, 5.0, 4.0),
        facing: -DVec3::Z,
        origin: 0,
    };
    let place = [("model", Value::Ref(Some(model))), ("spot", spot)];
    job(&mut bench, "support.place", &place);
    let step = Value::Ref(Some(bench.first_of(SLICE)));
    let seconds = |value| Value::Number {
        value,
        unit: vulcan_graph::Unit::Second,
    };
    for (name, value) in [
        ("layer_height", Value::mm(0.05)),
        ("bottom_layers", Value::Int(3)),
        ("transition_layers", Value::Int(2)),
        ("exposure", seconds(2.0)),
        ("support_exposure", seconds(3.0)),
    ] {
        let set = [
            ("step", step.clone()),
            ("name", Value::Text(name.to_owned())),
            ("value", value),
        ];
        bench.run("step.set", &set);
    }
    let plate = first(&bench, PLATE);
    // The support lifts the model, which is then the highest 120 layers. Ten layers up in it the
    // slab on the plate is cut, and beside it the support of the other.
    bench.wait_until("the lifted layers are counted", |engine| {
        engine.is_settled() && engine.slice(plate).layers > 120
    });
    let within = bench.engine().slice(plate).layers - 110;
    // The tinted dots and the dots that keep their grey, of layer `index`.
    let mut look = |index: u32| {
        bench.run("view.layer", &[("layer", Value::Int(index.into()))]);
        bench.harness.state_mut().engine_mut().look_at(plate, index);
        bench.wait_until("the layer is drawn", |engine| {
            engine
                .seen_layer(plate)
                .is_some_and(|seen| seen.index == index && !seen.old)
        });
        bench.draw();
        let seen = bench.engine().seen_layer(plate).unwrap();
        let mut scene = scene(Arc::clone(&seen), Compare::default(), Vec::new());
        scene.part = Look {
            zoom: 0.1,
            centre: middle(&seen),
        }
        .part([1200.0, 700.0], 1.0, false);
        let grey = greys(&seen.runs, scene.part);
        let later = seen.later.first().map(|later| greys(later, scene.part));
        let (mut tinted, mut kept) = (0, 0);
        for (at, (dot, &grey)) in scene.colours().into_iter().zip(&grey).enumerate() {
            let twice = later.as_ref().is_some_and(|later| later[at] > 0);
            if twice {
                assert_ne!(dot, Color32::from_gray(grey), "layer {index}");
                tinted += 1;
            } else {
                assert_eq!(dot, Color32::from_gray(grey), "layer {index}");
                kept += usize::from(grey > 0);
            }
        }
        let line = "2.0 s everything, then supports to 3.0 s";
        let named = bench.harness.query_by_label(line).is_some();
        let any = bench
            .harness
            .query_by_label_contains("everything")
            .is_some();
        (tinted, kept, named, any)
    };

    let (tinted, kept, named, _) = look(within);
    assert!(tinted > 0 && kept > 0 && named, "{tinted} {kept} {named}");
    let (tinted, kept, _, any) = look(3);
    assert!(tinted == 0 && kept > 0 && !any, "{tinted} {kept} {any}");
}

#[test]
fn the_line_of_an_old_slice_names_a_deleted_model() {
    let commands: Vec<Box<dyn Mod>> =
        vec![Box::new(PreviewUiMod), Box::new(View3dUiMod::default())];
    let mut bench = PanelBench::with_mods(Box::<LayerPanel>::default(), commands);
    let kept = bench.import_boxes(&[[[0.0, 0.0, 0.0], [10.0, 10.0, 6.0]]]);
    let timed = bench.import_boxes(&[[[20.0, 0.0, 0.0], [30.0, 10.0, 6.0]]]);
    bench.pick_resin();
    let seconds = |value| Value::Number {
        value,
        unit: vulcan_graph::Unit::Second,
    };
    let step = Value::Ref(Some(bench.first_of(SLICE)));
    for (name, value) in [("bottom_layers", Value::Int(3)), ("exposure", seconds(2.0))] {
        let set = [
            ("step", step.clone()),
            ("name", Value::Text(name.to_owned())),
            ("value", value),
        ];
        bench.run("step.set", &set);
    }
    let of = |model| Value::RefList(vec![model]);
    let set = [
        ("objects", of(timed)),
        ("name", Value::Text("exposure".to_owned())),
        ("value", seconds(3.0)),
    ];
    bench.run("object.set", &set);
    assert_ne!(kept, timed);
    let called = crate::graph::name_of(bench.engine().session(), timed);
    assert!(!called.is_empty());
    let plate = first(&bench, PLATE);
    bench.wait_until("the layers are counted", |engine| {
        engine.is_settled() && engine.slice(plate).layers > 100
    });
    bench.run("view.layer", &[("layer", Value::Int(50))]);
    bench.harness.state_mut().engine_mut().look_at(plate, 50);
    bench.wait_until("the layer is drawn", |engine| {
        engine
            .seen_layer(plate)
            .is_some_and(|seen| seen.index == 50)
    });
    job(&mut bench, "slice.run", &[]);
    bench.draw();
    let line = format!("2.0 s everything, then {called} to 3.0 s");
    assert!(bench.harness.query_by_label(&line).is_some(), "{line}");

    bench.run("object.delete", &[("objects", of(timed))]);
    bench.wait_for_steps();
    bench.draw();

    assert!(bench.harness.query_by_label(&line).is_some(), "{line}");
}

/// The tint of a pixel lit longer is one and the same, and stands out from a dark pixel.
#[test]
fn the_tint_is_the_same_for_every_number_of_later_pictures() {
    let white = || {
        LayerRuns::from_runs(
            1,
            1,
            [Run {
                length: 1,
                grey: 255,
            }],
        )
    };
    let part = Part {
        from: [0.0; 2],
        zoom: 1.0,
        tall: 1.0,
        size: [1, 1],
        mirrored: false,
        turn: Turn::default(),
    };
    for base in [Base::Dark, Base::Light] {
        let inks = Inks::new(|role| stock(base, role));
        let tinted = [1, 2, 20].map(|count| {
            let mut seen = (*layer(&[], Vec::new())).clone();
            seen.later = vec![white(); count];
            let mut dots = [Color32::WHITE];
            marks::later(&mut dots, &seen, part, &inks);
            dots[0]
        });
        assert_ne!(tinted[0], Color32::WHITE);
        assert_eq!(tinted, [tinted[0]; 3]);
        assert!(contrast_ratio(tinted[0], Color32::BLACK) >= 3.0);
    }
}

#[test]
fn the_line_counts_only_the_models_on_its_layer() {
    let commands: Vec<Box<dyn Mod>> =
        vec![Box::new(PreviewUiMod), Box::new(View3dUiMod::default())];
    let mut bench = PanelBench::with_mods(Box::<LayerPanel>::default(), commands);
    let tall = bench.import_boxes(&[[[0.0, 0.0, 0.0], [10.0, 10.0, 6.0]]]);
    let low = bench.import_boxes(&[[[20.0, 0.0, 0.0], [30.0, 10.0, 1.0]]]);
    // One that keeps the resin's time, which the first picture is lit for.
    bench.import_boxes(&[[[40.0, 0.0, 0.0], [50.0, 10.0, 6.0]]]);
    bench.pick_resin();
    let seconds = |value| Value::Number {
        value,
        unit: vulcan_graph::Unit::Second,
    };
    let step = Value::Ref(Some(bench.first_of(SLICE)));
    for (name, value) in [
        ("bottom_layers", Value::Int(3)),
        ("transition_layers", Value::Int(0)),
        ("exposure", seconds(2.0)),
    ] {
        let set = [
            ("step", step.clone()),
            ("name", Value::Text(name.to_owned())),
            ("value", value),
        ];
        bench.run("step.set", &set);
    }
    let set = [
        ("objects", Value::RefList(vec![tall, low])),
        ("name", Value::Text("exposure".to_owned())),
        ("value", seconds(3.0)),
    ];
    bench.run("object.set", &set);
    let called = crate::graph::name_of(bench.engine().session(), tall);
    let plate = first(&bench, PLATE);
    bench.wait_until("the layers are counted", |engine| {
        engine.is_settled() && engine.slice(plate).layers > 100
    });
    job(&mut bench, "slice.run", &[]);

    for (index, lit) in [(10, "2 models".to_owned()), (50, called)] {
        bench.run("view.layer", &[("layer", Value::Int(index.into()))]);
        bench.harness.state_mut().engine_mut().look_at(plate, index);
        bench.wait_until("the layer is drawn", |engine| {
            engine
                .seen_layer(plate)
                .is_some_and(|seen| seen.index == index)
        });
        bench.draw();
        let line = format!("2.0 s everything, then {lit} to 3.0 s");
        assert!(bench.harness.query_by_label(&line).is_some(), "{line}");
    }
}
