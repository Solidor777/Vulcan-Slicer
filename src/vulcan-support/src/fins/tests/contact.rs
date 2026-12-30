// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for the wall of a fin and how it holds the model.

use glam::DVec3;
use vulcan_geom::outlines::{CutPlan, Outlines, PlateSpot, SolidToCut};

use super::*;
use crate::fins::contact::{along, left_of, position_along};
use crate::fixtures::{assert_closed_shells, sphere};
use crate::groups::{Group, Shape};
use crate::set::{Base, Maker, Raft};

/// The height between two cuts, millimetres.
const CUT_MM: f32 = 0.02;

/// How far up the cuts go, millimetres.
const CUT_TO_MM: f32 = 24.0;

/// A model and the line under it that a fin is drawn along.
#[derive(Debug, Clone, Copy)]
enum Under {
    Block,
    Ramp,
    Ball,
}

const UNDER: [Under; 3] = [Under::Block, Under::Ramp, Under::Ball];

impl Under {
    fn mesh(self) -> Mesh {
        match self {
            Under::Block => block([-15.0, -5.0, 8.0], [15.0, 5.0, 10.0]),
            Under::Ramp => tilted(),
            Under::Ball => sphere(Vec3::new(0.0, 0.0, 20.0), 10.0),
        }
    }

    /// Points on the underside, 0.5 mm apart.
    fn line(self) -> Vec<Vec3> {
        let (from, long): (f32, f32) = match self {
            Under::Block => (-10.0, 20.0),
            Under::Ramp => (2.0, 20.0),
            Under::Ball => (-7.0, 14.0),
        };
        (0..=(long * 2.0) as u32)
            .map(|step| {
                let x = from + step as f32 * 0.5;
                match self {
                    Under::Block => Vec3::new(x, 0.0, 8.0),
                    Under::Ramp => Vec3::new(x, 10.0, 5.0 + x * 30.0f32.to_radians().tan()),
                    Under::Ball => Vec3::new(x, 0.0, 20.0 - (100.0 - x * x).sqrt()),
                }
            })
            .collect()
    }
}

fn group(tines: bool) -> Group {
    Group {
        size: SupportType { tines, ..medium() },
        shape: Shape::Fin,
        lean_deg: 45.0,
        spacing_mm: 5.0,
    }
}

fn base(raft: Raft) -> Base {
    Base {
        lift_mm: 5.0,
        raft,
        braces: crate::set::Braces::None,
        on_model: true,
    }
}

/// The fin along `line`, with the foot its height asks for.
fn drawn(line: &[Vec3], group: &Group, placed: &Placed<'_>) -> Fin {
    let spot = Spot {
        at: DVec3::ZERO,
        facing: -DVec3::Z,
        origin: 0,
    };
    let maker = Maker::Hand { pass: 0, edit: 1 };
    let fin = build(
        line,
        [spot, spot],
        maker,
        (0, group),
        SHORTEST_DRAWN_MM,
        &Busy::default(),
        placed,
    );
    let mut fin = fin.unwrap_or_else(|| {
        let found = stretches(
            line,
            &group.size,
            SHORTEST_DRAWN_MM,
            &Busy::default(),
            placed,
        );
        let stations: Vec<usize> = found
            .iter()
            .map(|stretch| {
                let made = crate::fins::contact::stations(&stretch.points, &group.size, placed);
                made.iter().flatten().count()
            })
            .collect();
        panic!(
            "no fin from {} tines {}: stretches {:?} stations {stations:?} hit {:?}",
            line[0],
            group.size.tines,
            found.iter().map(|s| s.points.len()).collect::<Vec<_>>(),
            placed.raycast(line[line.len() / 2].with_z(0.0), Vec3::Z),
        )
    });
    settle_feet(std::slice::from_mut(&mut fin), std::slice::from_ref(group));
    fin
}

/// The cuts through one solid.
fn plan(mesh: Mesh, task: &TaskContext) -> CutPlan {
    let heights: Vec<f32> = (0..(CUT_TO_MM / CUT_MM) as u32)
        .map(|cut| (cut as f32 + 0.5) * CUT_MM)
        .collect();
    let solid = SolidToCut {
        mesh: Arc::new(mesh),
        shape: DAffine3::IDENTITY,
        places: vec![PlateSpot {
            turn: 0.0,
            shift: glam::DVec2::ZERO,
        }],
        skin: None,
    };
    CutPlan::new(vec![solid], &heights, task).expect("not cancelled")
}

/// Whether the rings wind round `at`, so that the cut is solid there.
fn solid_at(outlines: &Outlines, at: Vec2) -> bool {
    let mut winding = 0;
    let mut start = 0;
    for &end in &outlines.ring_ends {
        let ring = &outlines.points[start..end as usize];
        start = end as usize;
        for (index, &from) in ring.iter().enumerate() {
            let to = ring[(index + 1) % ring.len()];
            if (from.y <= at.y) != (to.y <= at.y) {
                let x = from.x + (to.x - from.x) * (at.y - from.y) / (to.y - from.y);
                if x > at.x {
                    winding += if to.y > from.y { 1 } else { -1 };
                }
            }
        }
    }
    winding > 0
}

