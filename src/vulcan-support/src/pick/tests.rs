// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for picking supports.

use glam::{DVec3, Vec2, Vec3};
use vulcan_geom::Spot;

use super::*;
use crate::fins::{Fin, Piece, Station};
use crate::groups::{Group, Shape, SupportType};
use crate::set::{Base, Braces, Maker, Raft};
use crate::tree::{Landing, TreeNode};

/// A lone trunk at `y`, 20 mm tall.
fn trunk(point: usize, y: f32) -> SupportTree {
    let node = |z, parent, point| TreeNode {
        position: Vec3::new(0.0, y, z),
        radius_mm: 0.5,
        parent,
        point,
        head: None,
    };
    let landing = Landing {
        base: Vec3::new(0.0, y, 0.0),
        on_model: false,
        pad_offset: Vec2::ZERO,
        pad_cut: None,
        on_support: false,
        in_plate: false,
    };
    let nodes = vec![node(20.0, Some(1), Some(point)), node(18.0, None, None)];
    SupportTree::new(nodes, 1, landing)
}

/// A set of `trees` and `fins`, all of one group.
fn set_of(trees: Vec<SupportTree>, fins: Vec<Fin>) -> SupportSet {
    let size = SupportType {
        name: "Medium".to_owned(),
        tip_mm: 0.35,
        tip_depth_mm: 0.07,
        head_mm: 2.0,
        trunk_mm: 1.0,
        foot_mm: 6.0,
        foot_height_mm: 0.8,
        widest_trunk_mm: 3.0,
        most_tips: 6,
        distance_mm: 0.6,
        steepest_lean_deg: 45.0,
        small_pillars: true,
        tines: true,
        gap_mm: 0.6,
        tine_distance_mm: 4.0,
    };
    SupportSet {
        base: Base {
            lift_mm: 5.0,
            raft: Raft::None,
            braces: Braces::None,
            on_model: true,
        },
        passes: 1,
        types: Vec::new(),
        groups: vec![Group {
            size,
            shape: Shape::Vertical,
            lean_deg: 45.0,
            spacing_mm: 4.0,
        }],
        tips: Vec::new(),
        trees,
        braces: Vec::new(),
        fins,
        rules: Vec::new(),
        edits: Vec::new(),
        tree_ends: Vec::new(),
        fin_ends: Vec::new(),
    }
}

#[test]
fn picking_takes_the_nearer_of_two_trunks() {
    // The nearer one comes second, so that the order of the trees does not pick it.
    let set = set_of(vec![trunk(0, 10.0), trunk(1, 0.0)], Vec::new());

    let hit = grab(
        &set,
        Vec3::new(0.0, -50.0, 9.0),
        Vec3::Y,
        |_| 0.2,
        |_| [-1.0; 2],
    )
    .expect("a hit");

    assert_eq!((hit.tree, hit.part), (1, Part::Trunk));
}

/// A fin from x = -10 to 10 at y = 0, its edge 9.4 mm up.
fn fin() -> Fin {
    let station = |x: f32| {
        let top = Vec3::new(x, 0.0, 9.4);
        Station {
            sides: [top; 2],
            top,
        }
    };
    let spot = |x: f64| Spot {
        at: DVec3::new(x, 0.0, 10.0),
        facing: DVec3::NEG_Z,
        origin: 0,
    };
    Fin {
        ends: [spot(-10.0), spot(10.0)],
        maker: Maker::Hand { pass: 0, edit: 1 },
        group: 0,
        pieces: vec![Piece {
            stations: [-10.0, 0.0, 10.0].map(station).to_vec(),
            tines: Vec::new(),
            foot_mm: 1.0,
        }],
        missing_mm: 0.0,
    }
}

#[test]
fn a_ray_takes_the_end_or_the_middle_of_a_fin() {
    let set = set_of(vec![trunk(0, -5.0)], vec![fin()]);
    let part = |x: f32| {
        let from = Vec3::new(x, -50.0, 5.0);
        match grabbed(&set, from, Vec3::Y, |_| 0.2, |_| [-1.0; 2]) {
            Some(Grabbed::Fin { part, .. }) => Some(part),
            Some(Grabbed::Support(_)) | None => None,
        }
    };

    assert_eq!(part(9.0), Some(FinPart::End(1)));
    assert_eq!(part(4.0), Some(FinPart::Middle));
    // The trunk stands in front of the fin there.
    let from = Vec3::new(0.0, -50.0, 5.0);
    let met = grabbed(&set, from, Vec3::Y, |_| 0.2, |_| [-1.0; 2]);
    assert!(matches!(met, Some(Grabbed::Support(grab)) if grab.part == Part::Trunk));
}

#[test]
fn a_slab_leaves_only_what_lies_in_it_to_take() {
    let set = set_of(vec![trunk(0, 0.0)], Vec::new());
    // The view keeps what lies between 8 and 12 mm up, so the trunk's two ends are cut away.
    let slab = |at: Vec3| [at.z - 12.0, 8.0 - at.z];
    let met = |z: f32| {
        let from = Vec3::new(0.0, -50.0, z);
        grab(&set, from, Vec3::Y, |_| 0.2, slab).is_some()
    };

    assert!(met(10.0));
    assert!(!met(4.0));
    assert!(!met(16.0));
}
