// SPDX-License-Identifier: AGPL-3.0-only
//! Areas painted on a model: what a person did, and where it was found.

use std::collections::BTreeSet;

use glam::{DVec3, Vec2, Vec3, Vec3Swizzles};
use serde::{Deserialize, Serialize};
use vulcan_task::{Cancelled, TaskContext};

use crate::anchor::{self, AnchorState, Found, Surface};
use crate::{Buckets, FaceSet, Spot};

#[cfg(test)]
mod tests;

/// How far from the middle of an edge the faces that share it are looked for, mm in imported
/// coordinates: more than the rounding of a point to `f32`.
const ON_EDGE_MM: f64 = 1e-3;

/// How many faces a fill takes between two looks at whether the task is cancelled.
const FILLED_AT_ONCE: usize = 1024;

/// One thing done while painting, its places in imported coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PaintMark {
    /// A brush drawn over the surface.
    Stroke {
        /// The places the brush passed.
        spots: Vec<Spot>,
        /// Half the width of the brush, mm.
        radius_mm: f64,
        /// Whether it takes paint away.
        erase: bool,
    },
    /// A fill from one place.
    Fill {
        /// Where the fill starts.
        spot: Spot,
        /// The angle of the fill, degrees.
        angle_deg: f64,
        /// Whether it takes paint away.
        erase: bool,
    },
}

/// A painted area of a model, in sized coordinates: imported ones times the model's size.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Painted {
    /// The marks as found; later ones lie over earlier ones.
    pub marks: Vec<FoundMark>,
}

/// One mark as found on a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FoundMark {
    /// The balls of a stroke.
    Balls {
        /// The middle of each ball and the direction the surface faces there.
        balls: Vec<(Vec3, Vec3)>,
        /// The radius of every ball, mm.
        radius_mm: f32,
        /// Whether it takes paint away.
        erase: bool,
    },
    /// The faces of a fill.
    Faces {
        /// The faces.
        faces: FaceSet,
        /// Whether it takes paint away.
        erase: bool,
    },
}

/// Where each place of a mark was found, with the mark's number.
pub type MarkPlaces = (u32, Vec<Option<Found>>);

/// The painted area that `marks`, each with its number, leave on `body`, and where each place of
/// each mark was found, for [`fared`]. `size` takes imported coordinates to sized ones, axis by
/// axis. A stroke is cut where a spot of it is lost, so that nothing is painted across the gap.
pub fn find_paint(
    marks: &[(u32, PaintMark)],
    body: &Surface<'_>,
    size: DVec3,
    task: &TaskContext,
) -> Result<(Painted, Vec<MarkPlaces>), Cancelled> {
    let mut painted = Painted::default();
    let mut places = Vec::with_capacity(marks.len());
    for (number, mark) in marks {
        task.check()?;
        let found = match mark {
            PaintMark::Stroke {
                spots,
                radius_mm,
                erase,
            } => {
                let found = spots
                    .iter()
                    .map(|spot| {
                        task.check()?;
                        Ok(anchor::find(&[*body], spot, size))
                    })
                    .collect::<Result<Vec<_>, Cancelled>>()?;
                for run in found.split(Option::is_none).filter(|run| !run.is_empty()) {
                    let balls = run.iter().flatten().map(|found| {
                        let at = found.spot.at * size;
                        let facing = (found.spot.facing / size).normalize();
                        (at.as_vec3(), facing.as_vec3())
                    });
                    painted.marks.push(FoundMark::Balls {
                        balls: balls.collect(),
                        radius_mm: *radius_mm as f32,
                        erase: *erase,
                    });
                }
                found
            }
            PaintMark::Fill {
                spot,
                angle_deg,
                erase,
            } => {
                let found = anchor::find(&[*body], spot, size);
                if let Some(found) = &found {
                    painted.marks.push(FoundMark::Faces {
                        faces: filled(body, found.face, size, *angle_deg, task)?,
                        erase: *erase,
                    });
                }
                vec![found]
            }
        };
        places.push((*number, found));
    }
    Ok((painted, places))
}

