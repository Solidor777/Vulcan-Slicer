// SPDX-License-Identifier: AGPL-3.0-only
use eframe::egui::{self, Pos2};
use egui_kittest::kittest::Queryable;
use vulcan_cmd::engine::Engine;
use vulcan_cmd::plate::print_settings;
use vulcan_cmd::slice::SliceState;
use vulcan_cmd::{JobState, KeyChord, Platform, Value};
use vulcan_graph::{ParamName, scene};
use vulcan_profile::{Kind, Profile};
use vulcan_render::CutPlane;

use super::super::tests::{painted, view_with_commands};
use super::super::{View3dUiMod, lock};
use crate::fixtures::PanelBench;

/// The view in Preview over a box 10 mm high, sliced in layers of 0.05 mm, so in 200 layers.
fn preview() -> (PanelBench, View3dUiMod) {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import_boxes(&[[[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]]]);
    bench.pick_resin();
    ui_mod.set_in_preview(true);
    let plate = bench.first_of(scene::PLATE);
    bench.wait_until("the layers are counted", |engine| {
        engine.slice(plate).layers == 200
    });
    bench.draw();
    (bench, ui_mod)
}

/// The layer shown and the lowest layer shown.
fn shown(bench: &PanelBench) -> (u32, Option<u32>) {
    let view = bench.engine().session().view_state();
    (view.layer, view.layer_from)
}

fn range(bench: &mut PanelBench, from: u32, to: u32) {
    let from = Value::List(vec![Value::Int(from.into())]);
    bench.run(
        "view.layer_range",
        &[("from", from), ("to", Value::Int(to.into()))],
    );
    bench.draw();
}

/// Where layer `layer` of the 200 is on the track, which lies between the two boxes.
fn on_track(bench: &PanelBench, layer: u32) -> Pos2 {
    let top = bench.harness.get_by_label("Layer").rect();
    let bottom = bench.harness.get_by_label("From layer").rect();
    let gap = 3.0;
    let (top_y, bottom_y) = (top.bottom() + gap, bottom.top() - gap);
    let y = bottom_y - (bottom_y - top_y) * (layer as f32 + 0.5) / 200.0;
    Pos2::new(top.center().x, y)
}

fn drag(bench: &mut PanelBench, from: Pos2, to: Pos2) {
    bench.harness.drag_at(from);
    bench.harness.step();
    bench.harness.hover_at(to);
    bench.harness.step();
    bench.harness.drop_at(to);
    bench.draw();
}

/// The plane that cuts the picture drawn last.
fn plane(ui_mod: &View3dUiMod) -> CutPlane {
    let cut = lock(&ui_mod.shared).drawn.and_then(|(.., cut)| cut);
    cut.expect("the view is cut in Preview")
}

#[test]
fn preview_opens_at_the_middle_layer() {
    let (bench, _ui_mod) = preview();

    assert_eq!(shown(&bench), (100, None));
}

