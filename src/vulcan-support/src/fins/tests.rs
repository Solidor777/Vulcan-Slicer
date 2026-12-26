// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for laying fins.

use std::f32::consts::TAU;
use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3, Vec3Swizzles};
use vulcan_geom::Mesh;
use vulcan_geom::surface::SurfaceTree;
use vulcan_task::{Pool, PoolConfig, Queue, TaskContext, TaskEnd};

use super::*;
use crate::find::{Ask, Solid, Where, find};
use crate::fixtures::block;
use crate::placed::{Clearances, ModelParts};

/// What `work` answers on a worker.
fn on_worker<T: Send + 'static>(work: impl FnOnce(&TaskContext) -> T + Send + 'static) -> T {
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let TaskEnd::Done(answer) = pool.submit(Queue::Background, "fins", work).wait() else {
        panic!("the work ends");
    };
    answer
}

fn medium() -> SupportType {
    SupportType {
        name: "Medium".to_owned(),
        tip_mm: 0.35,
        tip_depth_mm: 0.07,
        head_mm: 2.0,
        trunk_mm: 1.0,
        foot_mm: 6.0,
        foot_height_mm: 0.8,
        widest_trunk_mm: 3.0,
        most_tips: 8,
        distance_mm: 0.6,
        steepest_lean_deg: 45.0,
        small_pillars: true,
    }
}

/// The parts of `meshes` where they stand.
fn model(meshes: &[Arc<Mesh>], task: &TaskContext) -> ModelParts {
    let parts = meshes
        .iter()
        .map(|mesh| {
            let tree = Arc::new(SurfaceTree::new(mesh, task).expect("not cancelled"));
            (Arc::clone(mesh), tree, DAffine3::IDENTITY, true)
        })
        .collect();
    ModelParts {
        parts,
        frame: DAffine3::IDENTITY,
    }
}

/// A plate of 30 x 20 x 2 mm, its long side rising at 30 degrees from 5 mm up.
fn tilted() -> Mesh {
    let mut plate = block([0.0, 0.0, 0.0], [30.0, 20.0, 2.0]);
    let (sin, cos) = 30.0f32.to_radians().sin_cos();
    for corner in &mut plate.vertices {
        *corner = Vec3::new(
            corner.x * cos - corner.z * sin,
            corner.y,
            corner.x * sin + corner.z * cos + 5.0,
        );
    }
    plate
}

/// The sheets of the overhangs of `meshes`.
fn sheets(meshes: &[Arc<Mesh>], task: &TaskContext) -> Vec<Sheet> {
    let solids: Vec<Solid<'_>> = meshes
        .iter()
        .map(|mesh| Solid {
            mesh,
            to_plate: DAffine3::IDENTITY,
            skin: None,
            paint: None,
            size: DVec3::ONE,
        })
        .collect();
    let ask = Ask {
        place: Where::Overhangs {
            from_deg: 45.0,
            to_deg: 90.0,
        },
        spacing_mm: 5.0,
        inset_mm: 0.175,
        height_mm: [0.0, f32::INFINITY],
        area_mm2: [0.0, f32::INFINITY],
        sheets: true,
    };
    let mut finds = find(&solids, 0.05, &[ask], task).expect("not cancelled");
    finds.sheets.remove(0)
}

/// A flat sheet 8 mm up of the cells round the origin, `half` to each side, that `covers` takes.
fn flat(half: i32, covers: impl Fn(f32, f32) -> bool) -> Sheet {
    let across = -half..half;
    let heights_mm = across
        .clone()
        .flat_map(|row| across.clone().map(move |column| (row, column)))
        .map(|(row, column)| {
            if covers(column as f32 + 0.5, row as f32 + 0.5) {
                8.0
            } else {
                f32::INFINITY
            }
        })
        .collect();
    Sheet {
        first: [-half, -half],
        width: across.len(),
        heights_mm,
    }
}

#[test]
fn rows_run_downhill_and_one_goes_through_the_lowest_place() {
    let (sheets, lines) = on_worker(|task| {
        let sheets = sheets(&[Arc::new(tilted())], task);
        let lines = lay(&sheets, 5.0, task).expect("not cancelled");
        (sheets, lines)
    });
    let rows: Vec<&Line> = lines
        .iter()
        .filter(|line| kind(&sheets[line.sheet]) == Kind::Rows)
        .collect();

    let mut across = Vec::new();
    for line in &rows {
        let way = line.points[line.points.len() - 1] - line.points[0];
        assert!(
            way.y.abs() <= way.x.abs() * 5.0f32.to_radians().tan(),
            "{way}"
        );
        across.push(line.points[0].y);
    }
    across.sort_by(f32::total_cmp);
    assert!(across.len() >= 4, "{across:?}");
    assert!(
        across
            .windows(2)
            .all(|pair| (pair[1] - pair[0] - 5.0).abs() <= 0.5),
        "{across:?}"
    );
    let lowest = sheets
        .iter()
        .filter(|sheet| kind(sheet) == Kind::Rows)
        .flat_map(Sheet::cells)
        .min_by(|a, b| a.z.total_cmp(&b.z))
        .expect("a cell");
    // The low end of the plate is level, so any of its cells is the lowest place.
    let lows: Vec<Vec3> = sheets
        .iter()
        .filter(|sheet| kind(sheet) == Kind::Rows)
        .flat_map(Sheet::cells)
        .filter(|cell| cell.z <= lowest.z + 0.1)
        .collect();
    assert!(
        rows.iter()
            .flat_map(|line| &line.points)
            .any(|point| lows.iter().any(|low| point.xy().distance(low.xy()) <= 0.5)),
        "{lows:?}"
    );
}

