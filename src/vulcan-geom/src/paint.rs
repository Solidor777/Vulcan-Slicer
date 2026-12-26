// SPDX-License-Identifier: AGPL-3.0-only
//! Areas painted on a model: what a person did, and where it was found.

use std::collections::BTreeSet;

use glam::{DVec3, Vec2, Vec3, Vec3Swizzles};
use serde::{Deserialize, Serialize};
use vulcan_task::{Cancelled, TaskContext};

use crate::anchor::{self, AnchorState, Surface};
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

/// The painted area that `marks`, each with its number, leave on `body`, and how each mark fared.
/// `size` takes imported coordinates to sized ones, axis by axis. A stroke is lost when all its
/// spots are, and has moved by the most any found spot is off. A stroke is cut where a spot of it
/// is lost, so that nothing is painted across the gap.
pub fn find_paint(
    marks: &[(u32, PaintMark)],
    body: &Surface<'_>,
    size: DVec3,
    task: &TaskContext,
) -> Result<(Painted, Vec<(u32, AnchorState)>), Cancelled> {
    let mut painted = Painted::default();
    let mut states = Vec::with_capacity(marks.len());
    for (number, mark) in marks {
        task.check()?;
        let state = match mark {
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
                let furthest = found.iter().flatten();
                anchor::state(furthest.max_by(|a, b| a.off_mm.total_cmp(&b.off_mm)))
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
                anchor::state(found.as_ref())
            }
        };
        states.push((*number, state));
    }
    Ok((painted, states))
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

/// Whether a stroke covers the point `at` of a surface facing `facing` from `ball` to the next:
/// between them lies a capsule, and it covers what faces within 90 degrees of the direction of
/// the stroke there.
fn reaches(balls: &[(Vec3, Vec3)], ball: usize, radius_mm: f32, at: Vec3, facing: Vec3) -> bool {
    let ((a, from), (b, to)) = (balls[ball], balls[next(balls, ball)]);
    let along = b - a;
    let share = match along.length_squared() {
        0.0 => 0.0,
        length => ((at - a).dot(along) / length).clamp(0.0, 1.0),
    };
    at.distance_squared(a + along * share) <= radius_mm * radius_mm
        && from.lerp(to, share).dot(facing) >= 0.0
}
