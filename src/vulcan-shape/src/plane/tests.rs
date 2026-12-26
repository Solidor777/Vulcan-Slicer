// SPDX-License-Identifier: AGPL-3.0-only
//! Tests for cutting with a plane.

use glam::Vec3;
use vulcan_geom::repair::open_edges;

use super::*;
use crate::PieceKind;
use crate::infill::{InfillPattern, InfillSettings, infill};
use crate::solid::tests::run;

/// A cube from `min` to `max` along every axis, facing outwards, or inwards as a cavity does.
fn cube(min: f32, max: f32, inward: bool) -> Mesh {
    let corners = (0..8)
        .map(|i| {
            let of = |bit: u32| if i & bit == 0 { min } else { max };
            Vec3::new(of(1), of(2), of(4))
        })
        .collect();
    let mut faces = vec![
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    if inward {
        for face in &mut faces {
            face.swap(1, 2);
        }
    }
    Mesh::new(corners, faces)
}

/// A cube of 10 mm with a cavity of 6 mm in its middle.
fn hollow() -> [Mesh; 2] {
    [cube(0.0, 10.0, false), cube(2.0, 8.0, true)]
}

/// `meshes` as bodies of which none is a pattern.
fn walls<const N: usize>(meshes: [&Mesh; N]) -> [(&Mesh, bool); N] {
    meshes.map(|mesh| (mesh, false))
}

/// The volume the pieces of one side enclose, mm³, after checking that each is closed.
fn volume(pieces: &[Piece], task: &TaskContext) -> f64 {
    let mut volume = 0.0;
    for piece in pieces {
        let open = open_edges(&piece.mesh, task).expect("not cancelled");
        assert!(open.is_empty(), "{open:?}");
        for face in 0..piece.mesh.faces.len() {
            let [a, b, c] = piece.mesh.corners(face).map(|corner| corner.as_dvec3());
            volume += a.dot(b.cross(c)) / 6.0;
        }
    }
    volume
}

#[test]
fn two_halves_are_closed_and_add_up() {
    run(|task| {
        let [outer, inner] = hollow();
        let normal = DVec3::new(0.3, 0.2, 1.0).normalize();
        let halves = cut(&walls([&outer, &inner]), DVec3::splat(5.0), normal, task).expect("cut");
        let sum = volume(&halves.this, task) + volume(&halves.other, task);
        assert!((sum - 784.0).abs() < 1e-3, "{sum}");

        // The ring: the cube's section less the cavity's, both slanted.
        for half in [&halves.this, &halves.other] {
            let mut area = 0.0;
            for piece in half {
                for (face, _) in piece.from.iter().enumerate().filter(|(_, f)| f.is_none()) {
                    let [a, b, c] = piece.mesh.corners(face).map(|corner| corner.as_dvec3());
                    area += (b - a).cross(c - a).length() / 2.0;
                }
            }
            assert!((area - 64.0 / normal.z).abs() < 1e-3, "{area}");
        }
    });
}

#[test]
fn a_plane_through_a_corner_an_edge_and_a_face() {
    run(|task| {
        let whole = cube(0.0, 10.0, false);
        let cases = [
            // Touches the corner at the origin: nothing lies behind it.
            (DVec3::ZERO, DVec3::ONE, [0.0, 1000.0]),
            // Runs through two upright edges.
            (DVec3::ZERO, DVec3::new(1.0, -1.0, 0.0), [500.0, 500.0]),
            // Lies on the top face.
            (DVec3::splat(10.0), DVec3::Z, [1000.0, 0.0]),
        ];
        for (at, normal, [behind, ahead]) in cases {
            let halves = cut(&walls([&whole]), at, normal.normalize(), task).expect("cut");
            for (pieces, expected) in [(&halves.this, behind), (&halves.other, ahead)] {
                assert_eq!(pieces.is_empty(), expected == 0.0, "{normal}");
                let found = volume(pieces, task);
                assert!((found - expected).abs() < 1e-3, "{normal}: {found}");
            }
        }
    });
}

#[test]
fn uncut_faces_are_the_same_faces() {
    run(|task| {
        let bodies = hollow();
        let halves = cut(
            &walls([&bodies[0], &bodies[1]]),
            DVec3::splat(1.0),
            DVec3::Z,
            task,
        )
        .expect("cut");
        let mut kept = Vec::new();
        for piece in halves.this.iter().chain(&halves.other) {
            for (face, from) in piece.from.iter().enumerate() {
                let Some(from) = from else { continue };
                let was = bodies[from.body as usize].corners(from.face as usize);
                let [low, high] = [was.map(|c| c.z < 1.0), was.map(|c| c.z > 1.0)];
                if !(low.contains(&true) && high.contains(&true)) {
                    assert_eq!(piece.mesh.corners(face), was);
                    kept.push((from.body, from.face));
                }
            }
        }
        // The top and bottom of the cube and the whole cavity, each once.
        kept.sort_unstable();
        let expected: Vec<(u32, u32)> = (0..4)
            .map(|face| (0, face))
            .chain((0..12).map(|face| (1, face)))
            .collect();
        assert_eq!(kept, expected);
        let cavity = halves.other.iter().find(|p| p.kind == PieceKind::Cavity);
        assert_eq!(cavity.map(|p| p.mesh.faces.len()), Some(12));
    });
}

#[test]
fn bodies_that_run_through_each_other_are_joined_before_the_cut() {
    run(|task| {
        let [outer, inner] = [cube(0.0, 20.0, false), cube(2.0, 18.0, true)];
        let volume_of = |mesh: &Mesh| Solid::of(0, &[mesh], task).expect("closed").volume_mm3();
        let normal = DVec3::new(0.3, 0.2, 1.0).normalize();
        let at = DVec3::splat(10.3);
        for pattern in [
            InfillPattern::Honeycomb,
            InfillPattern::Grid,
            InfillPattern::Struts,
        ] {
            let settings = InfillSettings {
                pattern,
                cell_mm: 6.0,
                amount: 0.25,
            };
            let filling = infill(&inner, DVec3::ONE, DVec3::Z, &settings, task).expect("a pattern");
            let halves = cut(
                &[(&outer, false), (&inner, false), (&filling, true)],
                at,
                normal,
                task,
            )
            .expect("cut");
            // Each half joined is the same half of the model joined first.
            let (model, _) = Solid::of(0, &[&outer, &inner, &filling], task)
                .expect("closed")
                .mesh();
            let joined = cut(&walls([&model]), at, normal, task).expect("cut");
            for (half, expected) in [(&halves.this, &joined.this), (&halves.other, &joined.other)] {
                let meshes: Vec<&Mesh> = half.iter().map(|piece| &piece.mesh).collect();
                let found = Solid::of(0, &meshes, task).expect("closed").volume_mm3();
                let expected = volume(expected, task);
                assert!(
                    (found - expected).abs() < 0.01,
                    "{pattern:?}: {found}, {expected}"
                );
                let kinds: Vec<PieceKind> = half.iter().map(|piece| piece.kind).collect();
                assert_eq!(kinds, [PieceKind::Part, PieceKind::Infill]);
                // The ring alone, without what the pattern counts a second time.
                volume(&half[..1], task);
                assert!(half[1].from.iter().flatten().all(|from| from.body == 2));
            }
        }

        let [low, high] = [cube(0.0, 10.0, false), cube(5.0, 15.0, false)];
        let halves = cut(&walls([&low, &high]), DVec3::splat(7.5), DVec3::Z, task).expect("cut");
        for half in [&halves.this, &halves.other] {
            let found = volume(half, task);
            assert!((found - 937.5).abs() < 1e-3, "{found}");
            assert_eq!(half.len(), 1);
            assert!((volume_of(&half[0].mesh) - found).abs() < 1e-3);
        }
    });
}
