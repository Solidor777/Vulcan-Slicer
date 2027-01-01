// SPDX-License-Identifier: AGPL-3.0-only
//! The outlines of solids at a set of heights: the closed rings in which each horizontal cut
//! runs through them.
//!
//! Source: PrusaSlicer's triangle mesh slicer, translated. Each triangle gives a line segment at
//! each height it crosses, and the segments are chained into rings by the corners and edges they
//! share. Chosen because it also closes the small gaps of broken meshes. Triangles are found by
//! the height first, so that one cut is made on its own and costs only the triangles that cross it.

mod lines;
mod rings;

use std::sync::Arc;

use glam::{DAffine3, DVec2, DVec3, I64Vec2, Vec2, Vec3};
use vulcan_task::{Cancelled, TaskContext};

use crate::Mesh;
use crate::paint::Reach;
use crate::skin::{Skin, level, sized_facing};
use lines::{Segment, millimetres, slice_facet};
pub(crate) use rings::is_clockwise;
use rings::{Loops, make_loops};

#[cfg(test)]
mod tests;

vulcan_prof::group!(SLICE, "slice");

/// The corners or triangles one piece of a parallel loop takes.
const PIECE: usize = 4096;

/// The skin a solid gets as it is cut.
#[derive(Debug, Clone)]
pub struct SkinToCut {
    /// The skin, its faces numbered as the mesh's.
    pub skin: Arc<Skin>,
    /// No push at heights under it, millimetres: the first layer.
    pub smooth_below_mm: f32,
}

/// A solid to cut and where its copies stand.
#[derive(Debug, Clone)]
pub struct SolidToCut {
    /// The closed mesh, in its own coordinates.
    pub mesh: Arc<Mesh>,
    /// Takes the mesh's coordinates to millimetres: tilt, scale and height. Its determinant is
    /// positive, so that the triangles stay wound outwards.
    pub shape: DAffine3,
    /// Where each copy stands. The solid is cut once for all of them.
    pub places: Vec<PlateSpot>,
    /// The skin its outlines get, if it has one.
    pub skin: Option<SkinToCut>,
}

/// Where one copy stands on the plate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlateSpot {
    /// The turn about the vertical through the origin, radians. It is applied first.
    pub turn: f64,
    /// The shift after the turn, millimetres.
    pub shift: DVec2,
}

/// The closed rings of one cut, in millimetres, not joined with each other. Each runs with the
/// solid on its left, so a place is solid when the rings around it wind round it more than zero
/// times.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outlines {
    /// The corners of all rings, ring after ring, millimetres. The first corner of a ring is not
    /// repeated at its end.
    pub points: Vec<Vec2>,
    /// For each ring, the index in `points` one past its last corner.
    pub ring_ends: Vec<u32>,
    /// For each ring, the index of its solid and of its place among the solid's places.
    pub ring_parts: Vec<[u32; 2]>,
    /// The gaps that straight lines closed in these rings.
    pub closed_gaps: Vec<ClosedGap>,
    /// For each solid, the area that its rings at one of its places go round, mm^2: holes count
    /// against it. Source: the shoelace formula.
    pub areas_mm2: Vec<f64>,
}

impl Outlines {
    /// The rings of the places that `keep` chooses by the index of the solid and of the place.
    /// The result lists no closed gaps and no areas.
    pub fn only(&self, keep: impl Fn(usize, usize) -> bool) -> Outlines {
        let mut kept = Outlines::default();
        let mut from = 0;
        for (&end, &part) in self.ring_ends.iter().zip(&self.ring_parts) {
            let [solid, place] = part.map(|number| number as usize);
            if keep(solid, place) {
                kept.points
                    .extend_from_slice(&self.points[from..end as usize]);
                kept.ring_ends.push(kept.points.len() as u32);
                kept.ring_parts.push(part);
            }
            from = end as usize;
        }
        kept
    }
}

/// A straight line of a ring that stands where the mesh has a gap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClosedGap {
    /// The index of the solid.
    pub solid: usize,
    /// The index of the copy among the solid's places.
    pub place: usize,
    /// One end of the line, millimetres.
    pub from: Vec2,
    /// The other end of the line, millimetres.
    pub to: Vec2,
}

/// A solid ready to be cut.
#[derive(Debug)]
struct Planned {
    mesh: Arc<Mesh>,
    /// The mesh's corners in millimetres, shaped.
    corners: Vec<Vec3>,
    places: Vec<PlateSpot>,
    skin: Option<PlannedSkin>,
    /// The triangles that cross height `i` are `faces[starts[i]..starts[i + 1]]`.
    starts: Vec<usize>,
    faces: Vec<u32>,
}

/// The skin of a solid ready to be cut.
#[derive(Debug)]
struct PlannedSkin {
    to_cut: SkinToCut,
    /// Takes millimetres back to the mesh's coordinates.
    back: DAffine3,
    /// The painted area of the skin by place.
    reach: Option<Reach>,
}

