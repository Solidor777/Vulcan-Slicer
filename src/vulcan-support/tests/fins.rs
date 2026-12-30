// SPDX-License-Identifier: AGPL-3.0-only
//! Fins hold what they claim, on five shapes of the test set of support-fins.

use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::surface::SurfaceTree;
use vulcan_support::find::{Ask, Solid, Where, find};
use vulcan_support::fins;
use vulcan_support::mesher;
use vulcan_support::placed::{Clearances, ModelParts, Placed};
use vulcan_support::rules::{Rule, Surfaced, run};
use vulcan_support::{Base, Braces, Group, Raft, Shape, SupportSet, SupportType};
use vulcan_task::{Cancelled, Pool, PoolConfig, Queue, TaskContext, TaskEnd};

mod holds;
#[path = "holds/shapes.rs"]
mod shapes;

use holds::{Held, check};

const LIFT_MM: f64 = 5.0;
/// Thicker than a print's, so that the check is quick; it measures the channel in each layer's
/// outlines, which the thickness does not blur.
const LAYER_MM: f64 = 0.1;
const SPACING_MM: f32 = 4.0;

/// The least free distance two walls are to keep, millimetres: the channel less what the cuts
/// and the arithmetic may take.
const LEAST_APART_MM: f32 = 1.95;

const OVERHANGS: Where = Where::Overhangs {
    from_deg: 45.0,
    to_deg: 90.0,
};

fn size(name: &str, [tip_mm, head_mm, trunk_mm, foot_mm, foot_height_mm]: [f32; 5]) -> SupportType {
    SupportType {
        name: name.to_owned(),
        tip_mm,
        tip_depth_mm: 0.07,
        head_mm,
        trunk_mm,
        foot_mm,
        foot_height_mm,
        widest_trunk_mm: 3.0,
        most_tips: 8,
        distance_mm: 0.6,
        steepest_lean_deg: 45.0,
        small_pillars: true,
        tines: true,
        gap_mm: 0.6,
        tine_distance_mm: 4.0,
    }
}

/// The lowest places on upright supports, the overhangs on fins and the islands on trees.
fn rules(tines: bool) -> Vec<Rule> {
    let light = size("Light", [0.25, 2.0, 0.8, 4.0, 0.6]);
    let medium = size("Medium", [0.35, 2.0, 1.0, 6.0, 0.8]);
    let heavy = size("Heavy", [0.45, 2.5, 1.2, 8.0, 1.0]);
    let rule = |number, place, size: SupportType, shape| Rule {
        number,
        place,
        height_mm: [0.0, f32::INFINITY],
        area_mm2: [0.0, f32::INFINITY],
        group: Group {
            size: SupportType { tines, ..size },
            shape,
            lean_deg: 45.0,
            spacing_mm: SPACING_MM,
        },
        join: true,
    };
    vec![
        rule(1, Where::Lowest, heavy, Shape::Vertical),
        rule(2, OVERHANGS, medium, Shape::Fin),
        rule(3, Where::Islands, light, Shape::Tree),
    ]
}

/// A model under its supports.
struct Supported {
    model: ModelParts,
    set: SupportSet,
    supports: Mesh,
}

