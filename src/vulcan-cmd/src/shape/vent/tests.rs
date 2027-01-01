// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DVec3, Vec3};
use vulcan_graph::eval::StepState;
use vulcan_graph::{KindId, ObjectId, Value, built_in_name as name, scene};

use crate::checks::CheckState;
use crate::fixtures::{Scene, link};
use crate::issues::tests::save_resin;
use crate::{FixAct, Issue, IssueKind, ListRow};

/// A block of `size` with a box cut out of it for each of `cores`: its size, and how far its
/// middle is from that of the block.
fn cored(test: &str, size: Vec3, cores: &[(Vec3, DVec3)]) -> (Scene, ObjectId) {
    let mut sizes = vec![size];
    sizes.extend(cores.iter().map(|&(core, _)| core));
    let mut scene = Scene::new(test, &sizes);
    let block = scene.models[0];
    for (&core, &(_, off)) in scene.models.clone()[1..].iter().zip(cores) {
        let middle = |scene: &Scene, id| scene.engine.world_box(id).unwrap().centre();
        let by = middle(&scene, block) + off - middle(&scene, core);
        let objects = ("objects", Value::RefList(vec![core]));
        scene.run("object.move", &[objects, ("by", Value::Point3(by))]);
        scene.run(
            "shape.subtract",
            &[("model", link(block)), ("with", link(core))],
        );
    }
    (scene, block)
}

/// A block of `size` with a pocket for each of `pockets`, which is that far to the side of the
/// middle: boxes of `pocket`, their middles 2 mm above that of the block.
pub(in crate::shape) fn pocketed(
    test: &str,
    size: Vec3,
    pocket: Vec3,
    pockets: &[f64],
) -> (Scene, ObjectId) {
    let cores: Vec<_> = pockets
        .iter()
        .map(|&aside| (pocket, DVec3::new(aside, 0.0, 2.0)))
        .collect();
    cored(test, size, &cores)
}

/// The holes of the last Drain holes step of `model`: where each is on the plate, and the way it
/// faces.
fn holes(scene: &Scene, model: ObjectId) -> Vec<(DVec3, DVec3)> {
    let step = scene.step(model, scene::HOLES);
    let document = scene.engine.session().editor().document();
    let Some(Value::Items(holes)) = document.object(step).unwrap().value(&name("holes")) else {
        panic!("the step has holes");
    };
    let frame = scene.engine.evaluator().frames().end(model);
    holes
        .iter()
        .map(|hole| {
            let &Value::Spot { at, facing, .. } = &hole.values[&name("spot")] else {
                panic!("a hole has its place");
            };
            (frame.transform_point3(at), facing)
        })
        .collect()
}

/// A cup with a floor of 2 mm and walls of 4 mm, raised by `lift`, then vented from its middle:
/// where the hole is on the plate, and the way it faces.
fn vented(test: &str, lift: f64) -> (DVec3, DVec3) {
    let (size, pocket) = (Vec3::new(20.0, 20.0, 10.0), Vec3::new(12.0, 12.0, 10.0));
    let (mut scene, cup) = pocketed(test, size, pocket, &[0.0]);
    if lift > 0.0 {
        let objects = ("objects", Value::RefList(scene.models.clone()));
        let by = ("by", Value::Point3(DVec3::Z * lift));
        scene.run("object.move", &[objects, by]);
    }
    let at = scene.engine.world_box(cup).unwrap().centre();
    scene.run(
        "shape.vent",
        &[("model", link(cup)), ("at", Value::Point3(at))],
    );

    let step = scene.step(cup, scene::HOLES);
    let info = scene.engine.evaluator().state(cup, step);
    assert_eq!((info.state, info.warnings), (StepState::Ready, Vec::new()));
    holes(&scene, cup)[0]
}

#[test]
fn a_vent_does_not_end_on_the_plate() {
    let (at, facing) = vented("vent-wall", 0.0);
    assert!(facing.z.abs() < 1e-6, "through a wall: {facing}");
    assert!(at.z >= 1.0, "clear of the plate: {at}");
}

