// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Box3;
use vulcan_geom::anchor::AnchorState;
use vulcan_graph::{
    BodyRole, KindId, ObjectId, ParamValues, Value, built_in_name as name, copies, scene,
};

use crate::CommandError;
use crate::fixtures::{Scene, cmd, link, spot};

const SIZE: Vec3 = Vec3::new(10.0, 10.0, 10.0);

fn scene_with_a_block(test: &str) -> Scene {
    Scene::new(test, &[SIZE])
}

fn entries(scene: &Scene) -> usize {
    scene.engine.session().editor().history().entries().count()
}

/// The settings of each step of `model`, but the links between them.
fn steps(scene: &Scene, model: ObjectId) -> Vec<String> {
    let document = scene.engine.session().editor().document();
    scene::steps_of(document, model)
        .into_iter()
        .map(|step| {
            let step = document.object(step).unwrap();
            let mut values = step.values().clone();
            values.remove(&name("input"));
            format!("{} {values:?}", step.kind())
        })
        .collect()
}

fn footprint(scene: &Scene, model: ObjectId) -> Box3 {
    let bodies = scene.engine.evaluator().bodies(model, None).unwrap();
    bodies
        .bodies
        .iter()
        .filter_map(|body| vulcan_geom::placed_bounds(&body.mesh, &body.placement))
        .reduce(Box3::union)
        .unwrap()
}

#[test]
fn a_cut_model_can_be_pasted() {
    let mut scene = scene_with_a_block("cut-paste");
    let model = scene.models[0];
    let (before, start) = (steps(&scene, model), entries(&scene));
    let objects = ("objects", Value::RefList(vec![model]));

    scene.run("clipboard.cut", &[objects]);
    assert!(scene.all().is_empty());
    scene.run("clipboard.paste", &[]);

    let [pasted] = scene.all()[..] else {
        panic!("one model")
    };
    assert_eq!(steps(&scene, pasted), before);
    let history_entries = entries(&scene) - start;
    assert_eq!(history_entries, 2);
    assert_eq!(scene.engine.session().selection().ids(), [pasted]);
}

#[test]
fn a_pasted_copy_stands_beside_the_first() {
    let mut scene = scene_with_a_block("copy-paste");
    let model = scene.models[0];
    let objects = ("objects", Value::RefList(vec![model]));

    scene.run("clipboard.copy", &[objects]);
    scene.run("clipboard.paste", &[]);
    scene.run("clipboard.paste", &[]);

    let models = scene.all();
    assert_eq!(models.len(), 3);
    let boxes: Vec<Box3> = models
        .iter()
        .map(|&model| footprint(&scene, model))
        .collect();
    for (index, a) in boxes.iter().enumerate() {
        for b in &boxes[index + 1..] {
            let apart =
                a.max.x < b.min.x || b.max.x < a.min.x || a.max.y < b.min.y || b.max.y < a.min.y;
            assert!(apart, "{a:?} meets {b:?}");
        }
    }
    let document = scene.engine.session().editor().document();
    for &copy in &models[1..] {
        assert_eq!(vulcan_graph::copies::set_of(document, copy)[0], model);
    }
}

#[test]
fn ungroup_says_why_it_cannot_run() {
    let mut scene = scene_with_a_block("ungroup");
    let objects = ("objects", Value::RefList(vec![scene.models[0]]));

    let refused = scene.start("object.ungroup", &[objects]);

    let Err(CommandError::Disabled { reason, .. }) = refused else {
        panic!("ungroup ran without a group")
    };
    let session = scene.engine.session();
    assert_eq!(session.registry().text(&reason), "Select a group first.");
    assert!(!session.is_enabled(&cmd("clipboard.paste")));
}

fn nodes(ids: &[ObjectId]) -> (&'static str, Value) {
    ("objects", Value::RefList(ids.to_vec()))
}

fn move_by(scene: &mut Scene, node: ObjectId, by: DVec3) {
    scene.run("object.move", &[nodes(&[node]), ("by", Value::Point3(by))]);
}