/// Solids prepared for cutting at a set of heights. It owns what it needs, so it can be kept and
/// asked for one cut at a time, from any number of threads at once.
#[derive(Debug)]
pub struct CutPlan {
    solids: Vec<Planned>,
    heights: Vec<f32>,
}

impl CutPlan {
    /// Prepares `solids` for cuts at `heights`, which are in millimetres and rising.
    pub fn new(
        solids: Vec<SolidToCut>,
        heights: &[f32],
        task: &TaskContext,
    ) -> Result<CutPlan, Cancelled> {
        vulcan_prof::scope!(SLICE, "plan");
        let solids = solids
            .into_iter()
            .map(|solid| plan(solid, heights, task))
            .collect::<Result<_, _>>()?;
        Ok(CutPlan {
            solids,
            heights: heights.to_vec(),
        })
    }

    /// The rings at height number `cut`, which must be in range.
    ///
    /// A cut through the top of a solid gives its ring, a cut through its bottom none, so that
    /// a corner or a level edge exactly on a cut counts once.
    pub fn outlines(&self, cut: usize) -> Outlines {
        vulcan_prof::scope!(SLICE, "outlines");
        let height = self.heights[cut];
        let mut outlines = Outlines::default();
        for (solid, planned) in self.solids.iter().enumerate() {
            let crossing = &planned.faces[planned.starts[cut]..planned.starts[cut + 1]];
            let skin = planned
                .skin
                .as_ref()
                .filter(|skin| height >= skin.to_cut.smooth_below_mm);
            let (rings, gaps): (Vec<Vec<DVec2>>, _) = match skin {
                None => {
                    let loops = cut_rings(
                        height,
                        &planned.corners,
                        &planned.mesh.faces,
                        crossing,
                        |_| (),
                    );
                    let flat = |ring: Vec<I64Vec2>| ring.into_iter().map(millimetres).collect();
                    (loops.rings.into_iter().map(flat).collect(), loops.gaps)
                }
                Some(skin) => {
                    let loops = cut_rings(
                        height,
                        &planned.corners,
                        &planned.mesh.faces,
                        crossing,
                        Some,
                    );
                    let rings = loops.rings.iter().zip(&loops.sides);
                    let pushed =
                        rings.map(|(ring, sides)| skinned_ring(planned, skin, height, ring, sides));
                    (pushed.collect(), loops.gaps)
                }
            };
            let twice: f64 = rings
                .iter()
                .flat_map(|ring| {
                    let next = ring.iter().cycle().skip(1);
                    ring.iter().zip(next).map(|(a, b)| a.perp_dot(*b))
                })
                .sum();
            outlines.areas_mm2.push(twice / 2.0);
            for (place, spot) in planned.places.iter().enumerate() {
                let turn = DVec2::from_angle(spot.turn);
                let stand = |point: DVec2| (turn.rotate(point) + spot.shift).as_vec2();
                for ring in &rings {
                    outlines
                        .points
                        .extend(ring.iter().map(|&point| stand(point)));
                    outlines.ring_ends.push(outlines.points.len() as u32);
                    outlines.ring_parts.push([solid as u32, place as u32]);
                }
                outlines
                    .closed_gaps
                    .extend(gaps.iter().map(|&[from, to]| ClosedGap {
                        solid,
                        place,
                        from: stand(millimetres(from)),
                        to: stand(millimetres(to)),
                    }));
            }
        }
        outlines
    }
}

/// The rings of the cut at `height` through the triangles `crossing` it, each side keeping what
/// `side` gives for its triangle.
pub(crate) fn cut_rings<S: Copy + Default>(
    height: f32,
    corners: &[Vec3],
    faces: &[[u32; 3]],
    crossing: &[u32],
    side: impl Fn(u32) -> S,
) -> Loops<S> {
    let lines: Vec<Segment<S>> = crossing
        .iter()
        .filter_map(|&face| {
            let indices = faces[face as usize];
            let corners = indices.map(|corner| corners[corner as usize]);
            slice_facet(height, corners, indices).map(|line| line.with_side(side(face)))
        })
        .collect();
    make_loops(&lines)
}

/// One side of a ring that came from a triangle.
struct Side {
    face: u32,
    /// The way the triangle looks, level on the plate.
    out: Option<DVec2>,
    /// The way it looks in sized coordinates.
    facing: Vec3,
}

