// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for finding spots.

use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::paint::{FoundMark, Painted};
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;

/// The spots of `asks` on `mesh` where it stands, read in layers of 0.05 mm.
fn finds(mesh: Mesh, asks: Vec<Ask>) -> Finds {
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let mesh = Arc::new(mesh);
    let task = pool.submit(Queue::Background, "find", move |context| {
        let solid = Solid {
            mesh: &mesh,
            to_plate: DAffine3::IDENTITY,
            skin: None,
            paint: None,
            size: DVec3::ONE,
        };
        find(&[solid], 0.05, &asks, context)
    });
    let TaskEnd::Done(Ok(finds)) = task.wait() else {
        panic!("the search was neither cancelled nor broken");
    };
    finds
}

fn ask(place: Where) -> Ask {
    Ask {
        place,
        spacing_mm: 4.0,
        inset_mm: 0.2,
        height_mm: [0.0, f32::INFINITY],
        area_mm2: [0.0, f32::INFINITY],
        sheets: false,
    }
}

fn overhangs(from_deg: f32, to_deg: f32) -> Where {
    Where::Overhangs { from_deg, to_deg }
}

/// Adds the solid between two rings of the same number of corners, each counter-clockwise seen
/// from the side of the second one.
fn add_prism(mesh: &mut Mesh, first: &[[f32; 3]], second: &[[f32; 3]]) {
    let base = mesh.vertices.len() as u32;
    let sides = first.len() as u32;
    mesh.vertices
        .extend(first.iter().chain(second).map(|&corner| Vec3::from(corner)));
    for at in 0..sides {
        let next = (at + 1) % sides;
        mesh.faces
            .push([base + at, base + next, base + sides + next]);
        mesh.faces
            .push([base + at, base + sides + next, base + sides + at]);
    }
    for at in 1..sides - 1 {
        mesh.faces.push([base, base + at + 1, base + at]);
        mesh.faces
            .push([base + sides, base + sides + at, base + sides + at + 1]);
    }
}

fn add_box(mesh: &mut Mesh, [x0, y0, z0]: [f32; 3], [x1, y1, z1]: [f32; 3]) {
    let ring = |z| [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]];
    add_prism(mesh, &ring(z0), &ring(z1));
}

/// Adds a pin of 2 x 2 mm that comes to a point at `tip`, 2.5 mm under its top.
fn add_pin(mesh: &mut Mesh, tip: Vec3) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.push(tip);
    let ring = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
    mesh.vertices
        .extend(ring.map(|[x, y]| tip + Vec3::new(x, y, 2.5)));
    let faces = [
        [0, 2, 1],
        [0, 3, 2],
        [0, 4, 3],
        [0, 1, 4],
        [1, 2, 3],
        [1, 3, 4],
    ];
    mesh.faces
        .extend(faces.map(|face| face.map(|corner| base + corner)));
}

/// A table of 40 x 40 x 3 mm, its underside 10 mm up, on one leg, with a pin hanging 2 mm under
/// the corner at the origin to a point.
fn table() -> Mesh {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 10.0], [40.0, 40.0, 13.0]);
    add_box(&mut mesh, [17.0, 17.0, 0.0], [23.0, 23.0, 10.5]);
    add_pin(&mut mesh, Vec3::new(1.0, 1.0, 8.0));
    mesh
}

/// The spots on the table's underside.
fn underside(spots: &[Candidate]) -> Vec<Vec3> {
    spots
        .iter()
        .map(|spot| spot.at)
        .filter(|at| (at.z - 10.0).abs() < 0.01)
        .collect()
}

#[test]
fn each_kind_finds_its_own_spots() {
    let edges = Where::Edges {
        overhangs: true,
        islands: false,
        from_deg: 45.0,
        to_deg: 90.0,
    };
    let kinds = [Where::Lowest, Where::Islands, overhangs(45.0, 90.0), edges];
    let found = finds(table(), kinds.map(ask).to_vec());
    let [lowest, islands, faces, rims] = &found.by_ask[..] else {
        panic!("one list for each ask");
    };

    assert_eq!(lowest.len(), 1);
    assert_eq!(lowest[0].at, Vec3::new(1.0, 1.0, 8.0));

    assert_eq!(found.islands.len(), 1);
    assert_eq!(islands.len(), 1);
    assert_eq!(islands[0].island, Some(0));
    assert!(islands[0].at.distance(Vec3::new(1.0, 1.0, 8.0)) < 0.2);
    assert!(found.islands[0].held_by(islands[0].at));

    let faces = underside(faces);
    assert!(faces.len() > 60, "{}", faces.len());
    for (index, at) in faces.iter().enumerate() {
        let nearest = faces
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, other)| at.distance(*other))
            .fold(f32::INFINITY, f32::min);
        assert!(
            (2.9..4.5).contains(&nearest),
            "{at} is {nearest} mm from the next"
        );
    }

    assert!(!underside(rims).is_empty());
    for spot in rims {
        let in_from_outline = [spot.at.x, 40.0 - spot.at.x, spot.at.y, 40.0 - spot.at.y]
            .into_iter()
            .fold(f32::INFINITY, f32::min);
        assert!(in_from_outline < 1.0, "{}", spot.at);
    }
}

