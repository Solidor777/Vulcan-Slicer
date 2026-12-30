// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The model as the supports meet it: its parts, where they stand, and the questions asked of
//! their surfaces.

use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::surface::{SurfaceHit, SurfaceTree};
use vulcan_geom::{INSIDE, Mesh};
use vulcan_task::{Cancelled, TaskContext};

pub use crate::clearances::Clearances;

/// The parts of one model, each already raised by the lift.
#[derive(Debug)]
pub struct ModelParts {
    /// Each part's mesh, the tree over its triangles, where it stands (from the mesh's
    /// coordinates to those of the description), and whether tips may stand on it.
    pub parts: Vec<(Arc<Mesh>, Arc<SurfaceTree>, DAffine3, bool)>,
    /// From imported coordinates to those of the description, the lift included.
    pub frame: DAffine3,
}

/// Walls that trunks and branches keep away from, though nothing may stand on them or touch them.
#[derive(Debug)]
pub struct Obstacle {
    mesh: Mesh,
    tree: SurfaceTree,
}

impl Obstacle {
    /// The walls of `mesh`, closed shells with their faces outward, in plate coordinates.
    pub fn new(mesh: Mesh, task: &TaskContext) -> Result<Obstacle, Cancelled> {
        let tree = SurfaceTree::new(&mesh, task)?;
        Ok(Obstacle { mesh, tree })
    }
}

/// A face a ray meets, in the coordinates of the description.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Hit {
    /// Where the ray meets it, mm.
    pub point: Vec3,
    /// The unit normal of the face, outward.
    pub normal: Vec3,
    /// How far along the ray it is, mm.
    pub distance: f32,
}

/// A model and the answers already given about it. A question about where the model is goes to
/// each part and the nearest answer wins; a test of free room asks the walls beside it too.
#[derive(Debug)]
pub struct Placed<'a> {
    model: &'a ModelParts,
    /// For each part, from the coordinates of the description into the mesh's.
    inverses: Vec<DAffine3>,
    /// The walls that free room is also kept from.
    walls: Option<&'a Obstacle>,
    pub(crate) clearances: &'a Clearances,
}

