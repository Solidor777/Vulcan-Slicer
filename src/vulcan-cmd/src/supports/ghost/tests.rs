// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the ghost of a support.

use glam::{DAffine3, DVec3};

use super::*;
use crate::supports::tests::Bench;

impl Bench {
    /// A Supports step with no rules, and an Edit supports step with the built-in type Medium.
    pub(in crate::supports) fn support_steps(&mut self) -> (ObjectId, ObjectId) {
        let supports = self.add_step("step.supports");
        let none = Value::Items(Vec::new());
        self.run(
            "step.set",
            &[
                ("step", Value::Ref(Some(supports))),
                ("name", Value::Text("rules".to_owned())),
                ("value", none),
            ],
        );
        let edits = self.add_step("step.edit_supports");
        let mut medium = lock(&self.engine.library)
            .get(Kind::SupportType, "Medium")
            .unwrap()
            .values
            .clone();
        medium.insert(name("name"), Value::Text("Medium".to_owned()));
        self.add_item(edits, "types", "type", &medium);
        (supports, edits)
    }

    /// The point `x`, `y` of the way across the box round the model, on the plate.
    pub(in crate::supports) fn under(&self, x: f64, y: f64) -> DVec3 {
        let around = self.engine.world_box(self.model()).unwrap();
        let size = around.size();
        DVec3::new(around.min.x + x * size.x, around.min.y + y * size.y, 0.0)
    }

    /// The corners of each face of the trees of the model, on the plate: the raft follows them in
    /// the mesh.
    fn support_faces(&self) -> Vec<[DVec3; 3]> {
        let bodies = self.engine.evaluator().bodies(self.model(), None).unwrap();
        let support = bodies
            .bodies
            .iter()
            .find(|body| body.role == BodyRole::Support)
            .unwrap();
        let trees = bodies.supports.as_ref().unwrap().set.tree_ends.last();
        let mut faces = faces(&support.mesh, &support.placement);
        faces.truncate(trees.map_or(0, |&end| end as usize));
        faces
    }

    /// The ghost of a new support under the point `x`, `y` of the model.
    fn ghost_under(&mut self, x: f64, y: f64) -> Arc<Ghost> {
        let ask = GhostAsk::Add {
            from: self.under(x, y) - DVec3::Z * 10.0,
            direction: DVec3::Z,
            type_name: "Medium".to_owned(),
            shape: Shape::Tree,
            lean: 45.0_f64.to_radians(),
            cut: None,
        };
        self.engine.ask_ghost(self.model(), Some(ask.clone()));
        self.pump_until(|engine| engine.ghost().is_some_and(|ghost| ghost.ask == ask));
        self.engine.ghost().unwrap()
    }
}

fn faces(mesh: &Mesh, placement: &DAffine3) -> Vec<[DVec3; 3]> {
    (0..mesh.faces.len())
        .map(|face| {
            mesh.corners(face)
                .map(|corner| placement.transform_point3(corner.as_dvec3()))
        })
        .collect()
}

/// Whether `made` has each face of `ghost`, corner by corner within 0.01 mm.
fn has(made: &[[DVec3; 3]], ghost: &[[DVec3; 3]]) -> bool {
    ghost.iter().all(|face| {
        made.iter()
            .any(|other| face.iter().zip(other).all(|(a, b)| a.distance(*b) < 0.01))
    })
}

#[test]
fn a_ghost_shows_what_the_command_then_makes() {
    let mut cube = Bench::new("shows");
    let ghost_faces = |ghost: &Ghost| {
        let (mesh, placement) = ghost.made.clone().unwrap();
        faces(&mesh, &placement)
    };
    // The model has no supports yet.
    let first = cube.ghost_under(0.3, 0.3);
    let (_, edits) = cube.support_steps();
    cube.add_item(edits, "edits", "add", &first.edit.as_ref().unwrap().values);
    let (ghost, made) = (ghost_faces(&first), cube.support_faces());
    assert_eq!(made.len(), ghost.len());
    assert!(has(&made, &ghost));

    let second = cube.ghost_under(0.7, 0.7);
    cube.add_item(edits, "edits", "add", &second.edit.as_ref().unwrap().values);
    let (ghost, all) = (ghost_faces(&second), cube.support_faces());
    assert_eq!(all.len(), made.len() + ghost.len());
    assert!(has(&all, &ghost));
    cube.close();
}