/// The cuts between `low` and `high` through `at`, each as its height and whether it is solid
/// there, from the lowest up. A cut within rounding of `but` is left out.
fn column(plan: &CutPlan, at: Vec2, [low, high]: [f32; 2], but: f32) -> Vec<(f32, bool)> {
    let first = (low / CUT_MM).ceil() as usize;
    let last = (high / CUT_MM - 0.5).floor() as usize;
    (first..=last)
        .map(|cut| (cut, (cut as f32 + 0.5) * CUT_MM))
        .filter(|&(_, height)| (height - but).abs() > 0.002)
        .map(|(cut, height)| (height, solid_at(&plan.outlines(cut), at)))
        .collect()
}

/// The height of the underside of the model over `at`.
fn underside(placed: &Placed<'_>, at: Vec2) -> f32 {
    let hit = placed.raycast(at.extend(0.0), Vec3::Z);
    hit.expect("the model is over the fin").point.z
}

/// The place `far` mm along the edge of `piece`, seen from above, and the way to its left.
fn on_piece(piece: &Piece, far: f32) -> (Vec2, Vec2) {
    let tops: Vec<Vec3> = piece.stations.iter().map(|station| station.top).collect();
    let at = along(&tops);
    let index = at
        .partition_point(|&gone| gone <= far)
        .clamp(1, at.len() - 1)
        - 1;
    let share = (far - at[index]) / (at[index + 1] - at[index]);
    let here = tops[index].lerp(tops[index + 1], share);
    (here.truncate(), left_of(&tops, index))
}

