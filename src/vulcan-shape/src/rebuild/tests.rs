// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for drawing a surface anew.

use glam::{DVec3, Vec3};
use vulcan_geom::repair::open_edges;

use super::*;
use crate::solid::tests::{cuboid, run};

fn block(min: Vec3, max: Vec3) -> Mesh {
    let half = (max - min) / 2.0;
    cuboid(
        (min + max) / 2.0,
        [Vec3::X * half.x, Vec3::Y * half.y, Vec3::Z * half.z],
    )
}

/// The volume the pieces enclose, mm³, and how many edges of them are open.
fn measured(pieces: &[Piece], task: &TaskContext) -> (f64, usize) {
    let mut volume = 0.0;
    let mut open = 0;
    for Piece { mesh, .. } in pieces {
        for face in 0..mesh.faces.len() {
            let [a, b, c] = mesh.corners(face).map(|corner| corner.as_dvec3());
            volume += a.dot(b.cross(c)) / 6.0;
        }
        open += open_edges(mesh, task).expect("not cancelled").len();
    }
    (volume, open)
}

#[test]
fn a_hollow_box_with_crossing_shells_is_closed_and_still_hollow() {
    let mut hollow = block(Vec3::splat(2.0), Vec3::splat(8.0));
    for face in &mut hollow.faces {
        face.swap(1, 2);
    }
    let mut mesh = block(Vec3::ZERO, Vec3::splat(10.0));
    for other in [
        hollow,
        block(Vec3::new(9.0, 4.0, -4.0), Vec3::new(16.0, 14.0, 5.0)),
    ] {
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend(other.vertices);
        mesh.faces.extend(
            other
                .faces
                .iter()
                .map(|face| face.map(|corner| corner + base)),
        );
    }

    // The box less its hollow, and the other box less what the two share.
    let expected = (1000.0 - 216.0) + 630.0 - 30.0;
    for fineness_mm in [0.2, 0.5] {
        let mesh = mesh.clone();
        let (kinds, shells, volume, open, off_mm) = run(move |task| {
            let rebuilt = rebuild(&[&mesh], DVec3::ONE, fineness_mm, task).expect("closed");
            let kinds: Vec<PieceKind> = rebuilt.pieces.iter().map(|piece| piece.kind).collect();
            let shells: Vec<usize> = rebuilt
                .pieces
                .iter()
                .map(|piece| {
                    let shells = Shells::of(&piece.mesh, task).expect("not cancelled");
                    shells.closed.len()
                })
                .collect();
            let (volume, open) = measured(&rebuilt.pieces, task);
            (kinds, shells, volume, open, rebuilt.off_mm)
        });

        assert_eq!(open, 0);
        assert_eq!(kinds, [PieceKind::Part, PieceKind::Cavity]);
        assert_eq!(shells, [1, 1], "{fineness_mm}");
        assert!(
            (volume - expected).abs() < 0.05 * expected,
            "{fineness_mm}: {volume}"
        );
        // The drawn surface rounds a sharp corner by about two cells.
        assert!(off_mm <= 2.5 * fineness_mm, "{fineness_mm}: {off_mm}");
    }
}

#[test]
fn a_box_without_its_lid_is_closed() {
    let mut mesh = block(Vec3::ZERO, Vec3::splat(10.0));
    mesh.faces.drain(2..4);

    for fineness_mm in [0.2, 0.5] {
        let mesh = mesh.clone();
        let (volume, open) = run(move |task| {
            let rebuilt = rebuild(&[&mesh], DVec3::ONE, fineness_mm, task).expect("told inside");
            measured(&rebuilt.pieces, task)
        });

        assert_eq!(open, 0);
        assert!((volume - 1000.0).abs() < 50.0, "{fineness_mm}: {volume}");
    }
}

#[test]
fn a_box_inside_out_comes_back_as_the_box() {
    let mut mesh = block(Vec3::ZERO, Vec3::splat(10.0));
    for face in &mut mesh.faces {
        face.swap(1, 2);
    }

    let (kinds, volume, off_mm) = run(move |task| {
        let rebuilt = rebuild(&[&mesh], DVec3::ONE, 0.2, task).expect("closed");
        let kinds: Vec<PieceKind> = rebuilt.pieces.iter().map(|piece| piece.kind).collect();
        (kinds, measured(&rebuilt.pieces, task).0, rebuilt.off_mm)
    });

    assert_eq!(kinds, [PieceKind::Part]);
    assert!((volume - 1000.0).abs() < 50.0, "{volume}");
    assert!(off_mm <= 0.5, "{off_mm}");
}