/// The ring of `corners` with the skin, millimetres: points put between the corners of each side
/// longer than the skin's step, and every point pushed sideways by its place on the surface
/// without a skin. A side that closes a gap stays as it is.
fn skinned_ring(
    planned: &Planned,
    planned_skin: &PlannedSkin,
    height: f32,
    corners: &[I64Vec2],
    sides: &[Option<u32>],
) -> Vec<DVec2> {
    let PlannedSkin {
        to_cut,
        back,
        reach,
    } = planned_skin;
    let (skin, reach) = (&*to_cut.skin, reach.as_ref());
    // A side without a length has two corners on one place, which would push it two ways.
    let (points, sides): (Vec<DVec2>, Vec<Option<Side>>) = (0..corners.len())
        .filter(|&at| corners[at] != corners[(at + 1) % corners.len()])
        .map(|at| {
            let side = sides[at].map(|face| {
                let shaped = planned.mesh.faces[face as usize]
                    .map(|corner| planned.corners[corner as usize].as_dvec3());
                Side {
                    face,
                    out: level(shaped),
                    facing: sized_facing(&planned.mesh, face, skin.size),
                }
            });
            (millimetres(corners[at]), side)
        })
        .unzip();
    let sized = |point: DVec2| {
        let plate = DVec3::new(point.x, point.y, f64::from(height));
        (back.transform_point3(plate) * skin.size).as_vec3()
    };
    let step = f64::from(skin.settings.step_mm());
    let mut ring = Vec::with_capacity(points.len());
    for at in 0..points.len() {
        let point = points[at];
        let before = &sides[(at + points.len() - 1) % points.len()];
        let after = &sides[at];
        let (mut out, mut covered, mut count) = (DVec2::ZERO, 0, 0);
        let place = sized(point);
        for side in [before, after].into_iter().flatten() {
            if let Some(way) = side.out {
                out += way;
                count += 1;
                covered += u32::from(skin.covers(reach, side.face, place, side.facing));
            }
        }
        ring.push(if covered == 0 {
            point
        } else {
            let share = covered as f32 / count as f32;
            point + out.normalize_or_zero() * f64::from(share * skin.amount_mm(place))
        });
        let Some(side) = after else { continue };
        let Some(out) = side.out else { continue };
        let next = points[(at + 1) % points.len()];
        let parts = (point.distance(next) / step).ceil() as u32;
        ring.extend((1..parts).map(|part| {
            let between = point.lerp(next, f64::from(part) / f64::from(parts));
            let push = skin.push_by(reach, side.face, sized(between), side.facing);
            between + out * f64::from(push)
        }));
    }
    ring
}

/// Shapes the corners of `solid` and lists the triangles that cross each height.
fn plan(solid: SolidToCut, heights: &[f32], task: &TaskContext) -> Result<Planned, Cancelled> {
    let SolidToCut {
        mesh,
        shape,
        places,
        skin,
    } = solid;
    let corners = task
        .map_chunks(&mesh.vertices, PIECE, |_, part| {
            part.iter()
                .map(|corner| shape.transform_point3(corner.as_dvec3()).as_vec3())
                .collect::<Vec<_>>()
        })?
        .concat();
    let (starts, faces) = crossings(&corners, &mesh.faces, heights, task)?;
    Ok(Planned {
        mesh,
        corners,
        places,
        skin: skin.map(|to_cut| PlannedSkin {
            back: shape.inverse(),
            reach: to_cut.skin.reach(),
            to_cut,
        }),
        starts,
        faces,
    })
}

/// The triangles that cross each height: those of height `i` are
/// `faces[starts[i]..starts[i + 1]]` of the two lists given back.
pub(crate) fn crossings(
    corners: &[Vec3],
    triangles: &[[u32; 3]],
    heights: &[f32],
    task: &TaskContext,
) -> Result<(Vec<usize>, Vec<u32>), Cancelled> {
    // For each triangle, the heights from its lowest corner to its highest. A level triangle
    // gives no line: the upright ones next to it give its edges.
    let spans = task.map_chunks(triangles, PIECE, |_, part| {
        part.iter()
            .map(|face| {
                let [a, b, c] = face.map(|corner| corners[corner as usize].z);
                let (low, high) = (a.min(b).min(c), a.max(b).max(c));
                let first = heights.partition_point(|&height| height < low);
                let past = if low == high {
                    first
                } else {
                    heights.partition_point(|&height| height <= high)
                };
                first..past
            })
            .collect::<Vec<_>>()
    })?;

    let mut starts = vec![0usize; heights.len() + 1];
    for part in &spans {
        task.check()?;
        for span in part {
            for cut in span.clone() {
                starts[cut + 1] += 1;
            }
        }
    }
    for cut in 0..heights.len() {
        starts[cut + 1] += starts[cut];
    }
    let mut next = starts.clone();
    let mut faces = vec![0u32; starts[heights.len()]];
    let mut face = 0u32;
    for part in spans {
        task.check()?;
        for span in part {
            for cut in span {
                faces[next[cut]] = face;
                next[cut] += 1;
            }
            face += 1;
        }
    }
    Ok((starts, faces))
}