#[test]
fn an_angle_range_leaves_out_what_is_flatter() {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 0.0], [5.0, 20.0, 20.0]);
    // A wedge whose underside leans 50 degrees from the vertical, and a level ledge beside it.
    let lean = 50.0f32.to_radians().tan();
    let section = |y| {
        [
            [4.5, y, 10.0 - 0.5 / lean],
            [11.0, y, 10.0 + 6.0 / lean],
            [4.5, y, 10.0 + 6.0 / lean],
        ]
    };
    add_prism(&mut mesh, &section(8.0), &section(0.0));
    add_box(&mut mesh, [4.5, 12.0, 10.0], [9.0, 20.0, 12.0]);

    let found = finds(mesh, vec![ask(overhangs(45.0, 60.0))]);
    let spots = &found.by_ask[0];
    assert!(!spots.is_empty());
    for spot in spots {
        assert!(spot.at.y < 8.1, "{}", spot.at);
    }
}

#[test]
fn limits_on_height_and_area_hold() {
    let limited = |place, height_mm, area_mm2| Ask {
        height_mm,
        area_mm2,
        ..ask(place)
    };
    let any = [0.0, f32::INFINITY];
    let level = overhangs(45.0, 90.0);
    let asks = vec![
        limited(level, [0.0, 5.0], any),
        limited(level, [9.5, 10.5], any),
        limited(level, any, [0.0, 100.0]),
        limited(level, any, [100.0, f32::INFINITY]),
        limited(Where::Islands, any, [1.0, f32::INFINITY]),
        limited(Where::Lowest, [9.0, f32::INFINITY], any),
    ];
    let found = finds(table(), asks);
    let [low, high, small, large, islands, lowest] = &found.by_ask[..] else {
        panic!("one list for each ask");
    };
    assert!(low.is_empty());
    assert!(!underside(high).is_empty());
    assert!(underside(small).is_empty());
    assert!(!underside(large).is_empty());
    assert!(islands.is_empty());
    assert!(lowest.is_empty());
}

#[test]
fn a_flat_bottom_between_two_layers_is_found() {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 5.32], [10.0, 10.0, 15.32]);
    let found = finds(mesh, vec![ask(Where::Islands)]);
    assert_eq!(found.islands.len(), 1);
    assert!(found.by_ask[0].len() > 4, "{:?}", found.by_ask[0]);
}

#[test]
fn a_low_point_inside_another_part_asks_for_nothing() {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 6.0], [10.0, 10.0, 18.0]);
    let (inside, open) = (Vec3::new(5.0, 5.0, 12.0), Vec3::new(20.0, 5.0, 12.0));
    add_pin(&mut mesh, inside);
    add_pin(&mut mesh, open);
    let found = finds(mesh, vec![ask(Where::Lowest)]);
    let spots: Vec<Vec3> = found.by_ask[0].iter().map(|spot| spot.at).collect();
    assert_eq!(spots, [open]);
}

#[test]
fn the_area_of_an_overhang_is_that_of_its_whole_face() {
    let mut mesh = Mesh::default();
    add_box(&mut mesh, [0.0, 0.0, 0.0], [5.0, 40.0, 20.0]);
    // A wedge whose underside, 40 mm wide, leans 45 degrees from the vertical.
    let section = |y| [[4.5, y, 9.5], [10.0, y, 15.0], [4.5, y, 15.0]];
    add_prism(&mut mesh, &section(40.0), &section(0.0));
    let limited = |least_mm2| Ask {
        area_mm2: [least_mm2, f32::INFINITY],
        ..ask(overhangs(30.0, 90.0))
    };
    let found = finds(mesh, vec![limited(5.0), limited(1000.0)]);
    let [some, none] = &found.by_ask[..] else {
        panic!("one list for each ask");
    };
    assert!(!some.is_empty());
    assert!(some.iter().all(|spot| spot.area_mm2 > 150.0), "{some:?}");
    assert!(none.is_empty(), "{none:?}");
}

#[test]
fn a_painted_island_is_supported() {
    // The paint covers the point of the table's pin and nothing else.
    let paint = Painted {
        marks: vec![FoundMark::Balls {
            balls: vec![(Vec3::new(1.0, 1.0, 8.0), Vec3::NEG_Z)],
            radius_mm: 0.8,
            erase: false,
        }],
    };
    let mesh = Arc::new(table());
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "find", move |context| {
        let solid = Solid {
            mesh: &mesh,
            to_plate: DAffine3::IDENTITY,
            skin: None,
            paint: Some(&paint),
            size: DVec3::ONE,
        };
        find(&[solid], 0.05, &[ask(Where::Painted)], context)
    });
    let TaskEnd::Done(Ok(finds)) = task.wait() else {
        panic!("the search was neither cancelled nor broken");
    };
    let [spot] = &finds.by_ask[0][..] else {
        panic!("one spot: {:?}", finds.by_ask[0]);
    };
    assert_eq!(spot.island, Some(0));
    assert!(
        spot.at.distance(Vec3::new(1.0, 1.0, 8.0)) < 0.2,
        "{}",
        spot.at
    );
}
