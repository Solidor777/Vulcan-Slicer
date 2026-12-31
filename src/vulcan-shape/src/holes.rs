// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Drain holes, and the plugs that close them.
//!
//! A hole is a prism that is taken away from the whole model, so one boolean cuts the wall and
//! whatever pattern stands behind it. A pattern is also cleared round the inner end of a hole that
//! it blocks. A hole is worked out in sized coordinates, the imported ones
//! times `size`, so that its width, its depth and the gap of its plug are millimetres of the
//! model as it stands.

use glam::DVec3;
use vulcan_geom::anchor::Surface;
use vulcan_geom::repair::Shells;
use vulcan_geom::surface::SurfaceTree;
use vulcan_geom::{Mesh, Spot};
use vulcan_task::{Cancelled, TaskContext};

use crate::solid::{Solid, sort_shells};
use crate::{FaceFrom, Piece, PieceKind, ShapeError};

#[cfg(test)]
mod tests;

vulcan_prof::group!(HOLES, "holes");

/// How much narrower than its hole a plug is on each side, mm: a slip fit on a resin printed to
/// size.
pub const PLUG_GAP_MM: f64 = 0.15;

/// The sides of a round hole. A 3 mm hole is then within 2 micrometres of round.
const ROUND_SIDES: u32 = 64;

/// How far past the wall of the cavity a hole ends, and how far inside the plane of its mouth the
/// rays that measure how the surface rises start, mm. A cap lying exactly on a wall could leave a
/// film of it.
const PAST_MM: f64 = 0.05;

/// How many widths past the wall met in the middle a hole goes at most to open its whole width.
const DEEPER_WIDTHS: f64 = 3.0;

/// The steps in which the room cleared behind a hole grows until it reaches open space, mm.
const CLEAR_STEP_MM: f64 = 0.2;

/// The points round the rim of that room that are looked at for open space.
const CLEAR_POINTS: u32 = 16;

/// The tags of the solids.
const BODIES: u32 = 0;
const DRILLS: u32 = 1;
const HOLLOWS: u32 = 2;
const PATTERNS: u32 = 3;
const CLEARINGS: u32 = 4;

/// One drain hole.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hole {
    /// The middle of its mouth, on the surface of the model, in imported coordinates.
    pub spot: Spot,
    /// The diameter of the circle its outline lies on, mm.
    pub width_mm: f64,
    /// The sides of its outline, at least 3, or `None` for a round hole.
    pub sides: Option<u32>,
    /// Whether a plug is made for it.
    pub plug: bool,
}

/// The body a hole takes away.
#[derive(Debug, Clone, PartialEq)]
pub struct Drill {
    /// A closed prism facing outwards, in imported coordinates.
    pub mesh: Mesh,
    /// How far past the spot its inner end lies, mm.
    pub depth_mm: f64,
}

/// A model with its holes.
#[derive(Debug, Clone, PartialEq)]
pub struct Drilled {
    /// The part and the cavities that are left.
    pub pieces: Vec<Piece>,
    /// The plugs, each a part of its own, in the order of their holes.
    pub plugs: Vec<Piece>,
}

/// The line a hole is drilled along, in sized coordinates.
#[derive(Debug, Clone, Copy)]
struct Axis {
    at: DVec3,
    /// Length 1, into the model.
    into: DVec3,
}

impl Axis {
    fn of(spot: &Spot, size: DVec3) -> Axis {
        Axis {
            at: spot.at * size,
            // The way a surface faces is scaled by the inverse of the size.
            into: -(spot.facing / size).normalize(),
        }
    }

    /// How far past the spot `point` lies, mm.
    fn depth(self, point: DVec3) -> f64 {
        (point - self.at).dot(self.into)
    }
}