/// What `check` finds of the fin under each of the three models.
fn under_each(tines: bool, check: fn(&Fin, &CutPlan, &CutPlan, &Placed<'_>)) {
    on_worker(move |task| {
        for under in UNDER {
            let meshes = [Arc::new(under.mesh())];
            let model = model(&meshes, task);
            let clearances = Clearances::default();
            let placed = Placed::new(&model, &clearances);
            let group = group(tines);
            let fin = drawn(&under.line(), &group, &placed);
            let walls = plan(shells(&fin, &group, &base(Raft::None)), task);
            check(&fin, &walls, &plan(under.mesh(), task), &placed);
        }
    });
}

#[test]
fn without_tines_the_edge_is_one_piece_with_the_model() {
    under_each(false, |fin, walls, model, placed| {
        for piece in &fin.pieces {
            let tops: Vec<Vec3> = piece.stations.iter().map(|station| station.top).collect();
            let long = along(&tops)[tops.len() - 1];
            for place in 0..40 {
                let (middle, left) = on_piece(piece, (place as f32 + 0.5) / 40.0 * long);
                for across in [-0.12, 0.0, 0.12] {
                    let at = middle + left * across;
                    let surface = underside(placed, at);
                    let range = [surface - 0.05, surface + 0.05];
                    for (height, solid) in column(walls, at, range, surface) {
                        assert!(solid, "the wall ends under {at} at {height} of {surface}");
                    }
                    for (height, solid) in column(model, at, range, surface) {
                        assert_eq!(solid, height > surface, "{at} at {height} of {surface}");
                    }
                }
            }
        }
    });
}

#[test]
fn with_tines_the_gap_is_free_and_each_tine_joins_both() {
    under_each(true, |fin, walls, model, placed| {
        for piece in &fin.pieces {
            let tops: Vec<Vec3> = piece.stations.iter().map(|station| station.top).collect();
            let at: Vec<f32> = piece
                .tines
                .iter()
                .map(|tine| position_along(&tops, tine.truncate()))
                .collect();
            for pair in at.windows(2) {
                let (middle, _) = on_piece(piece, (pair[0] + pair[1]) / 2.0);
                let surface = underside(placed, middle);
                let wall = column(walls, middle, [surface - 1.0, surface + 0.1], surface)
                    .into_iter()
                    .filter_map(|(height, solid)| solid.then_some(height))
                    .fold(f32::MIN, f32::max);
                let free = surface - wall;
                assert!((free - 0.6).abs() <= 0.05, "{free} free at {middle}");
            }
            // From the wall through the gap into the model, without a break.
            for tine in &piece.tines {
                let range = [tine.z - 0.7, tine.z + 0.05];
                for (height, solid) in column(walls, tine.truncate(), range, tine.z) {
                    assert!(solid, "the tine at {tine} is broken at {height}");
                }
                let above = [tine.z, tine.z + 0.05];
                for (height, solid) in column(model, tine.truncate(), above, tine.z) {
                    assert!(solid, "no model over the tine at {tine} at {height}");
                }
            }
        }
    });
    let count = on_worker(|task| {
        let meshes = [Arc::new(Under::Block.mesh())];
        let model = model(&meshes, task);
        let clearances = Clearances::default();
        let placed = Placed::new(&model, &clearances);
        let fin = drawn(&Under::Block.line(), &group(true), &placed);
        fin.pieces
            .iter()
            .map(|piece| piece.tines.len())
            .sum::<usize>()
    });
    assert_eq!(count, 6);
}

#[test]
fn every_shell_is_closed_and_faces_outwards() {
    on_worker(|task| {
        for under in UNDER {
            let meshes = [Arc::new(under.mesh())];
            let model = model(&meshes, task);
            let clearances = Clearances::default();
            let placed = Placed::new(&model, &clearances);
            for tines in [false, true] {
                let group = group(tines);
                let fin = drawn(&under.line(), &group, &placed);
                for raft in [Raft::Plate { thickness_mm: 1.0 }, Raft::None] {
                    assert_closed_shells(&shells(&fin, &group, &base(raft)));
                }
            }
        }
    });
}

#[test]
fn feet_grow_with_height_and_leave_the_channel() {
    let (alone, pair) = on_worker(|task| {
        let meshes = [Arc::new(block([-15.0, -5.0, 45.0], [15.0, 5.0, 47.0]))];
        let model = model(&meshes, task);
        let clearances = Clearances::default();
        let placed = Placed::new(&model, &clearances);
        let group = group(false);
        let fin = |y| {
            let line = [Vec3::new(-10.0, y, 45.0), Vec3::new(10.0, y, 45.0)];
            drawn(&line, &group, &placed)
        };
        let mut pair = [fin(-2.0), fin(2.0)];
        settle_feet(&mut pair, std::slice::from_ref(&group));
        (fin(0.0), pair)
    });
    let widths = |fin: &Fin| -> Vec<f32> {
        footprint(fin)
            .iter()
            .map(|wall| 2.0 * wall.half_mm)
            .collect()
    };
    assert!(widths(&alone).iter().all(|wide| (wide - 3.0).abs() < 1e-4));
    for fin in &pair {
        assert!(widths(fin).iter().all(|wide| (wide - 2.0).abs() < 1e-4));
    }
}

#[test]
fn a_fin_across_a_steep_slope_has_tines() {
    on_worker(|task| {
        // A plate whose underside rises at 45 degrees along x, from 5 mm up.
        let mut ramp = block([0.0, 0.0, 0.0], [30.0, 20.0, 2.0]);
        let (sin, cos) = 45.0f32.to_radians().sin_cos();
        for corner in &mut ramp.vertices {
            *corner = Vec3::new(
                corner.x * cos - corner.z * sin,
                corner.y,
                corner.x * sin + corner.z * cos + 5.0,
            );
        }
        let meshes = [Arc::new(ramp)];
        let model = model(&meshes, task);
        let clearances = Clearances::default();
        let placed = Placed::new(&model, &clearances);
        let group = group(true);
        // The line is level: it runs across the slope.
        let line: Vec<Vec3> = (0..=32)
            .map(|step| Vec3::new(10.0, 2.0 + step as f32 * 0.5, 15.0))
            .collect();
        let fin = drawn(&line, &group, &placed);
        let [piece] = &fin.pieces[..] else {
            panic!("one piece, not {}", fin.pieces.len());
        };
        let ends = [piece.stations.first(), piece.stations.last()]
            .map(|station| station.expect("a piece has stations").top.y);
        assert_eq!(ends, [2.0, 18.0]);
        // The tines at the ends are set in by their radius at the bottom, so that they stay
        // within the wall.
        let along: Vec<f32> = piece.tines.iter().map(|tine| tine.y).collect();
        assert_eq!(along.len(), 5, "{along:?}");
        for (tine, wanted) in piece.tines.iter().zip([2.36, 6.0, 10.0, 14.0, 17.64]) {
            assert!((tine.y - wanted).abs() < 0.01, "{tine} for {wanted}");
            assert!(
                (tine.z - 15.0).abs() < 0.01,
                "{tine} is not on the underside"
            );
        }
    });
}

#[test]
fn a_tall_fin_keeps_its_foot_off_a_face_beside_it() {
    on_worker(|task| {
        // An upright face beside the line, under an overhang 45 mm up.
        for (face, stands) in [(1.2, false), (2.2, true)] {
            let mut mesh = block([-15.0, -5.0, 45.0], [15.0, 5.0, 47.0]);
            crate::mesher::append(&mut mesh, &block([-15.0, face, 0.0], [15.0, 6.0, 40.0]));
            let meshes = [Arc::new(mesh)];
            let model = model(&meshes, task);
            let clearances = Clearances::default();
            let placed = Placed::new(&model, &clearances);
            let group = group(false);
            let line = [Vec3::new(-10.0, 0.0, 45.0), Vec3::new(10.0, 0.0, 45.0)];
            let found = stretches(
                &line,
                &group.size,
                SHORTEST_DRAWN_MM,
                &Busy::default(),
                &placed,
            );
            assert_eq!(!found.is_empty(), stands, "a face {face} mm from the line");
            if stands {
                let fin = drawn(&line, &group, &placed);
                let walls = shells(&fin, &group, &base(Raft::Plate { thickness_mm: 1.0 }));
                let most = walls
                    .vertices
                    .iter()
                    .fold(0.0, |most: f32, at| most.max(at.y));
                assert!(face - most >= 0.6 - 1e-3, "{most} beside a face at {face}");
            }
        }
    });
}