#[test]
fn a_chosen_layer_stays_after_a_new_slice() {
    let (mut bench, _ui_mod) = preview();
    let plate = bench.first_of(scene::PLATE);
    bench.run("view.layer", &[("layer", Value::Int(30))]);
    bench.run("slice.run", &[]);
    bench.wait_until("the plate is sliced", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
    bench.draw();
    assert_eq!(shown(&bench), (30, None));

    // Layers twice as high make half as many, and the layer shown is one of them.
    let step = Value::Ref(Some(bench.first_of(scene::SLICE)));
    let height = [
        ("step", step),
        ("name", Value::Text("layer_height".to_owned())),
        ("value", Value::mm(0.1)),
    ];
    bench.run("step.set", &height);
    bench.run("slice.run", &[]);
    bench.wait_until("the plate is sliced anew", |engine| {
        let slice = engine.slice(plate);
        slice.state == SliceState::Ready && slice.layers == 100
    });
    bench.draw();
    assert_eq!(shown(&bench), (30, None));

    bench.run("view.layer", &[("layer", Value::Int(150))]);
    bench.draw();
    assert_eq!(shown(&bench), (99, None));
}

#[test]
fn a_range_shows_only_its_layers() {
    let (mut bench, ui_mod) = preview();

    range(&mut bench, 10, 19);

    let cut = plane(&ui_mod);
    let slab_mm = cut.slab_mm.expect("a range is a slab");
    assert!((slab_mm - 0.5).abs() < 1e-9, "{slab_mm}");
    assert!((cut.at.z - 20.0 * 0.05).abs() < 1e-9, "{}", cut.at.z);
}

#[test]
fn a_layer_command_run_without_settings_keeps_the_layer_and_range() {
    let (mut bench, _ui_mod) = preview();
    range(&mut bench, 10, 19);

    // Find runs an entry with none of its settings given.
    bench.run("view.layer", &[]);
    assert_eq!(shown(&bench), (19, Some(10)));

    let from = Value::List(vec![Value::Int(5)]);
    bench.run("view.layer_range", &[("from", from)]);
    assert_eq!(shown(&bench), (19, Some(5)));

    // A range takes two numbers, so no menu and no search offers it.
    let id = vulcan_cmd::CommandId::parse("view.layer_range").unwrap();
    let registry = bench.engine().session().registry();
    assert!(registry.command(&id).unwrap().internal);
}

#[test]
fn a_press_on_the_track_beside_the_lower_knob_goes_to_that_layer() {
    let (mut bench, _ui_mod) = preview();

    let at = on_track(&bench, 12);
    drag(&mut bench, at, at);

    assert_eq!(shown(&bench), (12, None));
}

#[test]
fn a_project_opened_again_shows_its_saved_layer() {
    let (mut bench, _ui_mod) = preview();
    let folder = crate::fixtures::scratch_dir();
    let path = Value::Path(folder.join("saved.vulcan"));
    let done = |engine: &Engine| {
        let mut jobs = engine.jobs().iter();
        jobs.all(|job| job.state != JobState::Running)
    };
    // The lowest layer, which a project with none chosen also holds.
    bench.run("view.layer", &[("layer", Value::Int(0))]);
    bench.run("file.save_as", &[("path", path.clone())]);
    bench.wait_until("the project is saved", done);
    bench.run("view.layer", &[("layer", Value::Int(90))]);

    bench.run("file.open", &[("path", path)]);
    bench.wait_until("the project is opened", done);
    let plate = bench.first_of(scene::PLATE);
    bench.wait_until("the layers are counted", |engine| {
        engine.slice(plate).layers == 200
    });
    bench.draw();

    assert_eq!(shown(&bench), (0, None));
}

#[test]
fn the_lower_end_stops_at_the_upper() {
    let (mut bench, _ui_mod) = preview();

    // The lower knob, drawn from the bottom of the track past the upper one.
    let (from, to) = (on_track(&bench, 0), on_track(&bench, 190));
    drag(&mut bench, from, to);
    assert_eq!(shown(&bench), (100, Some(100)));

    // A layer below the lower end takes it along.
    bench.run("view.layer", &[("layer", Value::Int(60))]);
    assert_eq!(shown(&bench), (60, Some(60)));
}

#[test]
fn both_knobs_of_the_layer_slider_have_names() {
    let (bench, _ui_mod) = preview();

    bench.harness.get_by_label("Layer knob");
    bench.harness.get_by_label("From layer knob");
}

#[test]
fn the_knob_says_its_height_share_and_time() {
    let (mut bench, _ui_mod) = preview();
    bench.run("view.layer", &[("layer", Value::Int(39))]);
    bench.draw();
    bench.harness.get_by_label("2.00 mm\n20 %");

    // Every value the time of a print needs.
    let empty = Profile::new(Kind::Resin, "My grey");
    let step = bench.first_of(scene::SLICE);
    for (name, number) in [
        ("layer_height", 0.05),
        ("exposure", 2.0),
        ("bottom_exposure", 30.0),
        ("bottom_lift_1", 5.0),
        ("bottom_lift_1_speed", 1.0),
        ("normal_lift_1", 5.0),
        ("normal_lift_1_speed", 1.0),
        ("bottom_return_1_speed", 1.0),
        ("normal_return_1_speed", 1.0),
    ] {
        let Value::Number { unit, .. } = empty.values[&ParamName::new(name).unwrap()] else {
            panic!("{name} is not a number");
        };
        let value = Value::Number {
            value: number,
            unit,
        };
        let settings = [
            ("step", Value::Ref(Some(step))),
            ("name", Value::Text(name.to_owned())),
            ("value", value),
        ];
        bench.run("step.set", &settings);
    }
    let plate = bench.first_of(scene::PLATE);
    bench.run("slice.run", &[]);
    bench.wait_until("the plate is sliced", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
    bench.draw();
    bench.harness.get_by_label_contains("2.00 mm\n20 %\n0 h ");
    assert!(bench.harness.query_by_label_contains("min, old").is_none());

    // The time is that of the slice, which an edit leaves behind.
    let settings = [
        ("step", Value::Ref(Some(step))),
        ("name", Value::Text("layer_height".to_owned())),
        ("value", Value::mm(0.1)),
    ];
    bench.run("step.set", &settings);
    bench.draw();
    bench.harness.get_by_label_contains("min, old");
}

#[test]
fn the_track_says_what_a_right_click_offers() {
    let (mut bench, _ui_mod) = preview();

    let at = on_track(&bench, 40);
    bench.harness.hover_at(at);
    for _ in 0..8 {
        bench.harness.step();
    }
    let words = "Right click to go to the smallest or largest layer.";
    assert!(painted(&bench, words), "{words}");
}

#[test]
fn the_knob_label_is_not_cut_off() {
    let (bench, _ui_mod) = preview();

    let shapes = &bench.harness.output().shapes;
    let (clip, words) = shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text().contains(" mm\n") => {
                Some((clipped.clip_rect, text.visual_bounding_rect()))
            }
            _ => None,
        })
        .expect("the knob has a label");
    assert!(clip.contains_rect(words), "{words:?} in {clip:?}");
    // The view ends at the room between two controls left of the knob's column.
    let knob = bench.harness.get_by_label("Layer knob").rect();
    let room = bench.harness.ctx.global_style().spacing.item_spacing.x;
    let view_right = knob.center().x - super::WIDTH / 2.0 - room;
    assert!(words.right() <= view_right, "{words:?} past {view_right}");
}