/// The body that `hole` takes away from a model with the outside `part`, whose outer and inner
/// walls together are `walls`, or `None` where the hole meets no cavity.
///
/// It goes straight in through the first wall that has a hollow space behind it, a closed cavity
/// or one that is open already, and on until rays at its rim have come through too, so that its
/// whole width is open. It starts one width outside the surface, further
/// where the surface rises around its mouth.
pub fn drill(hole: &Hole, part: &Surface<'_>, walls: &Surface<'_>, size: DVec3) -> Option<Drill> {
    vulcan_prof::scope!(HOLES, "shape.drill");
    let axis = Axis::of(&hole.spot, size);
    let radius = hole.width_mm / 2.0;
    let corners = outline(axis.into, hole.sides);
    // The corners of the outline and the middles of its sides.
    let rim: Vec<DVec3> = corners
        .iter()
        .zip(corners.iter().cycle().skip(1))
        .flat_map(|(&corner, &next)| [corner * radius, (corner + next) * 0.5 * radius])
        .collect();

    let wall = |from| through_wall(walls, size, from, axis.into);
    let middle = wall(axis.at)?;
    let furthest = middle + DEEPER_WIDTHS * hole.width_mm;
    // The next wall the drill would meet on its axis. A ray of the rim that comes out past it has
    // run along the floor or the ceiling of the hollow, not through the wall of the hole.
    let behind = middle + PAST_MM;
    let across = first_hit(walls, size, axis.at + axis.into * behind, axis.into)
        .map_or(f64::INFINITY, |(distance, _)| behind + distance);
    let depth = rim
        .iter()
        .filter_map(|&offset| wall(axis.at + offset))
        .filter(|&hit| hit < across)
        .fold(middle, |depth, hit| depth.max(hit.min(furthest)))
        + PAST_MM;

    // A ray from just inside the plane of the mouth that leaves the material outwards has found
    // the surface standing over the rim.
    let rise = rim
        .iter()
        .filter_map(|&offset| {
            let from = axis.at + offset + axis.into * PAST_MM;
            let (distance, faces) = first_hit(part, size, from, -axis.into)?;
            let rise = distance - PAST_MM;
            (faces.dot(axis.into) < 0.0 && rise <= depth).then_some(rise)
        })
        .fold(0.0, f64::max);

    let start = axis.at - axis.into * (hole.width_mm + rise);
    let end = axis.at + axis.into * depth;
    Some(Drill {
        mesh: prism(start, end, &corners, radius, size),
        depth_mm: depth,
    })
}

/// How far from `from` the way along `into` comes out of the material of `walls` into a hollow
/// space, mm, or `None` where the first wall on it has none behind it. The faces of `walls` face
/// out of the material.
///
/// The place behind the wall is hollow when the model has material on both sides of it on a line
/// through it: along the drill, where the wall it came through is one side, or across. A closed
/// cavity passes, and so does an open one, such as a cup drilled through its floor towards its
/// mouth, while no line through a place outside a convex solid meets it on both sides.
fn through_wall(walls: &Surface<'_>, size: DVec3, from: DVec3, into: DVec3) -> Option<f64> {
    let mut passed = 0.0;
    loop {
        let (distance, faces) = first_hit(walls, size, from + into * passed, into)?;
        passed += distance;
        if faces.dot(into) > 0.0 {
            break;
        }
        passed += PAST_MM;
    }
    let behind = from + into * (passed + PAST_MM);
    hollow(walls, size, behind, into).then_some(passed)
}

/// Whether the model has material on both sides of `point`, a place outside its material, on the
/// line along `into` behind it or on a line across.
fn hollow(walls: &Surface<'_>, size: DVec3, point: DVec3, into: DVec3) -> bool {
    let meets = |way| first_hit(walls, size, point, way).is_some();
    let across = outline(into, Some(4));
    meets(into) || (meets(across[0]) && meets(across[2])) || (meets(across[1]) && meets(across[3]))
}