/// How a mark fared whose places were found as `found` has them, and where the one of them is that
/// is furthest off.
pub fn fared(found: &[Option<Found>]) -> (AnchorState, Option<Spot>) {
    let furthest = found
        .iter()
        .flatten()
        .max_by(|a, b| a.off_mm.total_cmp(&b.off_mm));
    let state = match anchor::state(furthest) {
        AnchorState::Lost => AnchorState::Lost,
        _ if found.iter().any(Option::is_none) => AnchorState::Partly,
        state => state,
    };
    (state, furthest.map(|furthest| furthest.spot))
}

/// The faces joined to `start` over edges, each turned at most `angle_deg` from the way `start`
/// faces, as seen at the model's size. `start` has an area.
fn filled(
    body: &Surface<'_>,
    start: u32,
    size: DVec3,
    angle_deg: f64,
    task: &TaskContext,
) -> Result<FaceSet, Cancelled> {
    let mesh = body.mesh;
    let normal = |face: u32| {
        let [a, b, c] = mesh
            .corners(face as usize)
            .map(|corner| corner.as_dvec3() * size);
        (b - a).cross(c - a).try_normalize()
    };
    let facing = normal(start);
    // The margin takes in a face that stands at exactly the angle.
    let least = angle_deg.to_radians().cos() - 1e-6;
    let within = |face| {
        facing
            .zip(normal(face))
            .is_some_and(|(facing, normal)| facing.dot(normal) >= least)
    };
    let mut taken = BTreeSet::from([start]);
    let mut open = vec![start];
    let mut near = Vec::new();
    let mut done = 0;
    while let Some(face) = open.pop() {
        if done % FILLED_AT_ONCE == 0 {
            task.check()?;
        }
        done += 1;
        let corners = mesh.faces[face as usize];
        for side in 0..3 {
            let edge = [corners[side], corners[(side + 1) % 3]];
            let [a, b] = edge.map(|corner| mesh.vertices[corner as usize].as_dvec3());
            body.tree
                .faces_within(mesh, a.midpoint(b), ON_EDGE_MM, &mut near);
            for &next in &near {
                let corners = mesh.faces[next as usize];
                let shares = edge.iter().all(|corner| corners.contains(corner));
                if shares && within(next) && taken.insert(next) {
                    open.push(next);
                }
            }
        }
    }
    Ok(FaceSet::of(taken.into_iter()))
}

/// The narrowest a bucket of balls is, mm, so that a long way between two balls of a thin
/// stroke meets no more buckets than it needs.
const LEAST_BUCKET_MM: f32 = 1.0;

/// The strokes of an area with their balls kept by place, for asking about many points.
#[derive(Debug)]
pub(crate) struct Reach {
    /// For each mark, the numbers of the balls whose way to the next reaches into each bucket;
    /// `None` for a fill.
    marks: Vec<Option<Buckets<u32>>>,
}

impl Painted {
    /// Whether the point `at` on face `face`, which faces `facing`, is painted; in sized
    /// coordinates. The last mark that reaches the point decides.
    pub fn covers(&self, face: u32, at: Vec3, facing: Vec3) -> bool {
        self.decide(face, |_, balls, radius_mm| {
            (0..balls.len()).any(|ball| reaches(balls, ball, radius_mm, at, facing))
        })
    }

    /// The balls of the strokes by place.
    pub(crate) fn reach(&self) -> Reach {
        let marks = self.marks.iter().map(|mark| match mark {
            FoundMark::Balls {
                balls, radius_mm, ..
            } => {
                let mut buckets = Buckets::new((radius_mm * 2.0).max(LEAST_BUCKET_MM));
                let wide = Vec2::splat(*radius_mm);
                for (ball, &(a, _)) in balls.iter().enumerate() {
                    let (b, _) = balls[next(balls, ball)];
                    let low = a.xy().min(b.xy()) - wide;
                    let high = a.xy().max(b.xy()) + wide;
                    buckets.insert_over(low, high, &(ball as u32));
                }
                Some(buckets)
            }
            FoundMark::Faces { .. } => None,
        });
        Reach {
            marks: marks.collect(),
        }
    }

    /// [`Painted::covers`] by `reach`, made of this area: it looks at the balls near the point
    /// only.
    pub(crate) fn covers_by(&self, reach: &Reach, face: u32, at: Vec3, facing: Vec3) -> bool {
        self.decide(face, |mark, balls, radius_mm| {
            reach.marks[mark].as_ref().is_some_and(|buckets| {
                buckets
                    .within(at.xy(), at.xy())
                    .any(|&ball| reaches(balls, ball as usize, radius_mm, at, facing))
            })
        })
    }