/// Moves `model` so that the middle of its box lies `from` away from that of `other`.
fn put(scene: &mut Scene, model: ObjectId, other: ObjectId, from: DVec3) {
    let middle = |scene: &Scene, id| scene.engine.world_box(id).unwrap().centre();
    let by = middle(scene, other) + from - middle(scene, model);
    move_by(scene, model, by);
}

fn subtract(scene: &mut Scene, part: ObjectId, cutter: ObjectId) {
    let settings = [("model", link(part)), ("with", link(cutter))];
    scene.run("shape.subtract", &settings);
}

/// Copies or cuts `chosen`, pastes, and returns what the paste selected.
fn pasted(scene: &mut Scene, how: &str, chosen: &[ObjectId]) -> Vec<ObjectId> {
    scene.run(how, &[nodes(chosen)]);
    scene.run("clipboard.paste", &[]);
    scene.engine.session().selection().ids().to_vec()
}

/// What `model` looks like on the plate, wherever it stands: the size of its box, its volume, and
/// where the middle of that volume lies from the corner of the box.
fn shape(scene: &Scene, model: ObjectId) -> (DVec3, f64, DVec3) {
    let bounds = footprint(scene, model);
    let bodies = scene.engine.evaluator().bodies(model, None).unwrap();
    let (mut volume, mut moment) = (0.0, DVec3::ZERO);
    for body in bodies
        .bodies
        .iter()
        .filter(|body| body.role == BodyRole::Part)
    {
        let placement: DAffine3 = body.placement;
        for face in 0..body.mesh.faces.len() {
            let [a, b, c] = body
                .mesh
                .corners(face)
                .map(|at| placement.transform_point3(at.as_dvec3()) - bounds.min);
            let part = a.dot(b.cross(c)) / 6.0;
            volume += part;
            moment += part * (a + b + c) / 4.0;
        }
    }
    (bounds.size(), volume, moment / volume)
}

#[track_caller]
fn same_shape(scene: &Scene, model: ObjectId, was: (DVec3, f64, DVec3)) {
    let now = shape(scene, model);
    let same = now.0.abs_diff_eq(was.0, 1e-3)
        && (now.1 - was.1).abs() < 0.1
        && now.2.abs_diff_eq(was.2, 1e-3);
    assert!(same, "{now:?}, not {was:?}");
}

/// A 20 mm block with a 6 mm hole beside its middle, and the cutter of the hole.
fn holed(test: &str) -> (Scene, ObjectId, ObjectId) {
    let mut scene = Scene::new(test, &[Vec3::splat(20.0), Vec3::new(6.0, 6.0, 30.0)]);
    let [block, peg] = scene.models[..] else {
        unreachable!("two boxes are two models");
    };
    put(&mut scene, peg, block, DVec3::new(4.0, 2.0, 5.0));
    subtract(&mut scene, block, peg);
    (scene, block, peg)
}

#[test]
fn a_cut_and_pasted_linked_copy_keeps_its_hole() {
    let (mut scene, block, _) = holed("paste-linked-copy");
    scene.run("object.copy", &[nodes(&[block])]);
    let copy = scene.all()[2];
    let was = shape(&scene, copy);

    let [new] = pasted(&mut scene, "clipboard.cut", &[copy])[..] else {
        panic!("one model")
    };

    same_shape(&scene, new, was);
}

#[test]
fn parts_and_their_shared_cutter_are_pasted_with_their_holes_in_place() {
    let sizes = [
        Vec3::splat(20.0),
        Vec3::splat(20.0),
        Vec3::new(40.0, 6.0, 30.0),
    ];
    let mut scene = Scene::new("paste-shared-cutter", &sizes);
    let [left, right, bar] = scene.models[..] else {
        unreachable!("three boxes are three models");
    };
    put(&mut scene, right, left, DVec3::new(30.0, 0.0, 0.0));
    put(&mut scene, bar, left, DVec3::new(15.0, 3.0, 5.0));
    subtract(&mut scene, left, bar);
    subtract(&mut scene, right, bar);
    let was = [shape(&scene, left), shape(&scene, right)];

    // The cutter is chosen first.
    let new = pasted(&mut scene, "clipboard.cut", &[bar, left, right]);

    let [_, new_left, new_right] = new[..] else {
        panic!("three models: {new:?}")
    };
    same_shape(&scene, new_left, was[0]);
    same_shape(&scene, new_right, was[1]);
}

