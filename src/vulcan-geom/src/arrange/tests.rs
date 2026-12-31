// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Tests for arranging.

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;
use crate::Mesh;

/// The result of `work`, run as a task.
fn run<T: Send + 'static>(
    work: impl FnOnce(&TaskContext) -> Result<T, Cancelled> + Send + 'static,
) -> T {
    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "arrange", work);
    let TaskEnd::Done(Ok(result)) = task.wait() else {
        panic!("the task was neither cancelled nor broken");
    };
    result
}

/// A flat slab over each rectangle `[width, depth]`, all cornered at the origin.
fn slabs(sizes: &[[f32; 2]]) -> Arc<Mesh> {
    let mut mesh = Mesh::default();
    for &[x, y] in sizes {
        let first = mesh.vertices.len() as u32;
        let corners = [[0.0, 0.0], [x, 0.0], [x, y], [0.0, y]];
        mesh.vertices
            .extend(corners.map(|[x, y]| Vec3::new(x, y, 0.0)));
        mesh.faces
            .extend([[0, 1, 2], [0, 2, 3]].map(|face| face.map(|corner| first + corner)));
    }
    Arc::new(mesh)
}

fn standing(mesh: &Arc<Mesh>, placement: DAffine3) -> Footprint {
    let parts = [(mesh.clone(), placement)];
    run(move |task| Footprint::of(&parts, task))
}

/// Arranges a footprint of each of `meshes`, all stacked at the origin, and gives each as it
/// then stands.
fn arranged(
    meshes: &[Arc<Mesh>],
    plate: DVec2,
    settings: ArrangeSettings,
) -> (Vec<Moved>, Vec<Footprint>) {
    let items: Vec<Footprint> = (meshes.iter())
        .map(|mesh| standing(mesh, DAffine3::IDENTITY))
        .collect();
    let moved = run(move |task| arrange(&items, plate, &settings, task));
    assert_eq!(moved.len(), meshes.len());
    let after = (moved.iter())
        .map(|one| {
            let about = DVec3::from((one.about, 0.0));
            let turn = DAffine3::from_rotation_z(f64::from(one.quarter_turns) * FRAC_PI_2);
            let placement = DAffine3::from_translation(about + DVec3::from((one.shift, 0.0)))
                * turn
                * DAffine3::from_translation(-about);
            standing(&meshes[one.index], placement)
        })
        .collect();
    (moved, after)
}

/// Whether no two share a cell or come nearer than a cell less than the gap, which rounding to
/// cells may take.
fn clear(footprints: &[Footprint]) -> bool {
    let settings = ArrangeSettings {
        gap_mm: 2.0,
        ..ArrangeSettings::default()
    };
    // A plate far larger than any test uses: only the footprints are in question.
    all_clear(footprints, DVec2::splat(1000.0), &settings)
}

fn inside(footprint: &Footprint, plate: DVec2) -> bool {
    let high = footprint.corner_mm + footprint.size_mm();
    footprint.corner_mm.min_element() >= -1e-6 && high.cmple(plate + 1e-6).all()
}

#[test]
fn arranged_models_never_overlap_and_stay_on_the_plate() {
    let ells = vec![slabs(&[[18.0, 6.0], [6.0, 18.0]]); 12];
    let plate = DVec2::splat(100.0);

    let (moved, after) = arranged(&ells, plate, ArrangeSettings::default());

    assert!(moved.iter().all(|one| !one.beside));
    assert!(clear(&after));
    assert!(after.iter().all(|one| inside(one, plate)));
}

#[test]
fn the_ones_too_many_stand_beside_the_plate() {
    let boxes = vec![slabs(&[[40.0, 40.0]]); 5];
    let plate = DVec2::new(100.0, 50.0);

    let (moved, after) = arranged(&boxes, plate, ArrangeSettings::default());

    assert_eq!(moved.iter().filter(|one| one.beside).count(), 3);
    assert!(clear(&after));
    for (one, footprint) in moved.iter().zip(&after) {
        if one.beside {
            assert!(footprint.corner_mm.x >= plate.x);
        } else {
            assert!(inside(footprint, plate));
        }
    }
}

#[test]
fn a_block_that_fits_only_on_end_is_turned_a_quarter_where_turns_are_allowed() {
    // 60 by 40 mm first; a 60 by 30 mm block beside it fits the 100 by 60 mm plate only
    // turned to 30 by 60.
    let blocks = [slabs(&[[60.0, 40.0]]), slabs(&[[60.0, 30.0]])];
    let plate = DVec2::new(100.0, 60.0);
    let turning = ArrangeSettings {
        gap_mm: 0.0,
        edge_mm: 0.0,
        turns: true,
    };

    let (moved, after) = arranged(&blocks, plate, turning);
    assert_eq!(moved[1].quarter_turns, 1);
    assert!(moved.iter().all(|one| !one.beside));
    assert!(after.iter().all(|one| inside(one, plate + 1.0)));

    let still = ArrangeSettings {
        turns: false,
        ..turning
    };
    let (moved, _) = arranged(&blocks, plate, still);
    assert!(moved[1].beside);
    assert!(moved.iter().all(|one| one.quarter_turns == 0));
}

#[test]
fn eighteen_like_models_fill_a_plate_in_rows() {
    // 30 by 34.4 mm with 3 mm between and a 2 mm edge: six across 224 mm, three deep in 126.
    let boxes = vec![slabs(&[[30.0, 34.4]]); 18];

    let (moved, _) = arranged(&boxes, DVec2::new(223.8, 126.4), ArrangeSettings::default());

    assert!(moved.iter().all(|one| !one.beside));
}

#[test]
fn a_plate_holds_its_models_as_they_stand_only_when_none_meets_or_leaves_it() {
    let block = slabs(&[[30.0, 30.0]]);
    let at = |x| standing(&block, DAffine3::from_translation(DVec3::new(x, 0.0, 0.0)));
    let fits = |second| {
        let two = [at(0.0), at(second)];
        all_clear(&two, DVec2::new(80.0, 40.0), &ArrangeSettings::default())
    };
    assert!(fits(40.0));
    assert!(!fits(31.0), "1 mm apart is inside the 3 mm gap");
    assert!(!fits(60.0), "the second runs past the 80 mm plate");
}

#[test]
fn filling_leaves_what_stands_and_keeps_the_gap_to_it() {
    // The piece that stands is flush with the corner, nearer the edge than copies are laid.
    let cube = slabs(&[[40.0, 40.0]]);
    let stands = standing(&cube, DAffine3::IDENTITY);
    let item = stands.clone();
    let settings = ArrangeSettings {
        gap_mm: 5.0,
        ..ArrangeSettings::default()
    };
    let plate = DVec2::splat(100.0);
    let taken = [stands.clone()];

    let copies = run(move |task| fill(&taken, &item, plate, &settings, 500, task));

    assert_eq!(copies.len(), 3);
    let mut corners = vec![stands.corner_mm];
    corners.extend(copies.iter().map(|copy| stands.corner_mm + copy.shift));
    for (index, &a) in corners.iter().enumerate() {
        assert!(
            a.cmpge(DVec2::ZERO).all() && (a + 40.0).cmple(plate).all(),
            "{a}"
        );
        for &b in &corners[index + 1..] {
            let apart = (b - a).abs() - 40.0;
            assert!(apart.x.max(apart.y) >= 5.0, "{a} {b}");
        }
    }
}