    /// Whether [`Painted::covers`] may hold anywhere on the triangle `corners` of face `face`,
    /// which faces `facing`; in sized coordinates, `reach` made of this area. It errs towards yes:
    /// a stroke is measured against the sphere round the triangle, and what a stroke takes away
    /// is not counted.
    pub(crate) fn may_cover(
        &self,
        reach: &Reach,
        face: u32,
        corners: [Vec3; 3],
        facing: Vec3,
    ) -> bool {
        let [a, b, c] = corners;
        let middle = (a + b + c) / 3.0;
        let round = corners
            .iter()
            .fold(0.0_f32, |far, corner| far.max(corner.distance(middle)));
        let wide = Vec2::splat(round);
        self.marks
            .iter()
            .zip(&reach.marks)
            .rev()
            .find_map(|(mark, buckets)| match mark {
                FoundMark::Balls {
                    balls,
                    radius_mm,
                    erase,
                } => {
                    let near = |&ball: &u32| {
                        let ball = ball as usize;
                        let ((a, from), (b, to)) = (balls[ball], balls[next(balls, ball)]);
                        let nearest = a.lerp(b, share(a, b, middle));
                        middle.distance(nearest) <= radius_mm + round
                            && (from.dot(facing) >= 0.0 || to.dot(facing) >= 0.0)
                    };
                    let mut balls_near = buckets
                        .iter()
                        .flat_map(|held| held.within(middle.xy() - wide, middle.xy() + wide));
                    (!erase && balls_near.any(near)).then_some(true)
                }
                FoundMark::Faces { faces, erase } => faces.contains(face).then_some(!erase),
            })
            .unwrap_or(false)
    }

    /// What the last mark that reaches a point on `face` says; `stroke` tells whether the stroke
    /// of the mark with its number does.
    fn decide(&self, face: u32, stroke: impl Fn(usize, &[(Vec3, Vec3)], f32) -> bool) -> bool {
        self.marks
            .iter()
            .enumerate()
            .rev()
            .find_map(|(number, mark)| match mark {
                FoundMark::Balls {
                    balls,
                    radius_mm,
                    erase,
                } => stroke(number, balls, *radius_mm).then_some(!erase),
                FoundMark::Faces { faces, erase } => faces.contains(face).then_some(!erase),
            })
            .unwrap_or(false)
    }

    /// The area on another mesh: `from` has for each of its faces the face of this mesh that it
    /// comes from, or `None`. The balls of strokes stay where they are.
    pub fn carried(&self, from: &[Option<u32>]) -> Painted {
        let marks = self.marks.iter().map(|mark| match mark {
            FoundMark::Balls { .. } => mark.clone(),
            FoundMark::Faces { faces, erase } => FoundMark::Faces {
                faces: faces.carried(from),
                erase: *erase,
            },
        });
        Painted {
            marks: marks.collect(),
        }
    }
}

/// The ball after `ball`. The last ball is paired with itself, so that a stroke of one ball is
/// covered too.
fn next(balls: &[(Vec3, Vec3)], ball: usize) -> usize {
    (ball + 1).min(balls.len() - 1)
}

/// How far along the way from `a` to `b` the point of it nearest to `at` lies, from 0 to 1.
fn share(a: Vec3, b: Vec3, at: Vec3) -> f32 {
    let along = b - a;
    match along.length_squared() {
        0.0 => 0.0,
        length => ((at - a).dot(along) / length).clamp(0.0, 1.0),
    }
}

/// Whether a stroke covers the point `at` of a surface facing `facing` from `ball` to the next:
/// between them lies a capsule, and it covers what faces within 90 degrees of the direction of
/// the stroke there.
fn reaches(balls: &[(Vec3, Vec3)], ball: usize, radius_mm: f32, at: Vec3, facing: Vec3) -> bool {
    let ((a, from), (b, to)) = (balls[ball], balls[next(balls, ball)]);
    let share = share(a, b, at);
    at.distance_squared(a.lerp(b, share)) <= radius_mm * radius_mm
        && from.lerp(to, share).dot(facing) >= 0.0
}