#[test]
fn a_paste_has_the_cut_it_was_copied_with() {
    for change in ["moved", "resized", "deleted"] {
        let (mut scene, block, peg) = holed(&format!("paste-cutter-{change}"));
        let was = shape(&scene, block);
        scene.run("clipboard.copy", &[nodes(&[block])]);
        match change {
            "moved" => move_by(&mut scene, peg, DVec3::new(-6.0, 0.0, 0.0)),
            "resized" => {
                let factor = ("x", Value::number(1.5));
                scene.run("object.scale", &[nodes(&[peg]), factor]);
            }
            _ => scene.run("object.delete", &[nodes(&[peg])]),
        }

        scene.run("clipboard.paste", &[]);

        let new = scene.engine.session().selection().ids()[0];
        same_shape(&scene, new, was);
    }
}

#[test]
fn a_pasted_model_of_a_group_keeps_its_size_and_turn() {
    for change in ["moved", "ungrouped"] {
        let mut scene = Scene::new(
            &format!("paste-group-{change}"),
            &[Vec3::new(10.0, 6.0, 4.0)],
        );
        let model = scene.models[0];
        scene.run("object.group", &[nodes(&[model])]);
        let document = scene.engine.session().editor().document();
        let Some(Value::Ref(Some(group))) = document.object(model).unwrap().value(&name("parent"))
        else {
            panic!("not grouped")
        };
        let group = *group;
        let [x, y, z] = ["x", "y", "z"].map(|axis| (axis, Value::number(2.0)));
        scene.run("object.scale", &[nodes(&[group]), x, y, z]);
        let quarter = Value::Rotation(DVec3::new(0.0, 0.0, std::f64::consts::FRAC_PI_2));
        scene.run("object.turn", &[nodes(&[group]), ("by", quarter)]);
        let by =
            DVec3::new(20.0, 20.0, 0.0) - footprint(&scene, model).min * DVec3::new(1.0, 1.0, 0.0);
        move_by(&mut scene, group, by);
        let was = shape(&scene, model);
        let stood = footprint(&scene, model);
        scene.run("clipboard.cut", &[nodes(&[model])]);
        if change == "moved" {
            // The group is empty, so it is moved by its own setting.
            let settings = [
                nodes(&[group]),
                ("name", Value::Text("move".to_owned())),
                ("value", Value::Point3(DVec3::new(0.0, 40.0, 0.0))),
            ];
            scene.run("object.set", &settings);
        } else {
            scene.run("object.delete", &[nodes(&[group])]);
        }

        scene.run("clipboard.paste", &[]);

        let new = scene.engine.session().selection().ids()[0];
        same_shape(&scene, new, was);
        // The free place beside where it stood, with the room a copy gets.
        let place = stood.min + DVec3::new(stood.size().x + 3.0, 0.0, 0.0);
        let at = footprint(&scene, new).min;
        assert!(
            at.abs_diff_eq(place, 1e-3),
            "{change}: {at:?}, not {place:?}"
        );
    }
}

#[test]
fn a_model_that_was_only_moved_and_renamed_is_pasted_linked() {
    let mut scene = scene_with_a_block("paste-moved");
    let model = scene.models[0];
    scene.run("clipboard.copy", &[nodes(&[model])]);
    move_by(&mut scene, model, DVec3::new(0.0, 30.0, 0.0));
    let renamed = ("name", Value::Text("Aside".to_owned()));
    scene.run("object.rename", &[("object", link(model)), renamed]);

    scene.run("clipboard.paste", &[]);

    let new = scene.engine.session().selection().ids()[0];
    let document = scene.engine.session().editor().document();
    assert_eq!(copies::set_of(document, new), [model, new]);
}