/// `work` done on a worker.
fn on_a_worker<T: Send + 'static>(
    work: impl FnOnce(&TaskContext) -> Result<T, Cancelled> + Send + 'static,
) -> T {
    let pool = Pool::new(PoolConfig {
        workers: 8,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "fins", work);
    let TaskEnd::Done(Ok(done)) = task.wait() else {
        panic!("the work was neither cancelled nor broken");
    };
    done
}

/// `mesh`, which stands on the plate, raised over a plate raft, and what `rules` put under it.
fn ruled(mesh: Mesh, rules: Vec<Rule>) -> (ModelParts, SupportSet) {
    on_a_worker(move |task| {
        let mesh = Arc::new(mesh);
        let tree = Arc::new(SurfaceTree::new(&mesh, task)?);
        let lift = DAffine3::from_translation(DVec3::Z * LIFT_MM);
        let model = ModelParts {
            parts: vec![(mesh, tree, lift, true)],
            frame: lift,
        };
        let start = SupportSet {
            base: Base {
                lift_mm: LIFT_MM as f32,
                raft: Raft::Plate { thickness_mm: 1.0 },
                braces: Braces::Zigzag { from_mm: 15.0 },
                on_model: true,
            },
            passes: 0,
            types: Vec::new(),
            groups: Vec::new(),
            tips: Vec::new(),
            trees: Vec::new(),
            braces: Vec::new(),
            fins: Vec::new(),
            rules: Vec::new(),
            edits: Vec::new(),
            tree_ends: Vec::new(),
            fin_ends: Vec::new(),
        };
        let surfaced = [Surfaced::default()];
        let set = run(&model, &surfaced, &rules, start, LAYER_MM, task)?;
        Ok((model, set))
    })
}

/// `mesh` under the supports of `rules`, meshed.
fn supported(mesh: Mesh, rules: Vec<Rule>) -> Supported {
    let (model, mut set) = ruled(mesh, rules);
    on_a_worker(move |task| {
        let walls = fins::walls(&set, task)?;
        let clearances = Clearances::default();
        let placed = Placed::new(&model, &clearances);
        let placed = match &walls {
            Some(walls) => placed.beside(walls),
            None => placed,
        };
        let supports = mesher::mesh(&mut set, &placed, task)?;
        Ok(Supported {
            model,
            set,
            supports,
        })
    })
}

/// The supports that [`rules`] give `mesh` with trees where they ask for fins.
fn without_fins(mesh: Mesh) -> SupportSet {
    let mut rules = rules(true);
    for rule in &mut rules {
        if rule.group.shape == Shape::Fin {
            rule.group.shape = Shape::Tree;
        }
    }
    ruled(mesh, rules).1
}

/// What the check finds on `supported`, the sheets being those of the overhang rule.
fn checked(supported: Supported, without: Arc<SupportSet>) -> Held {
    on_a_worker(move |task| {
        let (mesh, _, placement, _) = &supported.model.parts[0];
        let solid = Solid {
            mesh,
            to_plate: *placement,
            skin: None,
            paint: None,
            size: DVec3::ONE,
        };
        let ask = Ask {
            place: OVERHANGS,
            spacing_mm: SPACING_MM,
            inset_mm: 0.175,
            height_mm: [0.0, f32::INFINITY],
            area_mm2: [0.0, f32::INFINITY],
            sheets: true,
        };
        let finds = find(&[solid], LAYER_MM, &[ask], task)?;
        check(
            &supported.model,
            &finds.sheets[0],
            (&supported.set, &supported.supports),
            &without,
            SPACING_MM,
            LAYER_MM,
            task,
        )
    })
}

/// How many places `places` has and the first of them.
fn first(places: &[Vec3]) -> String {
    format!("{} {:?}", places.len(), &places[..places.len().min(10)])
}

/// Fails unless the fins of `mesh`, with tines or without as `with_tines` lists, hold what they
/// claim.
fn assert_holds(mesh: fn() -> Mesh, with_tines: &[bool]) {
    let mut faults = String::new();
    let without = Arc::new(without_fins(mesh()));
    for &tines in with_tines {
        let supported = supported(mesh(), rules(tines));
        assert!(!supported.set.fins.is_empty(), "no fin, tines {tines}");
        let held = checked(supported, Arc::clone(&without));
        let fine = held.unheld.is_empty()
            && held.loose_contacts.is_empty()
            && held.in_the_air.is_empty()
            && held.narrowest_mm >= LEAST_APART_MM;
        if !fine {
            faults += &format!(
                "\ntines {tines}: unheld {}; loose contacts {}; in the air {}; narrowest {} mm",
                first(&held.unheld),
                first(&held.loose_contacts),
                first(&held.in_the_air),
                held.narrowest_mm,
            );
        }
    }
    assert!(faults.is_empty(), "{faults}");
}

#[test]
fn fins_hold_a_low_ledge() {
    assert_holds(shapes::low_ledge, &[true, false]);
}

#[test]
fn fins_hold_a_ramp() {
    assert_holds(shapes::ramp, &[true, false]);
}

#[test]
fn fins_hold_a_ball() {
    assert_holds(shapes::ball, &[true, false]);
}

#[test]
fn fins_hold_a_lying_tube() {
    assert_holds(shapes::lying_tube, &[true, false]);
}

// The ring takes much the longest, so each of its two checks is a test of its own, which run at
// the same time.
#[test]
fn fins_with_tines_hold_a_lying_ring() {
    assert_holds(shapes::lying_ring, &[true]);
}

#[test]
fn fins_without_tines_hold_a_lying_ring() {
    assert_holds(shapes::lying_ring, &[false]);
}

/// Takes the faces of the fin numbered `fin` out of the mesh of `supported`.
fn unmesh(supported: &mut Supported, fin: usize) {
    let set = &mut supported.set;
    let trees = set.tree_ends.last().copied().unwrap_or(0);
    let from = fin
        .checked_sub(1)
        .map_or(trees, |before| set.fin_ends[before]);
    let to = set.fin_ends[fin];
    supported.supports.faces.drain(from as usize..to as usize);
    for end in &mut set.fin_ends[fin..] {
        *end -= to - from;
    }
}

#[test]
fn the_check_sees_a_fault() {
    let trees = Arc::new(without_fins(shapes::low_ledge()));
    // A fin with a neighbour on either side.
    let mut missing = supported(shapes::low_ledge(), rules(true));
    let fin = missing.set.fins.len() / 2;
    unmesh(&mut missing, fin);
    missing.set.fins.remove(fin);
    missing.set.fin_ends.remove(fin);
    assert!(!checked(missing, Arc::clone(&trees)).unheld.is_empty());

    let mut unmeshed = supported(shapes::low_ledge(), rules(true));
    unmesh(&mut unmeshed, fin);
    assert!(!checked(unmeshed, trees).loose_contacts.is_empty());
}