#[test]
fn a_raised_cup_is_vented_through_its_floor() {
    let (at, facing) = vented("vent-floor", 5.0);
    assert!(facing.abs_diff_eq(DVec3::NEG_Z, 1e-6), "{facing}");
    assert!((at.z - 5.0).abs() < 1e-4, "{at}");
}

#[test]
fn a_vented_cup_on_the_plate_is_no_cup_any_more() {
    // A ceiling of 2 mm and walls of 4 mm, open to the plate.
    let core = (Vec3::new(12.0, 12.0, 10.0), DVec3::new(0.0, 0.0, -2.0));
    vent_ends_the_cup("vent-checked", Vec3::new(20.0, 20.0, 10.0), core);
}

/// The issues of the kind `kind` of `scene`'s plate, once everything on it is checked with the
/// resin "Grey".
pub(in crate::shape) fn issues_of(
    scene: &mut Scene,
    plate: ObjectId,
    kind: IssueKind,
) -> Vec<Issue> {
    scene.pump_until(|engine| {
        engine.is_settled() && engine.issues(plate).state == CheckState::Ready
    });
    let list = scene.engine.issues(plate);
    let found = list.issues.iter().filter(|issue| issue.kind == kind);
    found.cloned().collect()
}

/// A block of `size` with a box cut out of it for each of `cores`, on a plate with the resin
/// "Grey".
pub(in crate::shape) fn checked(
    test: &str,
    size: Vec3,
    cores: &[(Vec3, DVec3)],
) -> (Scene, ObjectId, ObjectId) {
    let folder = format!("vulcan-scene-{test}-{}", std::process::id());
    save_resin(&std::env::temp_dir().join(folder).join("data"));
    let (mut scene, block) = cored(test, size, cores);
    let kind = KindId::parse(scene::PLATE).unwrap();
    let document = scene.engine.session().editor().document();
    let plate = document.objects_of_kind(&kind).next().unwrap().id();
    let resin = ("name", Value::Text("Grey".to_owned()));
    scene.run("plate.set_resin", &[("plate", link(plate)), resin]);
    (scene, block, plate)
}

/// Presses the button of `issue` that runs the command `wanted`.
pub(in crate::shape) fn press(scene: &mut Scene, issue: &Issue, wanted: &str) {
    let found = issue.fixes.iter().find_map(|fix| match &fix.act {
        FixAct::Run { command, params } if command.to_string() == wanted => {
            Some((command.clone(), params.clone()))
        }
        _ => None,
    });
    let (command, params) = found.expect("the issue has the button");
    scene.engine.run(&command, &params, None).unwrap();
    scene.settle();
}

/// Checks that the one cup of the block leaves the list when it is vented from its button.
fn vent_ends_the_cup(test: &str, size: Vec3, core: (Vec3, DVec3)) {
    let (mut scene, cup, plate) = checked(test, size, &[core]);
    let found = issues_of(&mut scene, plate, IssueKind::Cup);
    assert_eq!((found.len(), found[0].model), (1, Some(cup)));
    press(&mut scene, &found[0], "shape.vent");
    assert_eq!(issues_of(&mut scene, plate, IssueKind::Cup), []);
}

#[test]
fn a_shallow_cup_on_the_plate_can_be_vented() {
    // A recess of 1.5 mm in the underside.
    let core = (Vec3::new(12.0, 12.0, 3.0), DVec3::new(0.0, 0.0, -5.0));
    vent_ends_the_cup("vent-shallow", Vec3::new(20.0, 20.0, 10.0), core);
}

#[test]
fn a_wide_cup_keeps_no_closed_layer() {
    // A floor whose top is 2.02 mm up, just under the middle of a layer.
    let core = (Vec3::new(24.0, 24.0, 10.0), DVec3::new(0.0, 0.0, 2.02));
    vent_ends_the_cup("vent-wide", Vec3::new(30.0, 30.0, 10.0), core);
}