#[test]
fn the_menu_goes_to_the_smallest_and_largest_layers() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import_boxes(&[
        [[0.0, 0.0, 0.0], [20.0, 20.0, 2.0]],
        [[5.0, 5.0, 2.0], [10.0, 10.0, 8.0]],
    ]);
    bench.pick_resin();
    ui_mod.set_in_preview(true);
    let plate = bench.first_of(scene::PLATE);
    bench.run("slice.run", &[]);
    bench.wait_until("the plate is sliced", |engine| {
        engine.slice(plate).state == SliceState::Ready
    });
    bench.draw();
    let document = bench.engine().session().editor().document();
    let bottom = print_settings(document, plate)
        .expect("a resin")
        .bottom_layers;

    for (entry, layer) in [
        ("Smallest layer", 40),
        ("Largest layer", bottom),
        ("Smallest bottom", 0),
    ] {
        let at = on_track(&bench, 100);
        bench.harness.hover_at(at);
        bench.harness.step();
        for pressed in [true, false] {
            bench.harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            bench.harness.step();
        }
        bench.draw();
        bench.harness.get_by_label(entry).click();
        bench.draw();
        assert_eq!(shown(&bench).0, layer, "{entry}");
    }
}

#[test]
fn the_track_says_the_keys_of_the_layer_steps() {
    let (mut bench, _) = preview();
    let at = on_track(&bench, 100);

    bench.harness.hover_at(at);
    bench.draw();

    for (step, keys) in [
        ("Next", "PageUp"),
        ("10 down", "Shift+PageDown"),
        ("Last", "Mod+PageUp"),
    ] {
        let keys = KeyChord::parse(keys).unwrap().label(Platform::current());
        let line = format!("{step}: {keys}");
        let mut told = bench.harness.query_all_by_label_contains(&line);
        assert!(told.next().is_some(), "{line}");
    }
}
