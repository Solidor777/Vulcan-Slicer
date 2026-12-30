// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the surfaces of overhangs.

use std::sync::Arc;

use glam::{DAffine3, DVec3};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use crate::find::{Ask, Solid, Where, find};
use crate::fixtures::block;

#[test]
fn a_sheet_is_the_surface_seen_from_below() {
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "find", |context| {
        let meshes = [
            Arc::new(block([0.0, 0.0, 0.0], [5.0, 10.0, 8.0])),
            Arc::new(block([0.0, 0.0, 8.0], [20.0, 10.0, 10.0])),
        ];
        let solids = meshes.each_ref().map(|mesh| Solid {
            mesh,
            to_plate: DAffine3::IDENTITY,
            skin: None,
            paint: None,
            size: DVec3::ONE,
        });
        let ask = Ask {
            place: Where::Overhangs {
                from_deg: 45.0,
                to_deg: 90.0,
            },
            spacing_mm: 4.0,
            inset_mm: 0.175,
            height_mm: [0.0, f32::INFINITY],
            area_mm2: [0.0, f32::INFINITY],
            sheets: true,
        };
        find(&solids, 0.05, &[ask], context)
    });
    let TaskEnd::Done(Ok(finds)) = task.wait() else {
        panic!("the search was neither cancelled nor broken");
    };

    let [sheet] = &finds.sheets[0][..] else {
        panic!("one sheet, not {:?}", finds.sheets[0]);
    };
    assert!(
        (sheet.area_mm2() - 150.0).abs() <= 7.5,
        "{}",
        sheet.area_mm2()
    );
    assert!(sheet.cells().all(|cell| (cell.z - 8.0).abs() <= 0.05));
}

#[test]
fn a_level_underside_in_the_air_is_a_sheet() {
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "find", |context| {
        let mesh = Arc::new(block([0.0, 0.0, 5.0], [20.0, 10.0, 8.0]));
        let solid = Solid {
            mesh: &mesh,
            to_plate: DAffine3::IDENTITY,
            skin: None,
            paint: None,
            size: DVec3::ONE,
        };
        let ask = |place| Ask {
            place,
            spacing_mm: 4.0,
            inset_mm: 0.175,
            height_mm: [0.0, f32::INFINITY],
            area_mm2: [0.0, f32::INFINITY],
            sheets: true,
        };
        let overhangs = Where::Overhangs {
            from_deg: 45.0,
            to_deg: 90.0,
        };
        find(
            &[solid],
            0.05,
            &[ask(Where::Islands), ask(overhangs)],
            context,
        )
    });
    let TaskEnd::Done(Ok(finds)) = task.wait() else {
        panic!("the search was neither cancelled nor broken");
    };

    let [sheet] = &finds.sheets[0][..] else {
        panic!("one sheet, not {:?}", finds.sheets[0]);
    };
    assert!(
        (sheet.area_mm2() - 200.0).abs() <= 10.0,
        "{}",
        sheet.area_mm2()
    );
    assert!(sheet.cells().all(|cell| (cell.z - 5.0).abs() <= 0.05));
    assert!(finds.sheets[1].is_empty(), "{:?}", finds.sheets[1]);
}