#[test]
fn a_narrow_strip_gets_one_line_along_its_middle() {
    let strip = flat(15, |x, y| (0.0..6.0).contains(&x) && y.abs() < 15.0);
    let lines = on_worker(move |task| lay(&[strip], 5.0, task).expect("not cancelled"));

    let [line] = &lines[..] else {
        panic!("one line, not {}", lines.len());
    };
    assert!(line.points.iter().all(|point| (point.x - 3.0).abs() <= 0.6));
    let along = line.points[line.points.len() - 1].distance(line.points[0]);
    assert!(along >= 28.0, "{along}");
}

/// A level ring 2 mm thick, its underside 8 mm up, from `inner` to `outer` mm round the origin.
fn ring(inner: f32, outer: f32) -> Mesh {
    const SIDES: u32 = 96;
    let mut corners = Vec::new();
    for side in 0..SIDES {
        let (sin, cos) = (TAU * side as f32 / SIDES as f32).sin_cos();
        for (radius, z) in [(inner, 8.0), (outer, 8.0), (outer, 10.0), (inner, 10.0)] {
            corners.push(Vec3::new(radius * cos, radius * sin, z));
        }
    }
    let mut faces = Vec::new();
    for side in 0..SIDES {
        let next = (side + 1) % SIDES;
        for edge in 0..4 {
            let after = (edge + 1) % 4;
            let (a, b) = (4 * side + edge, 4 * side + after);
            let (c, d) = (4 * next + after, 4 * next + edge);
            faces.extend([[a, c, b], [a, d, c]]);
        }
    }
    Mesh::new(corners, faces)
}

#[test]
fn a_ring_is_never_closed() {
    let sheet = flat(16, |x, y| (10.0..=15.0).contains(&x.hypot(y)));
    let found = on_worker(move |task| {
        let lines = lay(&[sheet], 5.0, task).expect("not cancelled");
        let model = model(&[Arc::new(ring(10.0, 15.0))], task);
        let clearances = Clearances::default();
        let placed = Placed::new(&model, &clearances);
        let mut busy = Busy::default();
        let mut found = Vec::new();
        for line in lines {
            for stretch in stretches(&line.points, &medium(), 6.0, &busy, &placed) {
                busy.walls
                    .extend(stretch.points.windows(2).map(|pair| Wall {
                        from: pair[0].xy(),
                        to: pair[1].xy(),
                        half_mm: 0.5,
                    }));
                found.push(stretch);
            }
        }
        found
    });

    for stretch in &found {
        let long: f32 = stretch
            .points
            .windows(2)
            .map(|pair| pair[0].distance(pair[1]))
            .sum();
        assert!(long <= 30.01, "{long}");
    }
    // The ways round the ring that walls take, and the openings between them along its middle.
    let mut turns: Vec<f32> = found
        .iter()
        .flat_map(|stretch| &stretch.points)
        .map(|point| point.y.atan2(point.x).rem_euclid(TAU))
        .collect();
    turns.sort_by(f32::total_cmp);
    let seam = turns[0] + TAU - turns[turns.len() - 1];
    let openings = turns
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .chain([seam])
        .filter(|turn| turn * 12.5 >= 1.9)
        .count();
    assert!(openings >= 2, "{openings}");
    let walled: f32 = found
        .iter()
        .map(|stretch| stretch.points.len() as f32 * 0.5)
        .sum();
    assert!(walled >= 0.7 * TAU * 12.5, "{walled}");
}

#[test]
fn a_wall_opens_where_the_model_is_in_its_way() {
    let points = on_worker(|task| {
        let meshes = [
            Arc::new(tilted()),
            Arc::new(block([11.0, 8.0, 0.0], [15.0, 12.0, 13.5])),
        ];
        let lines = lay(&sheets(&meshes, task), 4.0, task).expect("not cancelled");
        let model = model(&meshes, task);
        let clearances = Clearances::default();
        let placed = Placed::new(&model, &clearances);
        lines
            .iter()
            .flat_map(|line| stretches(&line.points, &medium(), 2.0, &Busy::default(), &placed))
            .flat_map(|stretch| stretch.points)
            .collect::<Vec<_>>()
    });

    let past: Vec<f32> = points
        .iter()
        .filter(|point| (8.0..=12.0).contains(&point.y))
        .map(|point| point.x)
        .collect();
    assert!(past.iter().any(|&x| x < 11.0), "{past:?}");
    assert!(past.iter().any(|&x| x > 15.0), "{past:?}");
    assert!(
        past.iter().all(|&x| !(9.01..16.99).contains(&x)),
        "{past:?}"
    );
}
