// SPDX-License-Identifier: AGPL-3.0-only
//! The larger cutter drawn from the grid of distances.

use glam::DVec3;
use manifold_csg::{CsgError, Manifold};
use vulcan_geom::surface::SurfaceTree;
use vulcan_geom::{Box3, Mesh};
use vulcan_task::{Cancelled, TaskContext};

use super::{Larger, sized};
use crate::ShapeError;
use crate::distance::DistanceGrid;
use crate::solid::{Solid, refusal};
use crate::stand_off::{Brought, SETTLED_MM, stand_off};

/// The largest cell of the grid, mm. An inner corner of the cutter makes a crease in the larger
/// surface, and a face across it lies further from the cutter the wider it is: with this cell an
/// L-shaped cutter 0.2 mm larger reaches 0.028 mm further, and a model of 23,428 faces with sharp
/// inner corners 0.076 mm, with 0.05 % of its surface more than 0.03 mm further. Cells of 0.075 mm
/// make that model in half the time and the L 0.04 mm further.
const CELL_MM: f64 = 0.05;

/// The cells across the distance that are asked of the grid. Four cells across 0.1 mm need more
/// than 4 GB of memory on a model of 23,428 faces.
const CELLS_ACROSS: f64 = 2.0;

/// The fewest cells across the distance the surface is made at. The grid takes larger cells than
/// asked where [`MOST_CELLS`](crate::distance::MOST_CELLS) makes it, and the surface is then made
/// further out. On a model of 23,428 faces, 200 mm long, asked for 0.1 mm, cells of 0.077 mm (1.3
/// across) brought parts of the surface onto the cutter; at 1.5 across no point of it came nearer
/// than asked.
const LEAST_CELLS_ACROSS: f64 = 1.5;

/// The cells the grid reaches, and the box it is made for, beyond the distance.
const BEYOND_CELLS: f64 = 3.0;

/// How far a face of the surface may lie from the smooth surface through its corners before it is
/// split, mm.
const SPLIT_MM: f64 = 0.001;

/// What the surface keeps beyond the distance, mm, so that rounding corners to `f32` and the parts
/// of a face between the points that are looked at stay outside it. With a quarter of it a model of
/// 23,428 faces made 0.2 mm larger came 0.001 mm too near.
const MARGIN_MM: f64 = 0.002;

/// How far above the distance of a point of the surface the furthest reach may be told, mm.
const TOLD_MM: f64 = 0.001;

/// The corners and faces one piece of a parallel loop takes.
const PIECE: usize = 2048;