#[test]
fn draining_trapped_resin_ends_the_issue() {
    // A closed hollow.
    let core = (Vec3::new(12.0, 12.0, 6.0), DVec3::ZERO);
    let (mut scene, block, plate) = checked("vent-drain", Vec3::new(20.0, 20.0, 10.0), &[core]);
    let found = issues_of(&mut scene, plate, IssueKind::Trap);
    assert_eq!((found.len(), found[0].model), (1, Some(block)));
    press(&mut scene, &found[0], "shape.vent");
    assert_eq!(issues_of(&mut scene, plate, IssueKind::Trap), []);
}

#[test]
fn a_vent_does_not_end_behind_a_rib() {
    // Between the two pockets stands a rib of 2 mm, thinner than the walls round them.
    let (size, pocket) = (Vec3::new(30.0, 20.0, 10.0), Vec3::new(8.0, 12.0, 10.0));
    let (mut scene, block) = pocketed("vent-rib", size, pocket, &[-5.0, 5.0]);
    let bounds = scene.engine.world_box(block).unwrap();
    let at = bounds.centre() - DVec3::X * 5.0;
    scene.run(
        "shape.vent",
        &[("model", link(block)), ("at", Value::Point3(at))],
    );

    let (at, facing) = holes(&scene, block)[0];
    let out = at + facing * 0.1;
    assert!(
        out.cmplt(bounds.min).any() || out.cmpgt(bounds.max).any(),
        "{at} facing {facing}"
    );
}

#[test]
fn a_step_that_is_off_gets_no_hole() {
    let (size, pocket) = (Vec3::new(20.0, 20.0, 10.0), Vec3::new(12.0, 12.0, 10.0));
    let (mut scene, cup) = pocketed("vent-off", size, pocket, &[0.0]);
    let at = Value::Point3(scene.engine.world_box(cup).unwrap().centre());
    let params = [("model", link(cup)), ("at", at)];
    scene.run("shape.vent", &params);
    let off = scene.step(cup, scene::HOLES);
    let switched = [("step", link(off)), ("on", Value::Bool(false))];
    scene.run("step.set_on", &switched);
    let held = holes(&scene, cup);
    scene.run("shape.vent", &params);

    let on = scene.step(cup, scene::HOLES);
    assert_ne!(on, off);
    assert_eq!(holes(&scene, cup).len(), 1);
    let document = scene.engine.session().editor().document();
    let Some(Value::Items(items)) = document.object(off).unwrap().value(&name("holes")) else {
        panic!("the step has holes");
    };
    assert_eq!(items.len(), held.len());
}

#[test]
fn a_vent_with_no_way_out_says_so_until_the_cup_is_gone() {
    // A pocket open to the plate, inside a moat that every level way out of it crosses.
    let core = |size: Vec3, x: f64, y: f64| (size, DVec3::new(x, y, -2.0));
    let (side, end) = (Vec3::new(4.0, 20.0, 10.0), Vec3::new(12.0, 4.0, 10.0));
    let cores = [
        core(Vec3::new(6.0, 6.0, 10.0), 0.0, 0.0),
        core(side, -8.0, 0.0),
        core(side, 8.0, 0.0),
        core(end, 0.0, -8.0),
        core(end, 0.0, 8.0),
    ];
    let (mut scene, block, plate) = checked("vent-no-way", Vec3::new(30.0, 30.0, 10.0), &cores);
    let middle = scene.engine.world_box(block).unwrap().centre().truncate();
    let off = |issue: &Issue| issue.at.truncate().distance(middle);
    let mut found = issues_of(&mut scene, plate, IssueKind::Cup);
    found.sort_by(|a, b| off(a).total_cmp(&off(b)));
    let told = |scene: &Scene| {
        let rows = scene.engine.list_rows(plate);
        rows.iter().find_map(|row| match row {
            ListRow::Problem(problem) if problem.text.key().to_string() == "shape.no_way_out" => {
                Some(problem.text.clone())
            }
            _ => None,
        })
    };

    press(&mut scene, &found[0], "shape.vent");
    assert!(told(&scene).is_some(), "the refusal is listed");

    press(&mut scene, &found[0], "shape.fill_hollow");
    issues_of(&mut scene, plate, IssueKind::Cup);
    assert_eq!(told(&scene), None);
}