impl<'a> Placed<'a> {
    /// The model, keeping the answers of its clearance tests in `clearances`, which must not have
    /// been used with another model.
    pub fn new(model: &'a ModelParts, clearances: &'a Clearances) -> Placed<'a> {
        Placed {
            model,
            inverses: model
                .parts
                .iter()
                .map(|(_, _, placement, _)| placement.inverse())
                .collect(),
            walls: None,
            clearances,
        }
    }

    /// The model with `walls` beside it: free room is kept from them as from the model, and
    /// nothing stands on them. The answers kept take the walls in, so their [`Clearances`] must
    /// not have been used without them or with others.
    pub fn beside(self, walls: &'a Obstacle) -> Placed<'a> {
        Placed {
            walls: Some(walls),
            ..self
        }
    }

    /// The point of the surface tips may stand on that is nearest to `near`, at most `reach_mm`
    /// away, in the coordinates of the description; `face` is the triangle of the part it is on. With `facing`, only faces
    /// whose normal is within 30 degrees of it are looked at; with `origin`, only faces with that
    /// number. Under an uneven scale the point is
    /// the nearest in the mesh's own coordinates.
    pub fn surface_at(
        &self,
        near: Vec3,
        facing: Option<Vec3>,
        reach_mm: f32,
        origin: Option<u32>,
    ) -> Option<SurfaceHit> {
        let tipped = (0..self.parts()).filter(|&part| self.takes_tips(part));
        self.nearest_of(tipped, near, facing, reach_mm, origin)
    }

    /// Whether the surface nearest to `at`, of all parts, is one a rule may put a tip on: of a part
    /// that takes tips, and not the wall of a hollow.
    pub(crate) fn may_tip(&self, at: Vec3) -> bool {
        let nearest = |tips: bool| {
            let parts = (0..self.parts()).filter(|&part| self.takes_tips(part) == tips);
            self.nearest_of(parts, at, None, f32::INFINITY, None)
        };
        let tipped = nearest(true);
        if tipped.is_some_and(|hit| hit.origin & INSIDE != 0) {
            return false;
        }
        if (0..self.parts()).all(|part| self.takes_tips(part)) {
            return true;
        }
        let distance = |hit: Option<SurfaceHit>| hit.map_or(f64::INFINITY, |hit| hit.distance_mm);
        distance(tipped) <= distance(nearest(false))
    }

    /// Whether tips may stand on part `part`.
    fn takes_tips(&self, part: usize) -> bool {
        self.model.parts[part].3
    }

    /// [`Self::surface_at`] of the parts `parts` alone.
    fn nearest_of(
        &self,
        parts: impl Iterator<Item = usize>,
        near: Vec3,
        facing: Option<Vec3>,
        reach_mm: f32,
        origin: Option<u32>,
    ) -> Option<SurfaceHit> {
        let near = near.as_dvec3();
        let reach_mm = f64::from(reach_mm);
        parts
            .filter_map(|part| {
                let (mesh, tree, placement, _) = &self.model.parts[part];
                let inverse = self.inverses[part];
                let found = tree.nearest(
                    mesh,
                    inverse.transform_point3(near),
                    reach_mm * stretch(&inverse),
                    facing.map(|facing| placement.matrix3.transpose() * facing.as_dvec3()),
                    origin,
                )?;
                let at = placement.transform_point3(found.at);
                let distance_mm = near.distance(at);
                (distance_mm <= reach_mm).then(|| SurfaceHit {
                    at,
                    normal: self.normal_out(part, found.normal),
                    distance_mm,
                    ..found
                })
            })
            .min_by(|a, b| a.distance_mm.total_cmp(&b.distance_mm))
    }

    /// How many parts the model has.
    pub(crate) fn parts(&self) -> usize {
        self.model.parts.len()
    }

    /// How many bodies free room is tested against: the parts, then the walls, if any. Each is
    /// named to [`Self::raycast_part`] and [`Self::reaches_ball`] by its index.
    pub(crate) fn obstacles(&self) -> usize {
        self.parts() + usize::from(self.walls.is_some())
    }

    /// The mesh of obstacle `index`, the tree over it, where it stands and the way back into
    /// the mesh's coordinates. The walls are in the description's coordinates already.
    fn obstacle(&self, index: usize) -> (&'a Mesh, &'a SurfaceTree, DAffine3, DAffine3) {
        match self.walls {
            Some(walls) if index == self.parts() => (
                &walls.mesh,
                &walls.tree,
                DAffine3::IDENTITY,
                DAffine3::IDENTITY,
            ),
            _ => {
                let (mesh, tree, placement, _) = &self.model.parts[index];
                (mesh, tree, *placement, self.inverses[index])
            }
        }
    }

    /// The first face on the way from `from` along the unit vector `direction`.
    pub(crate) fn raycast(&self, from: Vec3, direction: Vec3) -> Option<Hit> {
        self.raycast_within(from, direction, f32::INFINITY)
    }

    /// [`Self::raycast`] looking no further than `max_mm`.
    pub(crate) fn raycast_within(&self, from: Vec3, direction: Vec3, max_mm: f32) -> Option<Hit> {
        (0..self.parts())
            .filter_map(|part| self.raycast_part(part, from, direction, max_mm))
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }

    /// [`Self::raycast_within`] against obstacle `part` alone.
    pub(crate) fn raycast_part(
        &self,
        part: usize,
        from: Vec3,
        direction: Vec3,
        max_mm: f32,
    ) -> Option<Hit> {
        let (mesh, tree, _, inverse) = self.obstacle(part);
        let along = inverse.transform_vector3(direction.as_dvec3());
        // A millimetre of the ray is this long in the mesh's coordinates.
        let scale = along.length();
        let found = tree.first_hit(
            mesh,
            inverse.transform_point3(from.as_dvec3()),
            along,
            f64::from(max_mm) * scale,
        )?;
        let distance = (found.distance_mm / scale) as f32;
        Some(Hit {
            point: from + direction * distance,
            normal: self.normal_out(part, found.normal).as_vec3(),
            distance,
        })
    }

    /// The normal of a face of part `part` in the coordinates of the description.
    fn normal_out(&self, part: usize, normal: DVec3) -> DVec3 {
        // A normal goes by the inverse transpose, which keeps it square to its face.
        (self.obstacle(part).3.matrix3.transpose() * normal).normalize_or_zero()
    }

    /// The unit normals of the faces within `radius_mm` of `centre`.
    pub(crate) fn normals_within(&self, centre: Vec3, radius_mm: f32) -> Vec<Vec3> {
        let mut found = Vec::new();
        let mut normals = Vec::new();
        for part in 0..self.parts() {
            self.faces_near(part, centre, radius_mm, &mut found);
            for &face in &found {
                let [a, b, c] = self.corners(part, face);
                if point_triangle(centre, [a, b, c]).distance(centre) <= radius_mm {
                    let normal = self.model.parts[part].0.corners(face as usize);
                    let [a, b, c] = normal.map(|corner| corner.as_dvec3());
                    let local = (b - a).cross(c - a);
                    normals.push(self.normal_out(part, local).as_vec3());
                }
            }
        }
        normals
    }

    /// Whether any face of obstacle `part` comes within `radius_mm` of `centre`; `found` is scratch,
    /// so that a row of balls allocates once.
    pub(crate) fn reaches_ball(
        &self,
        part: usize,
        centre: Vec3,
        radius_mm: f32,
        found: &mut Vec<u32>,
    ) -> bool {
        self.faces_near(part, centre, radius_mm, found);
        found.iter().any(|&face| {
            point_triangle(centre, self.corners(part, face)).distance_squared(centre)
                <= radius_mm * radius_mm
        })
    }

    /// Puts into `found` the faces of obstacle `part` that can come within `radius_mm` of `centre`.
    fn faces_near(&self, part: usize, centre: Vec3, radius_mm: f32, found: &mut Vec<u32>) {
        let (mesh, tree, _, inverse) = self.obstacle(part);
        tree.faces_within(
            mesh,
            inverse.transform_point3(centre.as_dvec3()),
            f64::from(radius_mm) * stretch(&inverse),
            found,
        );
    }

    /// The corners of triangle `face` of obstacle `part` where it stands.
    fn corners(&self, part: usize, face: u32) -> [Vec3; 3] {
        let (mesh, _, placement, _) = self.obstacle(part);
        mesh.corners(face as usize)
            .map(|corner| placement.transform_point3(corner.as_dvec3()).as_vec3())
    }

    /// Every part's mesh and where it stands.
    pub(crate) fn meshes(&self) -> impl Iterator<Item = (&'a Mesh, DAffine3)> {
        let model = self.model;
        model
            .parts
            .iter()
            .map(|(mesh, _, placement, _)| (mesh.as_ref(), *placement))
    }
}