/// The model whose bodies are `cutter` made larger by `by_mm`, as [`larger`](super::larger) takes
/// and returns it, for a cutter of any number of faces. The result is closed, and inside `near`, a
/// box in sized coordinates, it keeps `by_mm` from the cutter. Further from `near` than that it
/// stands for nothing. `near` is the box of what is cut, grown by the clearance.
///
/// Where the cells of the grid are too large for `by_mm`, the surface is made at the distance they
/// keep, and [`Larger::over_mm`] counts that too.
///
/// The surface is the one at that distance on a [`DistanceGrid`] (surface nets), which gives its
/// shape, with its faces split where it curves. Then each corner goes to its distance from the
/// triangles of the cutter itself, so that the error of the grid does not count, and where a flat
/// face still passes too near between its corners, they go out by what it lacks. Chosen because
/// the surface of the grid alone came up to 0.022 mm too near and 0.047 mm too far on an L-shaped
/// cutter 0.2 mm larger.
///
/// The distance is checked at the middles of the sides and the centre of each face, not at every
/// point of it. [`Larger::over_mm`] is an upper bound over every point of each face that reaches
/// into `near`.
pub fn from_grid(
    tag: u32,
    cutter: &[&Mesh],
    size: DVec3,
    by_mm: f64,
    near: &Box3,
    task: &TaskContext,
) -> Result<Larger, ShapeError> {
    vulcan_prof::scope!(super::LARGER, "shape.larger.grid");
    task.check()?;
    let cell = (by_mm / CELLS_ACROSS).min(CELL_MM);
    let whole = sized(tag, cutter, size, task)?;
    // The distance the surface is made at. It grows when the cells of the grid ask for more than the
    // reach of the grid holds, and then the grid is made again for it.
    let mut made = by_mm;
    let (cutter, grid, made, reach) = loop {
        let cutter = within(&whole, near, made + BEYOND_CELLS * cell, task)?;
        if cutter.is_empty() {
            return Ok(Larger {
                solid: Solid::of_closed(tag, &cutter, task)?,
                over_mm: 0.0,
            });
        }
        let reach = made + MARGIN_MM + BEYOND_CELLS * cell;
        let grid = DistanceGrid::of(&[&cutter], DVec3::ONE, cell, reach, task)?;
        let kept = kept_mm(by_mm, grid.cell_mm());
        if kept + MARGIN_MM <= reach {
            break (cutter, grid, kept, reach);
        }
        made = kept;
    };
    let mut level = made + MARGIN_MM;
    let mut surface = match split(tag, &grid.surface(level, task)?, task)? {
        Some(fine) => fine,
        // Faces that stay a cell wide pass nearer between the points that are looked at, so they
        // are drawn half a cell further out. On a model of 23,428 faces, 200 mm long, they came up
        // to a fifth of a cell nearer than the distance they were drawn at.
        None => {
            level += grid.cell_mm() / 2.0;
            grid.surface(level, task)?
        }
    };
    drop(grid);

    let tree = SurfaceTree::new(&cutter, task)?;
    // A cell may be larger than asked, so that the grid fits in memory.
    let search = reach.max(2.0 * level);
    let nearest = |point: DVec3| tree.nearest(&cutter, point, search, None, None);
    // No face stands nearer than the level at any of its looked-at points.
    let lack = |distance| level - distance - SETTLED_MM;
    let onto = Brought::Onto { search_mm: search };
    stand_off(&mut surface, &cutter, &tree, level, onto, lack, task)?;

    let over_mm = furthest(
        &surface,
        near,
        |point| nearest(point).map(|hit| (hit.distance_mm, hit.face)),
        task,
    )?;
    Ok(Larger {
        solid: Solid::of_closed(tag, &surface, task)?,
        over_mm: (over_mm - by_mm).max(0.0),
    })
}

/// The distance, mm, the surface is made at to keep `by_mm` with cells of `cell_mm`.
pub(super) fn kept_mm(by_mm: f64, cell_mm: f64) -> f64 {
    by_mm.max(LEAST_CELLS_ACROSS * cell_mm)
}

/// The surface of the part of `solid` that lies within `beyond` of `near`. It holds every point of
/// the cutter that is nearer than `beyond` to a point of `near`.
fn within(solid: &Solid, near: &Box3, beyond: f64, task: &TaskContext) -> Result<Mesh, ShapeError> {
    let min = near.min - DVec3::splat(beyond);
    let size = near.max + DVec3::splat(beyond) - min;
    let cube = Manifold::cube(size.x, size.y, size.z, false).translate(min.x, min.y, min.z);
    let cube = Solid::new(cube, Vec::new(), task)?;
    Ok(solid.intersect(&cube, task)?.mesh().0)
}

/// The closed `surface` with its faces split where it curves. The surface of the grid has faces
/// several cells wide where it is nearly flat, and in an inner corner such a face passes far from
/// the two walls. The library splits along a smooth surface through the corners, so a flat part
/// keeps its wide faces. None where the library cannot split it, because the result would be too
/// large for it.
fn split(tag: u32, surface: &Mesh, task: &TaskContext) -> Result<Option<Mesh>, ShapeError> {
    // Each stage is let go before the next one, which the splitting needs the memory of.
    let smooth = {
        let normals = {
            let solid = Solid::of_closed(tag, surface, task)?;
            // An angle no edge passes, so that the smooth surface goes over all of them.
            solid.manifold.calculate_normals(180.0)
        };
        normals.smooth_by_normals()
    };
    let fine = smooth.refine_to_tolerance(SPLIT_MM);
    drop(smooth);
    match fine.status() {
        Ok(()) => Ok(Some(Solid::new(fine, Vec::new(), task)?.mesh().0)),
        // The type of the status code is not exported, so it is told apart by its name.
        Err(CsgError::ManifoldStatus(code)) if format!("{code:?}") == "ResultTooLarge" => Ok(None),
        Err(error) => Err(refusal(error)),
    }
}