/// Two blocks, the first with a Hollow, a Repair and a Skin step, and those three.
fn with_shell_steps(test: &str) -> (Scene, ObjectId, ObjectId, Vec<ObjectId>) {
    let mut scene = Scene::new(test, &[SIZE, SIZE]);
    let [a, b] = scene.models[..] else {
        unreachable!("two boxes are two models");
    };
    for kind in ["step.hollow", "step.repair", "step.skin"] {
        let kind = ("kind", Value::Text(kind.to_owned()));
        scene.run("step.add", &[("model", link(a)), kind]);
    }
    let added = chain(&scene, a).split_off(chain(&scene, a).len() - 3);
    (scene, a, b, added)
}

fn chain(scene: &Scene, model: ObjectId) -> Vec<ObjectId> {
    scene::steps_of(scene.engine.session().editor().document(), model)
}

fn setting(scene: &Scene, record: ObjectId, of: &str) -> Value {
    let document = scene.engine.session().editor().document();
    document
        .object(record)
        .unwrap()
        .value(&name(of))
        .unwrap()
        .clone()
}

/// The settings of `step` but those that a paste gives anew.
fn kept(scene: &Scene, step: ObjectId) -> ParamValues {
    let document = scene.engine.session().editor().document();
    let mut values = document.object(step).unwrap().values().clone();
    for own in ["input", "node", "fold", "mark"] {
        values.remove(&name(own));
    }
    values
}

fn cut_and_paste_at_the_end(
    scene: &mut Scene,
    steps: &[ObjectId],
    model: ObjectId,
) -> Vec<ObjectId> {
    let end = *chain(scene, model).last().unwrap();
    scene.run(
        "clipboard.cut",
        &[("steps", Value::RefList(steps.to_vec()))],
    );
    scene.run("clipboard.paste", &[("after", link(end))]);
    chain(scene, model)
}

#[test]
fn a_pasted_step_takes_its_input_from_the_step_before_it() {
    let (mut scene, a, b, steps) = with_shell_steps("paste-steps");
    let was: Vec<ParamValues> = steps.iter().map(|&step| kept(&scene, step)).collect();
    let (left, before) = (chain(&scene, a).len() - 3, chain(&scene, b));

    let after = cut_and_paste_at_the_end(&mut scene, &steps, b);

    assert_eq!(chain(&scene, a).len(), left);
    assert_eq!(after[..before.len()], before[..]);
    assert_eq!(after.len(), before.len() + 3);
    for pair in after[before.len() - 1..].windows(2) {
        assert_eq!(setting(&scene, pair[1], "input"), link(pair[0]));
    }
    let now: Vec<ParamValues> = after[before.len()..]
        .iter()
        .map(|&step| kept(&scene, step))
        .collect();
    assert_eq!(now, was);
}

#[test]
fn a_fold_is_pasted_as_a_fold() {
    let (mut scene, _, b, steps) = with_shell_steps("paste-fold");
    let folded = [
        ("steps", Value::RefList(steps.clone())),
        ("name", Value::Text("Shell".to_owned())),
    ];
    scene.run("graph.fold", &folded);
    let Value::Ref(Some(fold)) = setting(&scene, steps[0], "fold") else {
        panic!("the steps are folded");
    };

    let after = cut_and_paste_at_the_end(&mut scene, &[fold], b);

    let pasted = &after[after.len() - 3..];
    let Value::Ref(Some(new)) = setting(&scene, pasted[0], "fold") else {
        panic!("the pasted steps are folded");
    };
    assert_ne!(new, fold);
    assert_eq!(
        setting(&scene, new, "name"),
        Value::Text("Shell".to_owned())
    );
    for &step in pasted {
        assert_eq!(setting(&scene, step, "fold"), Value::Ref(Some(new)));
    }
    let document = scene.engine.session().editor().document();
    let folds = KindId::parse(scene::FOLD).unwrap();
    assert_eq!(document.objects_of_kind(&folds).count(), 1);
}

/// A 20 mm block and a longer one.
fn two_blocks(test: &str) -> (Scene, ObjectId, ObjectId) {
    let sizes = [Vec3::splat(20.0), Vec3::new(30.0, 20.0, 20.0)];
    let scene = Scene::new(test, &sizes);
    let [a, b] = scene.models[..] else {
        unreachable!("two boxes are two models");
    };
    (scene, a, b)
}