/// The model whose bodies are `bodies`, its parts, cavities and infill, with `drills` taken away,
/// and the plugs of the holes that ask for one. Each body says whether it is a pattern. Where a
/// pattern stands so that resin could not leave through the whole width of a hole, it is cleared
/// round the inner end of that hole, and nothing else is.
///
/// A plug is what of the model lies inside its drill made narrower by [`PLUG_GAP_MM`] on each
/// side, without what lies in a cavity: the model's own surface closes it on the outside and the
/// wall of the cavity on the inside. A hole too narrow to leave anything after the gap has none.
///
/// In [`FaceFrom::solid`] 0 stands for the bodies and 1 for the drills, whose
/// [`FaceFrom::body`] is the index in `drills`. A face of a cleared place has another number.
pub fn drill_all(
    bodies: &[(&Mesh, bool)],
    drills: &[(Hole, Drill)],
    size: DVec3,
    task: &TaskContext,
) -> Result<Drilled, ShapeError> {
    vulcan_prof::scope!(HOLES, "shape.holes");
    // The index in `bodies` of each wall and of each pattern.
    let (patterns, walls): (Vec<u32>, Vec<u32>) =
        (0..bodies.len() as u32).partition(|&body| bodies[body as usize].1);
    let meshes_of = |indices: &[u32]| -> Vec<&Mesh> {
        indices
            .iter()
            .map(|&body| bodies[body as usize].0)
            .collect()
    };
    let wall_meshes = meshes_of(&walls);
    let mut solid = Solid::of(BODIES, &wall_meshes, task)?;
    if !patterns.is_empty() {
        let pattern = Solid::of(PATTERNS, &meshes_of(&patterns), task)?;
        let pattern = cleared(pattern, &solid, drills, size, task)?;
        solid = solid.join(&pattern, task)?;
    }
    // The faces name their bodies by their places in `bodies`.
    let renamed = |from: &mut [Option<FaceFrom>]| {
        for from in from.iter_mut().flatten() {
            let indices = match from.solid {
                BODIES => &walls,
                PATTERNS => &patterns,
                _ => continue,
            };
            from.solid = BODIES;
            from.body = indices[from.body as usize];
        }
    };

    let meshes: Vec<&Mesh> = drills.iter().map(|(_, drill)| &drill.mesh).collect();
    let mut pieces = solid
        .subtract(&Solid::of(DRILLS, &meshes, task)?, task)?
        .pieces(task)?;
    for piece in &mut pieces {
        renamed(&mut piece.from);
    }

    let mut plugs = Vec::new();
    if drills.iter().any(|(hole, _)| hole.plug) {
        let hollows = Hollows::of(&wall_meshes, task)?;
        for (index, (hole, drill)) in (0..).zip(drills) {
            if hole.plug
                && let Some(mut plug) = plug(&solid, hollows.as_ref(), hole, drill, size, task)?
            {
                renamed(&mut plug.from);
                for from in plug.from.iter_mut().flatten() {
                    if from.solid == DRILLS {
                        from.body = index;
                    }
                }
                plugs.push(plug);
            }
        }
    }
    Ok(Drilled { pieces, plugs })
}

/// `pattern` without the room behind each of `drills` that it blocks in the model with the walls
/// `walls`.
fn cleared(
    pattern: Solid,
    walls: &Solid,
    drills: &[(Hole, Drill)],
    size: DVec3,
    task: &TaskContext,
) -> Result<Solid, ShapeError> {
    let (wall_mesh, _) = walls.mesh();
    let (pattern_mesh, _) = pattern.mesh();
    let wall_tree = SurfaceTree::new(&wall_mesh, task)?;
    let pattern_tree = SurfaceTree::new(&pattern_mesh, task)?;
    let surface = |mesh, tree| Surface { mesh, tree };
    let walls = surface(&wall_mesh, &wall_tree);
    let patterns = surface(&pattern_mesh, &pattern_tree);
    let rooms: Vec<Mesh> = drills
        .iter()
        .filter_map(|(hole, drill)| room(hole, drill, &walls, &patterns, size))
        .collect();
    if rooms.is_empty() {
        return Ok(pattern);
    }
    let rooms: Vec<&Mesh> = rooms.iter().collect();
    pattern.subtract(&Solid::of(CLEARINGS, &rooms, task)?, task)
}