/// An upper bound of the distance from the cutter over the faces of `surface` that reach into
/// `near`, at most [`TOLD_MM`] above the distance of some point of them. `nearest` gives the
/// distance of a point and the face of the cutter it is nearest to.
///
/// Branch and bound (Land and Doig, "An Automatic Method of Solving Discrete Programming
/// Problems", 1960): the distance to one triangle is convex, so where the three corners of a face
/// are nearest to the same face of the cutter, no point between them is further than the furthest
/// corner. The distance to a surface also grows no faster than the way gone, which bounds the
/// other faces; one that may hold more than what is found so far is split in four. Chosen because
/// the furthest of any number of fixed points can tell less than the surface reaches.
fn furthest(
    surface: &Mesh,
    near: &Box3,
    nearest: impl Fn(DVec3) -> Option<(f64, u32)> + Sync,
    task: &TaskContext,
) -> Result<f64, Cancelled> {
    let looked = |point: DVec3| {
        let (distance, face) = nearest(point).unwrap_or((0.0, u32::MAX));
        Looked {
            point,
            distance,
            face,
        }
    };
    let corners = task
        .map_chunks(&surface.vertices, PIECE, |_, vertices| {
            vertices
                .iter()
                .map(|corner| looked(corner.as_dvec3()))
                .collect::<Vec<_>>()
        })?
        .concat();
    let faces: Vec<[Looked; 3]> = surface
        .faces
        .iter()
        .map(|face| face.map(|corner| corners[corner as usize]))
        .filter(|face| {
            let [a, b, c] = face.map(|corner| corner.point);
            a.max(b).max(c).cmpge(near.min).all() && a.min(b).min(c).cmple(near.max).all()
        })
        .collect();
    // The same start for every piece, so that the result does not depend on the workers.
    let found = faces
        .iter()
        .flatten()
        .fold(0.0, |found, corner| corner.distance.max(found));
    let bounds = task.map_chunks(&faces, PIECE, |_, faces| {
        let mut found = found;
        faces
            .iter()
            .map(|&face| bound(face, &mut found, &looked))
            .fold(0.0, f64::max)
    })?;
    Ok(bounds.into_iter().fold(0.0, f64::max))
}

/// A point of the surface with its distance from the cutter and the cutter's face it is nearest to.
#[derive(Clone, Copy)]
struct Looked {
    point: DVec3,
    distance: f64,
    face: u32,
}

/// An upper bound of the distance over one face, for [`furthest`]. `found` is the greatest
/// distance of a point so far.
fn bound(face: [Looked; 3], found: &mut f64, looked: &impl Fn(DVec3) -> Looked) -> f64 {
    let [a, b, c] = face;
    *found = face
        .iter()
        .fold(*found, |found, corner| corner.distance.max(found));
    if a.face == b.face && b.face == c.face {
        return a.distance.max(b.distance).max(c.distance);
    }
    let top = face
        .iter()
        .map(|from| {
            let across = face.map(|to| from.point.distance(to.point));
            from.distance + across[0].max(across[1]).max(across[2])
        })
        .fold(f64::INFINITY, f64::min);
    if top <= *found + TOLD_MM {
        return top;
    }
    let [ab, bc, ca] = [(a, b), (b, c), (c, a)].map(|(p, q)| looked((p.point + q.point) / 2.0));
    [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
        .into_iter()
        .map(|part| bound(part, found, looked))
        .fold(0.0, f64::max)
}
