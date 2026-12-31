// SPDX-License-Identifier: AGPL-3.0-only
use glam::{DVec3, Vec3};
use vulcan_graph::{Value, built_in_name as name, scene};

use crate::IssueKind;
use crate::fixtures::link;
use crate::shape::vent::tests::{checked, issues_of, pocketed, press};

#[test]
fn filling_twice_keeps_one_step() {
    let (size, pocket) = (Vec3::new(30.0, 20.0, 10.0), Vec3::new(8.0, 12.0, 10.0));
    let (mut scene, block) = pocketed("fill-twice", size, pocket, &[-7.0, 7.0]);
    let middle = scene.engine.world_box(block).unwrap().centre();
    for aside in [-7.0, 7.0] {
        let at = Value::Point3(middle + DVec3::X * aside);
        let params = [
            ("model", link(block)),
            ("at", at),
            ("height", Value::mm(4.0)),
        ];
        scene.run("shape.fill_hollow", &params);
    }

    let step = scene.step(block, scene::FILL);
    let info = scene.engine.evaluator().state(block, step);
    assert_eq!(info.facts, "2 fills");
    let document = scene.engine.session().editor().document();
    let fills = scene::steps_of(document, block)
        .into_iter()
        .filter(|&id| document.object(id).unwrap().kind().to_string() == scene::FILL);
    assert_eq!(fills.count(), 1);
    let Some(Value::Items(items)) = document.object(step).unwrap().value(&name("fills")) else {
        panic!("the step has fills");
    };
    assert_eq!(items.len(), 2);
}

#[test]
fn a_cup_on_the_plate_can_be_filled() {
    // A recess of 1.5 mm in the underside.
    let core = (Vec3::new(12.0, 12.0, 3.0), DVec3::new(0.0, 0.0, -5.0));
    let (mut scene, block, plate) = checked("fill-cup", Vec3::new(20.0, 20.0, 10.0), &[core]);
    let found = issues_of(&mut scene, plate, IssueKind::Cup);
    assert_eq!((found.len(), found[0].model), (1, Some(block)));
    press(&mut scene, &found[0], "shape.fill_hollow");
    assert_eq!(issues_of(&mut scene, plate, IssueKind::Cup), []);
}

#[test]
fn filling_a_wide_cup_ends_the_issue() {
    // A hollow with a floor of its own that is open at the top.
    let core = (Vec3::new(24.0, 24.0, 10.0), DVec3::new(0.0, 0.0, 2.02));
    let (mut scene, block, plate) = checked("fill-wide", Vec3::new(30.0, 30.0, 10.0), &[core]);
    let found = issues_of(&mut scene, plate, IssueKind::Cup);
    assert_eq!((found.len(), found[0].model), (1, Some(block)));
    press(&mut scene, &found[0], "shape.fill_hollow");
    assert_eq!(issues_of(&mut scene, plate, IssueKind::Cup), []);
    let info = scene
        .engine
        .evaluator()
        .state(block, scene.step(block, scene::FILL));
    assert_eq!(info.warnings, []);
}