fn add(scene: &mut Scene, model: ObjectId, kind: &str) -> ObjectId {
    let params = [
        ("model", link(model)),
        ("kind", Value::Text(kind.to_owned())),
    ];
    scene.run("step.add", &params);
    scene.step(model, kind)
}

/// Cuts `model` 8 mm up and returns the step. The side below the plane stays.
fn cut_low(scene: &mut Scene, model: ObjectId, keep: &str) -> ObjectId {
    let params = [
        ("model", link(model)),
        ("at", Value::Point3(DVec3::new(10.0, 10.0, 8.0))),
        ("normal", Value::Point3(DVec3::Z)),
        ("keep", Value::Choice(keep.to_owned())),
    ];
    scene.run("shape.cut", &params);
    scene.step(model, scene::CUT)
}

/// Copies or cuts `steps`, chooses `model` with none of its steps, and pastes.
fn paste_onto(scene: &mut Scene, how: &str, steps: &[ObjectId], model: ObjectId) {
    scene.run(how, &[("steps", Value::RefList(steps.to_vec()))]);
    scene.run("select.set", &[nodes(&[model])]);
    scene.run("clipboard.paste", &[]);
}

fn volume(scene: &Scene, model: ObjectId) -> f64 {
    shape(scene, model).1
}

fn called(scene: &Scene, name: &str) -> Vec<ObjectId> {
    let name = Value::Text(name.to_owned());
    let models = scene.all().into_iter();
    models
        .filter(|&model| setting(scene, model, "name") == name)
        .collect()
}

#[test]
fn a_pasted_cut_gives_both_sides() {
    let (mut scene, a, b) = two_blocks("paste-cut");
    let step = cut_low(&mut scene, a, "both");
    let (source, target) = (chain(&scene, a), chain(&scene, b));
    let before = entries(&scene);

    paste_onto(&mut scene, "clipboard.copy", &[step], b);

    let [half] = called(&scene, "box1, other half")[..] else {
        panic!("one other half");
    };
    assert!((volume(&scene, b) - 4800.0).abs() < 1.0);
    assert!((volume(&scene, half) - 7200.0).abs() < 1.0);
    assert_eq!(entries(&scene), before + 1);
    scene.run("edit.undo", &[]);
    assert_eq!(scene.all().len(), 3);
    assert_eq!((chain(&scene, a), chain(&scene, b)), (source, target));

    paste_onto(&mut scene, "clipboard.cut", &[step], a);

    let [half] = called(&scene, "box0, other half")[..] else {
        panic!("one other half");
    };
    assert!((volume(&scene, a) - 3200.0).abs() < 1.0);
    assert!((volume(&scene, half) - 4800.0).abs() < 1.0);
}

#[test]
fn a_pasted_frozen_step_works_on_the_model_it_is_pasted_into() {
    let (mut scene, a, b) = two_blocks("paste-frozen");
    let step = cut_low(&mut scene, a, "this");
    scene.run("step.freeze", &[("step", link(step))]);

    for (how, model, left) in [("clipboard.copy", b, 4800.0), ("clipboard.cut", a, 3200.0)] {
        paste_onto(&mut scene, how, &[step], model);

        let pasted = scene.step(model, scene::CUT);
        assert_eq!(setting(&scene, pasted, "frozen"), Value::Bool(false));
        assert!((volume(&scene, model) - left).abs() < 1.0, "{how}");
    }
}

#[test]
fn pasted_drain_holes_give_their_plugs() {
    let (mut scene, a, b) = two_blocks("paste-plugs");
    let hollow = add(&mut scene, a, scene::HOLLOW);
    let hole = [
        ("model", link(a)),
        ("spot", spot([6.0, 6.0, 20.0], DVec3::Z)),
        ("plug", Value::Bool(true)),
    ];
    scene.run("shape.add_hole", &hole);
    let step = scene.step(a, scene::HOLES);

    paste_onto(&mut scene, "clipboard.copy", &[hollow, step], b);

    let [plugs] = called(&scene, "box1, plugs")[..] else {
        panic!("one model of plugs");
    };
    assert!(volume(&scene, plugs) > 0.0);

    paste_onto(&mut scene, "clipboard.cut", &[step], a);

    let [plugs] = called(&scene, "box0, plugs")[..] else {
        panic!("one model of plugs");
    };
    assert!(volume(&scene, plugs) > 0.0);
}