/// The room to clear in `pattern` behind a hole, or `None` where the pattern leaves the whole width
/// of its inner end open and stands nowhere within half that width past it.
///
/// It is a cylinder round the line of the hole that starts at its mouth. It grows, wider and deeper
/// alike, until a point round its far end or in the middle of it lies in open space, and then by
/// the width of the hole, so that the way into the cells beside it is as wide as the hole. The
/// thickness of the pattern need not be known for this.
fn room(
    hole: &Hole,
    drill: &Drill,
    walls: &Surface<'_>,
    pattern: &Surface<'_>,
    size: DVec3,
) -> Option<Mesh> {
    let axis = Axis::of(&hole.spot, size);
    let radius = hole.width_mm / 2.0;
    // The faces of a surface look out of its material.
    let inside = |surface: &Surface<'_>, point| {
        first_hit(surface, size, point, axis.into)
            .is_some_and(|(_, faces)| faces.dot(axis.into) > 0.0)
    };
    let open = |point| {
        !inside(walls, point) && !inside(pattern, point) && hollow(walls, size, point, axis.into)
    };
    let rim = outline(axis.into, Some(CLEAR_POINTS));
    let ring = |more: f64| {
        let end = axis.at + axis.into * (drill.depth_mm + more);
        let round = rim.iter().map(move |&out| end + out * (radius + more));
        std::iter::once(end).chain(round)
    };
    // A wall of the pattern just past the end leaves resin only a slit to the whole hole.
    let clear = |point| {
        open(point)
            && first_hit(pattern, size, point, axis.into).is_none_or(|(past, _)| past > radius)
    };
    if ring(0.0).all(clear) {
        return None;
    }
    let reach = (walls.mesh.bounds()?.size() * size).length();
    let found = (1..)
        .map(|step| f64::from(step) * CLEAR_STEP_MM)
        .take_while(|&more| more < reach)
        .find(|&more| ring(more).any(open))?;
    let more = found + hole.width_mm;
    Some(prism(
        axis.at,
        axis.at + axis.into * (drill.depth_mm + more),
        &outline(axis.into, None),
        radius + more,
        size,
    ))
}

/// The empty space inside the cavity shells of a model, as a solid.
struct Hollows {
    solid: Solid,
    /// For each face of the mesh the solid was made of, where it came from in the bodies.
    from: Vec<Option<FaceFrom>>,
}

impl Hollows {
    /// The hollows of `bodies`, `None` where they have no cavity shell.
    fn of(bodies: &[&Mesh], task: &TaskContext) -> Result<Option<Hollows>, ShapeError> {
        let mut all = Mesh::default();
        let mut from = Vec::new();
        for (body, mesh) in (0..).zip(bodies) {
            let base = all.vertices.len() as u32;
            all.vertices.extend_from_slice(&mesh.vertices);
            let moved = mesh
                .faces
                .iter()
                .map(|face| face.map(|corner| base + corner));
            all.faces.extend(moved);
            from.extend((0..mesh.faces.len() as u32).map(|face| {
                Some(FaceFrom {
                    solid: BODIES,
                    body,
                    face,
                })
            }));
        }
        let pieces = sort_shells(all, from, task)?;
        let Some(mut cavity) = pieces.into_iter().find(|p| p.kind == PieceKind::Cavity) else {
            return Ok(None);
        };
        // A solid is made of shells that face outwards.
        for face in &mut cavity.mesh.faces {
            face.swap(1, 2);
        }
        Ok(Some(Hollows {
            solid: Solid::of(HOLLOWS, &[&cavity.mesh], task)?,
            from: cavity.from,
        }))
    }
}

/// The plug of one hole, `None` where the gap leaves nothing of it.
fn plug(
    model: &Solid,
    hollows: Option<&Hollows>,
    hole: &Hole,
    drill: &Drill,
    size: DVec3,
    task: &TaskContext,
) -> Result<Option<Piece>, ShapeError> {
    let axis = Axis::of(&hole.spot, size);
    let corners = outline(axis.into, hole.sides);
    // The sides of a polygon move in by the gap, so its corners move further than that.
    let half_side = std::f64::consts::PI / corners.len() as f64;
    let radius = hole.width_mm / 2.0 - PLUG_GAP_MM / half_side.cos();
    if radius <= 0.0 {
        return Ok(None);
    }
    let start = drill
        .mesh
        .vertices
        .iter()
        .map(|&corner| axis.depth(corner.as_dvec3() * size))
        .fold(0.0, f64::min);
    let narrow = prism(
        axis.at + axis.into * start,
        axis.at + axis.into * drill.depth_mm,
        &corners,
        radius,
        size,
    );
    let mut solid = model.intersect(&Solid::of_closed(DRILLS, &narrow, task)?, task)?;
    if let Some(hollows) = hollows {
        solid = solid.subtract(&hollows.solid, task)?;
    }
    if solid.is_empty() {
        return Ok(None);
    }
    let (mesh, mut from) = solid.mesh();
    if let Some(hollows) = hollows {
        for entry in &mut from {
            if let Some(cut) = entry.filter(|from| from.solid == HOLLOWS) {
                *entry = hollows.from[cut.face as usize];
            }
        }
    }
    Ok(Some(at_mouth(&mesh, &from, axis, size, task)?))
}