/// A bound on how far `matrix` stretches any length: its Frobenius norm.
fn stretch(matrix: &DAffine3) -> f64 {
    let columns = matrix.matrix3;
    (columns.x_axis.length_squared()
        + columns.y_axis.length_squared()
        + columns.z_axis.length_squared())
    .sqrt()
}

/// Nearest point of the triangle `[a, b, c]` to `point`, by Ericson's Voronoi region test
/// (*Real-Time Collision Detection*, 5.1.5), chosen for needing no square root or division
/// before it knows which part of the triangle is nearest.
fn point_triangle(point: Vec3, [a, b, c]: [Vec3; 3]) -> Vec3 {
    let ab = b - a;
    let ac = c - a;

    let to_a = point - a;
    let d1 = ab.dot(to_a);
    let d2 = ac.dot(to_a);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }

    let to_b = point - b;
    let d3 = ab.dot(to_b);
    let d4 = ac.dot(to_b);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }

    let to_c = point - c;
    let d5 = ab.dot(to_c);
    let d6 = ac.dot(to_c);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }

    let along_ab = d1 * d4 - d3 * d2;
    if along_ab <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }

    let along_ac = d5 * d2 - d1 * d6;
    if along_ac <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }

    let along_bc = d3 * d6 - d5 * d4;
    if along_bc <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }

    // A face with no area has no interior to project onto, and the three region tests
    // above can all miss on one.
    let total = along_ab + along_ac + along_bc;
    if total <= 0.0 {
        return [a, b, c]
            .into_iter()
            .min_by(|p, q| {
                (*p - point)
                    .length_squared()
                    .total_cmp(&(*q - point).length_squared())
            })
            .unwrap_or(a);
    }

    let inverse = 1.0 / total;
    a + ab * (along_ac * inverse) + ac * (along_ab * inverse)
}

#[cfg(test)]
mod tests;
