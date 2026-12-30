// SPDX-License-Identifier: AGPL-3.0-only
//! A search tree over the triangles of a mesh: the first hit of a ray, the nearest point of the
//! surface and the faces near a point.
//!
//! The tree is `parry3d`'s `Bvh`, built with its binned surface area heuristic (Wald, "On fast
//! Construction of SAH-based Bounding Volume Hierarchies", 2007). It is chosen because it holds
//! only boxes: `TriMesh` keeps its own copy of the corners, too much on a mesh of millions of
//! triangles. The tests against one triangle are `parry3d`'s too.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use glam::{DVec3, Vec3};
use parry3d::bounding_volume::Aabb;
use parry3d::math::Vector;
use parry3d::partitioning::{Bvh, BvhBuildStrategy};
use parry3d::query::{PointQuery, Ray, RayCast};
use parry3d::shape::Triangle;
use vulcan_task::{Cancelled, TaskContext};

use crate::Mesh;
use crate::anchor::FACING_DEG;

#[cfg(test)]
mod tests;

/// The triangles boxed between two looks at whether the task is cancelled.
const BOXED_AT_ONCE: usize = 1 << 16;

/// The boxes of the triangles of one mesh, sorted into a tree. The corners stay in the mesh,
/// which every search takes: it must be the mesh the tree was built from. A triangle without an
/// area has no normal and is left out.
#[derive(Debug)]
pub struct SurfaceTree {
    bvh: Bvh,
}

/// A point of the surface of a mesh, in the mesh's coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceHit {
    /// The triangle the point is on, an index into the faces of the mesh.
    pub face: u32,
    /// The point, millimetres.
    pub at: DVec3,
    /// The unit normal of the triangle, by the order of its corners.
    pub normal: DVec3,
    /// The number of the triangle, as [`Mesh::origin`] has it.
    pub origin: u32,
    /// How far the point is from where the search started, millimetres.
    pub distance_mm: f64,
}

impl SurfaceTree {
    /// The tree over the triangles of `mesh`.
    pub fn new(mesh: &Mesh, task: &TaskContext) -> Result<SurfaceTree, Cancelled> {
        let boxes = task.map_chunks(&mesh.faces, BOXED_AT_ONCE, |chunk, faces| {
            let first = chunk * BOXED_AT_ONCE;
            (first..first + faces.len())
                .filter_map(|face| {
                    normal(mesh, face)?;
                    let [a, b, c] = mesh.corners(face);
                    let aabb = Aabb::new(parry(a.min(b).min(c)), parry(a.max(b).max(c)));
                    Some((face, aabb))
                })
                .collect::<Vec<_>>()
        })?;
        let bvh = Bvh::from_iter(BvhBuildStrategy::Binned, boxes.into_iter().flatten());
        task.check()?;
        Ok(SurfaceTree { bvh })
    }

    /// The first point of the surface on the way from `from` along `direction`, seen from either
    /// side, at most `reach_mm` away.
    pub fn first_hit(
        &self,
        mesh: &Mesh,
        from: DVec3,
        direction: DVec3,
        reach_mm: f64,
    ) -> Option<SurfaceHit> {
        let direction = direction.normalize();
        let ray = Ray::new(parry(from.as_vec3()), parry(direction.as_vec3()));
        let reach = (reach_mm as f32).next_up();
        // Not `Bvh::cast_ray`: its box test takes a direction of 0 for one of 1.2e-7 and so passes
        // over boxes a ray runs just inside of, as beside an edge in one of the planes of the axes.
        let (face, distance) = self.bvh.find_best(
            reach,
            |node, best| node.cast_ray(&ray, best),
            |face, best| {
                let distance = triangle(mesh, face).cast_local_ray(&ray, best, true)?;
                (f64::from(distance) <= reach_mm).then_some(distance)
            },
        )?;
        let distance_mm = f64::from(distance);
        Some(SurfaceHit {
            face,
            at: from + direction * distance_mm,
            normal: normal(mesh, face as usize)?,
            origin: mesh.origin(face as usize),
            distance_mm,
        })
    }

