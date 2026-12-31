// SPDX-License-Identifier: AGPL-3.0-only
use glam::Vec3;
use vulcan_geom::anchor::AnchorState;
use vulcan_graph::scene::{FILL, HOLLOW, REPAIR};
use vulcan_graph::{BodyRole, Item, ParamValues, Value, built_in_name as name};

use crate::made::tests::{Rig, cuboid, volume};

#[test]
fn a_fill_keeps_its_place_after_a_repair_step() {
    let mut rig = Rig::new();
    let (model, import) = rig.model(cuboid(Vec3::ZERO, Vec3::splat(20.0)));
    let hollow = rig.step(model, import, HOLLOW, &[]);
    let bodies = rig.bodies(model, hollow);
    let cavity = bodies
        .bodies
        .iter()
        .find(|body| body.role == BodyRole::Cavity)
        .unwrap();
    let [a, b, c] = cavity.mesh.corners(0).map(|corner| corner.as_dvec3());
    let spot = Value::Spot {
        at: (a + b + c) / 3.0,
        facing: (b - a).cross(c - a).normalize(),
        origin: cavity.mesh.origin(0),
    };
    let values: ParamValues = [("spot", spot), ("height", Value::mm(0.0))]
        .map(|(id, value)| (name(id), value))
        .into_iter()
        .collect();
    let item = Item {
        number: 1,
        kind: name("fill"),
        on: true,
        values,
    };
    let fill = rig.step(model, hollow, FILL, &[("fills", Value::Items(vec![item]))]);
    let filled = volume(&rig.bodies(model, fill));
    assert!((filled - 8000.0).abs() < 8.0, "{filled}");

    rig.step(model, hollow, REPAIR, &[]);

    let state = rig.evaluator.state(model, fill);
    assert!(state.warnings.is_empty(), "{:?}", state.warnings);
    assert_eq!(state.facts, "1 fill");
    let [place] = &state.places[..] else {
        panic!("one place: {:?}", state.places);
    };
    assert_eq!(place.state, AnchorState::Held);
    let again = volume(&rig.bodies(model, fill));
    assert!((again - filled).abs() < 8.0, "{again}");
}