/// The shell of a plug that reaches furthest out. A drill that crosses a thin cavity also meets
/// material behind it, which is no part of the plug.
fn at_mouth(
    mesh: &Mesh,
    from: &[Option<FaceFrom>],
    axis: Axis,
    size: DVec3,
    task: &TaskContext,
) -> Result<Piece, Cancelled> {
    let shells = Shells::of(mesh, task)?;
    let depth = |corner: u32| axis.depth(mesh.vertices[corner as usize].as_dvec3() * size);
    let outermost = mesh
        .faces
        .iter()
        .zip(&shells.of_face)
        .flat_map(|(face, &shell)| face.map(|corner| (depth(corner), shell)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, shell)| shell);

    let mut number = vec![u32::MAX; mesh.vertices.len()];
    let mut kept = Mesh::default();
    let mut origins = Vec::new();
    let mut kept_from = Vec::new();
    for (face, corners) in mesh.faces.iter().enumerate() {
        if Some(shells.of_face[face]) != outermost {
            continue;
        }
        kept.faces.push(corners.map(|corner| {
            let new = &mut number[corner as usize];
            if *new == u32::MAX {
                *new = kept.vertices.len() as u32;
                kept.vertices.push(mesh.vertices[corner as usize]);
            }
            *new
        }));
        origins.push(mesh.origin(face));
        kept_from.push(from[face]);
    }
    Ok(Piece {
        kind: PieceKind::Part,
        mesh: kept.with_origins(origins),
        from: kept_from,
    })
}

/// The first point of `surface` on the way from `from` along `direction`, both in sized
/// coordinates: how far it is, mm, and the way the surface faces there, of any length.
fn first_hit(
    surface: &Surface<'_>,
    size: DVec3,
    from: DVec3,
    direction: DVec3,
) -> Option<(f64, DVec3)> {
    // A straight line stays one under a scale, which changes only the lengths along it.
    let imported = direction / size;
    let hit = surface
        .tree
        .first_hit(surface.mesh, from / size, imported, f64::INFINITY)?;
    Some((hit.distance_mm / imported.length(), hit.normal / size))
}

/// The unit offsets from the axis to the corners of a hole's outline, turning about `into`. The
/// first is level.
fn outline(into: DVec3, sides: Option<u32>) -> Vec<DVec3> {
    let aside = if into.z.abs() < 0.9 {
        DVec3::Z
    } else {
        DVec3::X
    };
    let first = into.cross(aside).normalize();
    let across = into.cross(first);
    let sides = sides.unwrap_or(ROUND_SIDES);
    (0..sides)
        .map(|side| {
            let (sin, cos) = (std::f64::consts::TAU * f64::from(side) / f64::from(sides)).sin_cos();
            first * cos + across * sin
        })
        .collect()
}

/// The closed prism from `start` to `end`, in sized coordinates, whose `corners` turn about the
/// way from the one to the other. It faces outwards and is returned in imported coordinates.
fn prism(start: DVec3, end: DVec3, corners: &[DVec3], radius: f64, size: DVec3) -> Mesh {
    let sides = corners.len() as u32;
    let vertices = [start, end]
        .into_iter()
        .flat_map(|middle| corners.iter().map(move |&corner| middle + corner * radius))
        .chain([start, end])
        .map(|point| (point / size).as_vec3())
        .collect();
    let faces = (0..sides)
        .flat_map(|side| {
            let next = (side + 1) % sides;
            [
                [side, next, sides + next],
                [side, sides + next, sides + side],
                [2 * sides, next, side],
                [2 * sides + 1, sides + side, sides + next],
            ]
        })
        .collect();
    Mesh::new(vertices, faces)
}