    /// The point of the surface nearest to `to`, at most `reach_mm` away. With `facing`, only
    /// faces whose normal is within 30 degrees of it are looked at; with `origin`, only faces with
    /// that number.
    pub fn nearest(
        &self,
        mesh: &Mesh,
        to: DVec3,
        reach_mm: f64,
        facing: Option<DVec3>,
        origin: Option<u32>,
    ) -> Option<SurfaceHit> {
        let facing = facing.map(DVec3::normalize);
        let least = FACING_DEG.to_radians().cos();
        let point = parry(to.as_vec3());
        let reach = (reach_mm as f32).next_up();
        let (face, (_, projection)) = self.bvh.project_point(point, reach, |face, _| {
            if origin.is_some_and(|origin| mesh.origin(face as usize) != origin) {
                return None;
            }
            if let Some(facing) = facing
                && normal(mesh, face as usize)?.dot(facing) < least
            {
                return None;
            }
            let projection = triangle(mesh, face).project_local_point(point, true);
            (to.distance(double(projection.point)) <= reach_mm).then_some(projection)
        })?;
        let at = double(projection.point);
        Some(SurfaceHit {
            face,
            at,
            normal: normal(mesh, face as usize)?,
            origin: mesh.origin(face as usize),
            distance_mm: to.distance(at),
        })
    }

    /// Puts into `found`, in place of what it holds, the faces that come within `radius_mm` of
    /// `centre`.
    pub fn faces_within(&self, mesh: &Mesh, centre: DVec3, radius_mm: f64, found: &mut Vec<u32>) {
        found.clear();
        let point = parry(centre.as_vec3());
        let half = Vector::splat((radius_mm as f32).next_up());
        let around = Aabb::new(point - half, point + half);
        found.extend(self.bvh.intersect_aabb(&around).filter(|&face| {
            let projection = triangle(mesh, face).project_local_point(point, true);
            centre.distance(double(projection.point)) <= radius_mm
        }));
    }
}

/// The tree of one mesh, `None` until it is built.
type Slot = Arc<Mutex<Option<Arc<SurfaceTree>>>>;

/// One tree for each mesh, kept while the mesh lives.
#[derive(Debug, Default)]
pub struct SurfaceCache {
    /// By the address of the mesh, which no other mesh takes while the `Weak` holds it.
    meshes: Mutex<HashMap<usize, (Weak<Mesh>, Slot)>>,
}

impl SurfaceCache {
    /// The tree of `mesh`, built on the first call. A call that comes while another builds it
    /// waits for that build, and builds the tree itself if that one was cancelled.
    pub fn of(&self, mesh: &Arc<Mesh>, task: &TaskContext) -> Result<Arc<SurfaceTree>, Cancelled> {
        let slot = {
            let mut meshes = self.meshes.lock().unwrap_or_else(PoisonError::into_inner);
            meshes.retain(|_, (mesh, _)| mesh.strong_count() > 0);
            let entry = meshes
                .entry(Arc::as_ptr(mesh).addr())
                .or_insert_with(|| (Arc::downgrade(mesh), Slot::default()));
            Arc::clone(&entry.1)
        };
        // Held over the build, so that one mesh is built once.
        let mut tree = slot.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tree) = &*tree {
            return Ok(Arc::clone(tree));
        }
        let built = Arc::new(SurfaceTree::new(mesh, task)?);
        Ok(Arc::clone(tree.insert(built)))
    }
}

/// The unit normal of triangle `face` by the order of its corners, or `None` where it has no
/// area.
fn normal(mesh: &Mesh, face: usize) -> Option<DVec3> {
    let [a, b, c] = mesh.corners(face).map(|corner| corner.as_dvec3());
    (b - a).cross(c - a).try_normalize()
}

fn triangle(mesh: &Mesh, face: u32) -> Triangle {
    let [a, b, c] = mesh.corners(face as usize).map(parry);
    Triangle::new(a, b, c)
}

/// A point as `parry3d` takes it: its maths types come from another `glam` release.
pub(crate) fn parry(point: Vec3) -> Vector {
    Vector::from_array(point.to_array())
}

fn double(point: Vector) -> DVec3 {
    Vec3::from_array(point.to_array()).as_dvec3()
}
