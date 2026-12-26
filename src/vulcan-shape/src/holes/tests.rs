// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for drain holes and their plugs.

use glam::{DVec3, Vec3};
use vulcan_geom::surface::SurfaceTree;

use super::*;
use crate::PieceKind;
use crate::solid::tests::{cuboid, run};

/// A cube of 20 mm round the origin and a cavity of 16 mm inside it.
fn hollow_cube() -> (Mesh, Mesh) {
    let block = |half: f32| {
        let edges = [Vec3::X * half, Vec3::Y * half, Vec3::Z * half];
        cuboid(Vec3::ZERO, edges)
    };
    (block(10.0), inward(block(8.0)))
}

fn inward(mut mesh: Mesh) -> Mesh {
    for face in &mut mesh.faces {
        face.swap(1, 2);
    }
    mesh
}

fn hole(at: DVec3, facing: DVec3, sides: Option<u32>) -> Hole {
    Hole {
        spot: Spot {
            at,
            facing,
            origin: 0,
        },
        width_mm: 3.0,
        sides,
        plug: true,
    }
}

fn drilled(
    part: &Mesh,
    cavity: &Mesh,
    hole: &Hole,
    size: DVec3,
    task: &TaskContext,
) -> Option<Drill> {
    let part_tree = SurfaceTree::new(part, task).expect("not cancelled");
    let cavity_tree = SurfaceTree::new(cavity, task).expect("not cancelled");
    let surface = |mesh, tree| Surface { mesh, tree };
    drill(
        hole,
        &surface(part, &part_tree),
        Some(&surface(cavity, &cavity_tree)),
        size,
    )
}

/// The hole drilled into the bodies.
fn holed(part: &Mesh, cavity: &Mesh, hole: Hole, task: &TaskContext) -> Drilled {
    let drill = drilled(part, cavity, &hole, DVec3::ONE, task).expect("a cavity behind the hole");
    drill_all(&[part, cavity], &[(hole, drill)], DVec3::ONE, task).expect("drilled")
}

fn volume(mesh: &Mesh, task: &TaskContext) -> f64 {
    Solid::of(0, &[mesh], task).expect("closed").volume_mm3()
}

#[test]
fn a_hole_opens_the_cavity() {
    let (part, cavity) = hollow_cube();
    let (before, after, kinds) = run(move |task| {
        let top = hole(DVec3::new(0.0, 0.0, 10.0), DVec3::Z, None);
        let before = Solid::of(0, &[&part, &cavity], task).expect("closed");
        let out = holed(&part, &cavity, top, task);
        let kinds: Vec<PieceKind> = out.pieces.iter().map(|piece| piece.kind).collect();
        (
            before.volume_mm3(),
            volume(&out.pieces[0].mesh, task),
            kinds,
        )
    });

    assert_eq!(kinds, [PieceKind::Part]);
    let wall = std::f64::consts::PI * 1.5 * 1.5 * 2.0;
    assert!(
        (before - after - wall).abs() < 0.01 * wall,
        "{}",
        before - after
    );
}

#[test]
fn a_hole_beside_a_solid_place_has_no_cavity() {
    let (part, cavity) = hollow_cube();
    let beside = hole(DVec3::new(9.0, 0.0, 10.0), DVec3::Z, None);
    let drill = run(move |task| drilled(&part, &cavity, &beside, DVec3::ONE, task));

    assert_eq!(drill, None);
}

#[test]
fn a_plug_fits_with_its_gap() {
    let (part, cavity) = hollow_cube();
    let (overlap, gaps, outer) = run(move |task| {
        let side = hole(DVec3::new(10.0, 0.0, 0.0), DVec3::X, Some(6));
        let out = holed(&part, &cavity, side, task);
        let [plug] = out.plugs.as_slice() else {
            panic!("one plug: {}", out.plugs.len());
        };
        let holed = &out.pieces[0].mesh;
        let solid = |mesh| Solid::of(0, &[mesh], task).expect("closed");
        let overlap = solid(&plug.mesh)
            .intersect(&solid(holed), task)
            .expect("a solid")
            .volume_mm3();

        let tree = SurfaceTree::new(holed, task).expect("not cancelled");
        let (mut gaps, mut outer) = (Vec::new(), Vec::new());
        for (face, from) in plug.from.iter().enumerate() {
            let from = from.expect("every face comes from an input");
            let corners = plug.mesh.corners(face).map(|corner| corner.as_dvec3());
            if from.solid == 1 {
                let middle = (corners[0] + corners[1] + corners[2]) / 3.0;
                let nearest = tree.nearest(holed, middle, f64::INFINITY, None, None);
                gaps.push(nearest.expect("a nearest point").distance_mm);
            } else if from.body == 0 {
                outer.extend(corners.map(|corner| corner.x));
            }
        }
        (overlap, gaps, outer)
    });

    assert!(overlap < 1e-6, "{overlap}");
    assert!(!gaps.is_empty() && !outer.is_empty());
    for gap in gaps {
        assert!((gap - PLUG_GAP_MM).abs() < 0.01, "{gap}");
    }
    assert!(outer.iter().all(|x| (x - 10.0).abs() < 1e-5), "{outer:?}");
}

#[test]
fn a_slanted_wall_is_drilled_through() {
    let (part, _) = hollow_cube();
    // A round wall, 8 mm from the Y axis, slanting across the whole width of the hole.
    let round = outline(DVec3::Y, None);
    let ends = DVec3::Y * 8.0;
    let cavity = inward(prism(-ends, ends, &round, 8.0, DVec3::ONE));
    let lows = run(move |task| {
        let top = hole(DVec3::new(5.0, 0.0, 10.0), DVec3::Z, None);
        let out = holed(&part, &cavity, top, task);
        let holed = &out.pieces[0].mesh;
        let tree = SurfaceTree::new(holed, task).expect("not cancelled");
        outline(DVec3::NEG_Z, None)
            .into_iter()
            .map(|offset| {
                let from = DVec3::new(5.0, 0.0, 11.0) + offset * 1.48;
                let hit = tree.first_hit(holed, from, DVec3::NEG_Z, f64::INFINITY);
                hit.expect("the floor of the cavity").at.z
            })
            .collect::<Vec<f64>>()
    });

    // Every line into the mouth comes down through the wall to the far side of the cavity.
    assert!(lows.iter().all(|&z| z < 0.0), "{lows:?}");
}