#[test]
fn a_pasted_position_turns_about_the_middle_of_its_model() {
    let (mut scene, a, b) = two_blocks("paste-pivot");
    let step = add(&mut scene, a, scene::PLACE);
    let turn = [
        ("step", link(step)),
        ("name", Value::Text("turn".to_owned())),
        (
            "value",
            Value::Rotation(DVec3::new(0.0, 0.0, std::f64::consts::FRAC_PI_2)),
        ),
    ];
    scene.run("step.set", &turn);

    for (how, model) in [("clipboard.copy", b), ("clipboard.cut", a)] {
        let step = scene.step(a, scene::PLACE);
        let middle = footprint(&scene, model).centre();
        // Cut takes the step off the block before it goes back on it.
        paste_onto(&mut scene, how, &[step], model);

        let now = footprint(&scene, model).centre();
        assert!(now.abs_diff_eq(middle, 1e-3), "{how}: {now:?} {middle:?}");
    }
}

#[test]
fn a_step_pasted_onto_a_supported_model_goes_before_the_supports() {
    let (mut scene, a, b) = two_blocks("paste-supported");
    let step = add(&mut scene, a, scene::HOLLOW);
    add(&mut scene, a, scene::SUPPORTS);
    add(&mut scene, b, scene::SUPPORTS);

    for (how, model) in [("clipboard.copy", b), ("clipboard.cut", a)] {
        let step = if model == a {
            step
        } else {
            scene.step(a, scene::HOLLOW)
        };
        paste_onto(&mut scene, how, &[step], model);

        let steps = chain(&scene, model);
        let at = |step| steps.iter().position(|&id| id == step).unwrap();
        let hollow = at(scene.step(model, scene::HOLLOW));
        assert!(hollow < at(scene.step(model, scene::SUPPORTS)), "{how}");
    }
}

#[test]
fn a_paste_follows_the_whole_of_a_folded_group() {
    let (mut scene, a, _, steps) = with_shell_steps("paste-after-fold");
    let folded = [
        ("steps", Value::RefList(steps[..2].to_vec())),
        ("name", Value::Text("Shell".to_owned())),
    ];
    scene.run("graph.fold", &folded);
    let fold = setting(&scene, steps[0], "fold");
    let Value::Ref(Some(id)) = fold else {
        panic!("the steps are folded");
    };
    let before = chain(&scene, a);

    // A chosen folded group has its first step selected.
    scene.run("clipboard.copy", &[("steps", Value::RefList(vec![id]))]);
    scene.run("clipboard.paste", &[("after", link(steps[0]))]);

    let after = chain(&scene, a);
    let end = before.len() - 1;
    assert_eq!(after[..end], before[..end]);
    assert_eq!(after.last(), before.last());
    let new = setting(&scene, after[end], "fold");
    assert_ne!(new, fold);
    assert_ne!(new, Value::Ref(None));
    assert_eq!(setting(&scene, after[end + 1], "fold"), new);
    assert_eq!(setting(&scene, steps[1], "fold"), fold);
}

#[test]
fn a_pasted_hole_is_found_on_the_face_of_the_pasted_cut() {
    let (mut scene, a, b) = two_blocks("paste-places");
    let cut = cut_low(&mut scene, a, "this");
    let on_cut = Value::Spot {
        at: DVec3::new(6.0, 6.0, 8.0),
        facing: DVec3::Z,
        origin: u32::try_from(cut.raw()).unwrap(),
    };
    scene.run("shape.add_hole", &[("model", link(a)), ("spot", on_cut)]);
    let holes = scene.step(a, scene::HOLES);

    for (how, model) in [("clipboard.copy", b), ("clipboard.cut", a)] {
        let steps = [cut, holes];
        paste_onto(&mut scene, how, &steps, model);

        let pasted = scene.step(model, scene::HOLES);
        let state = scene.engine.evaluator().state(model, pasted);
        assert_eq!(state.places[0].state, AnchorState::Held, "{how}");
    }
}
