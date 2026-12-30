// SPDX-License-Identifier: AGPL-3.0-only
//! Whether fins hold what they claim, read from the cuts of the model and the supports: model and
//! supports are cut apart, layer by layer, on square cells, and the areas are followed up from the
//! plate.

use std::sync::Arc;

use glam::{DAffine3, DVec2, Vec2, Vec3};
use vulcan_geom::Mesh;
use vulcan_geom::outlines::{CutPlan, Outlines, PlateSpot, SolidToCut};
use vulcan_support::SupportSet;
use vulcan_support::find::Sheet;
use vulcan_support::fins::{self, Fin};
use vulcan_support::placed::ModelParts;
use vulcan_task::{Cancelled, TaskContext};

/// The side of a cell of a cut, millimetres.
const CELL_MM: f32 = 0.05;

/// The share of the spacing within which a contact holds a place.
const HELD_WITHIN: f32 = 0.75;

/// How far in plan from a contact the support that touches the model there is looked for,
/// millimetres: a little more than the radius of the widest tip of the starting types.
const NEAR_MM: f32 = 0.25;

/// How far above and below a contact, beyond the gap, the support that touches the model there is
/// looked for, millimetres.
const HEIGHT_REACH_MM: f32 = 0.3;

/// How many layers one worker reads in one go.
const LAYERS_AT_ONCE: usize = 8;

/// What the check found. Places are millimetres in plate coordinates.
pub struct Held {
    /// The cells of the sheets that no contact holds although one does without fins.
    pub unheld: Vec<Vec3>,
    /// The contacts where no carried support touches the model.
    pub loose_contacts: Vec<Vec3>,
    /// A place in each area that lies over nothing.
    pub in_the_air: Vec<Vec3>,
    /// The least free distance between two walls that are apart, millimetres; infinite when there
    /// are no two walls.
    pub narrowest_mm: f32,
}

/// Checks the supports of `set`, meshed as `supports`, under `model`: `sheets` are the surfaces
/// that are claimed, `without` the supports the same rules give with no fin, `spacing_mm` the
/// spacing of the rules and `layer_mm` the height between cuts.
pub fn check(
    model: &ModelParts,
    sheets: &[Sheet],
    (set, supports): (&SupportSet, &Mesh),
    without: &SupportSet,
    spacing_mm: f32,
    layer_mm: f64,
    task: &TaskContext,
) -> Result<Held, Cancelled> {
    let unreached: Vec<Vec3> = set
        .rules
        .iter()
        .flat_map(|rule| &rule.unreached)
        .map(|place| model.frame.transform_point3(place.spot.at).as_vec3())
        .collect();
    let within_mm = HELD_WITHIN * spacing_mm;
    let contacts = contacts(set);
    let others = self::contacts(without);
    let held_by = |contacts: &[(Vec3, f32)], cell: Vec3| {
        contacts
            .iter()
            .any(|(at, _)| at.distance(cell) <= within_mm)
    };
    let unheld: Vec<Vec3> = sheets
        .iter()
        .flat_map(Sheet::cells)
        .filter(|&cell| !held_by(&contacts, cell) && held_by(&others, cell))
        .collect();

    let top_mm = model
        .parts
        .iter()
        .flat_map(|(mesh, _, placement, _)| {
            mesh.vertices
                .iter()
                .map(|corner| placement.transform_point3(corner.as_dvec3()).z as f32)
        })
        .chain(supports.vertices.iter().map(|corner| corner.z))
        .fold(0.0, f32::max);
    let heights: Vec<f32> = (0..(f64::from(top_mm) / layer_mm).ceil() as usize)
        .map(|layer| ((layer as f64 + 0.5) * layer_mm) as f32)
        .collect();
    let layers = read_layers(model, supports, &heights, task)?;

    let mut joined = vec![false; contacts.len()];
    let mut in_the_air = Vec::new();
    let mut below: (Vec<Span>, Vec<bool>) = Default::default();
    for (number, (layer, &z)) in layers.into_iter().zip(&heights).enumerate() {
        task.check()?;
        let Layer {
            model,
            supports,
            both,
        } = layer;
        let roots = areas(&both);
        let mut over = vec![false; both.len()];
        let mut carried = vec![number == 0; both.len()];
        for (span, &root) in both.iter().zip(&roots) {
            for under in touching(&below.0, span.row, span.x0, span.x1) {
                over[root] = true;
                carried[root] |= below.1[under];
            }
        }
        if number > 0 {
            let mut starts: Vec<(usize, usize)> = roots
                .iter()
                .enumerate()
                .filter(|&(_, &root)| !over[root])
                .map(|(at, &root)| (root, at))
                .collect();
            starts.sort_unstable();
            for area in starts.chunk_by(|a, b| a.0 == b.0) {
                let told = area.iter().any(|&(_, at)| {
                    unreached
                        .iter()
                        .any(|&one| both[at].nearest(one, z).distance(one) <= spacing_mm)
                });
                if !told {
                    let span = both[area[0].1];
                    in_the_air.push(cell_centre((span.x0 + span.x1) / 2, span.row).extend(z));
                }
            }
        }
        for (&(at, gap_mm), joined) in contacts.iter().zip(&mut joined) {
            if *joined || (z - at.z).abs() > gap_mm + HEIGHT_REACH_MM {
                continue;
            }
            *joined = touches(&model, &supports, at.truncate(), |row, x| {
                touching(&both, row, x, x + 1).any(|span| carried[roots[span]])
            });
        }
        let kept = roots.iter().map(|&root| carried[root]).collect();
        below = (both, kept);
    }

    Ok(Held {
        unheld,
        loose_contacts: contacts
            .iter()
            .zip(joined)
            .filter(|(_, joined)| !joined)
            .map(|(&(at, _), _)| at)
            .collect(),
        in_the_air,
        narrowest_mm: narrowest_mm(set, supports, &heights, task)?,
    })
}

/// Every place a tip or a fin of `set` holds the model, with the gap of its type.
fn contacts(set: &SupportSet) -> Vec<(Vec3, f32)> {
    let gap = |group: u16| set.groups[usize::from(group)].size.gap_mm;
    let mut contacts = Vec::new();
    for tree in &set.trees {
        for (node, at) in tree.nodes().iter().enumerate() {
            if at.point.is_some() {
                contacts.push((at.position, gap(tree.head_group(node))));
            }
        }
    }
    for fin in &set.fins {
        contacts.extend(fins::contacts(fin).map(|at| (at, gap(fin.group))));
    }
    contacts
}

/// The cells `x0..x1` of the row `row`; cells are counted from the plate's origin.
#[derive(Debug, Clone, Copy)]
struct Span {
    row: i32,
    x0: i32,
    x1: i32,
}

impl Span {
    /// The middle of its cell nearest to `at` seen from above, at height `z`.
    fn nearest(self, at: Vec3, z: f32) -> Vec3 {
        let column = ((at.x / CELL_MM).floor() as i32).clamp(self.x0, self.x1 - 1);
        cell_centre(column, self.row).extend(z)
    }
}

fn cell_centre(column: i32, row: i32) -> Vec2 {
    Vec2::new(column as f32 + 0.5, row as f32 + 0.5) * CELL_MM
}

/// The first cell whose middle is not before `at` millimetres.
fn first_from(at: f32) -> i32 {
    (at / CELL_MM - 0.5).ceil() as i32
}

/// The cells of one layer: of the model, of the supports and of the two together. Each list is
/// sorted by row and column, and its spans neither overlap nor touch.
struct Layer {
    model: Vec<Span>,
    supports: Vec<Span>,
    both: Vec<Span>,
}

/// `spans` sorted, those of a row that overlap or touch made one.
fn merged(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_unstable_by_key(|span| (span.row, span.x0));
    let mut merged: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans {
        match merged.last_mut() {
            Some(last) if last.row == span.row && span.x0 <= last.x1 => {
                last.x1 = last.x1.max(span.x1);
            }
            _ => merged.push(span),
        }
    }
    merged
}

/// The cells whose middle the rings of `outlines` wind round more than zero times.
fn fill(outlines: &Outlines) -> Vec<Span> {
    let mut crossings: Vec<(i32, f32, i32)> = Vec::new();
    for [a, b] in sides(outlines) {
        // With the solid on the left, a ring goes down where a row enters it.
        let way = if b.y < a.y { 1 } else { -1 };
        for row in first_from(a.y.min(b.y))..first_from(a.y.max(b.y)) {
            let y = (row as f32 + 0.5) * CELL_MM;
            let x = a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y));
            crossings.push((row, x, way));
        }
    }
    crossings.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut spans = Vec::new();
    let (mut winding, mut from) = (0, 0.0);
    for (row, x, way) in crossings {
        let before = winding;
        winding += way;
        if before <= 0 && winding > 0 {
            from = x;
        } else if before > 0 && winding <= 0 {
            let (x0, x1) = (first_from(from), first_from(x));
            if x1 > x0 {
                spans.push(Span { row, x0, x1 });
            }
        }
    }
    merged(spans)
}

/// The sides of every ring of `outlines`.
fn sides(outlines: &Outlines) -> Vec<[Vec2; 2]> {
    let mut sides = Vec::with_capacity(outlines.points.len());
    let mut start = 0;
    for &end in &outlines.ring_ends {
        let ring = &outlines.points[start..end as usize];
        start = end as usize;
        sides.extend((0..ring.len()).map(|at| [ring[at], ring[(at + 1) % ring.len()]]));
    }
    sides
}

/// The indices of the spans of `spans` that have a cell among `x0..x1` of the row `row`.
fn touching(spans: &[Span], row: i32, x0: i32, x1: i32) -> impl Iterator<Item = usize> + '_ {
    let first = spans.partition_point(|span| (span.row, span.x1) <= (row, x0));
    (first..spans.len()).take_while(move |&at| spans[at].row == row && spans[at].x0 < x1)
}

/// For each of `spans` one span that names its joined area: those that share a side of a cell.
fn areas(spans: &[Span]) -> Vec<usize> {
    let mut parents: Vec<usize> = (0..spans.len()).collect();
    for (at, span) in spans.iter().enumerate() {
        for under in touching(spans, span.row - 1, span.x0, span.x1) {
            join(&mut parents, at, under);
        }
    }
    (0..spans.len()).map(|at| top(&mut parents, at)).collect()
}

fn top(parents: &mut [usize], mut at: usize) -> usize {
    while parents[at] != at {
        parents[at] = parents[parents[at]];
        at = parents[at];
    }
    at
}

fn join(parents: &mut [usize], a: usize, b: usize) {
    let (a, b) = (top(parents, a), top(parents, b));
    parents[a] = b;
}

/// Whether a cell of `supports` near `at` lies on or beside a cell of `model` and `carried` says
/// that its area is carried.
fn touches(
    model: &[Span],
    supports: &[Span],
    at: Vec2,
    carried: impl Fn(i32, i32) -> bool,
) -> bool {
    let near = first_from(at.x - NEAR_MM)..first_from(at.x + NEAR_MM);
    (first_from(at.y - NEAR_MM)..first_from(at.y + NEAR_MM)).any(|row| {
        touching(supports, row, near.start, near.end).any(|one| {
            let span = supports[one];
            let (x0, x1) = (span.x0.max(near.start), span.x1.min(near.end));
            let beside = touching(model, row, x0 - 1, x1 + 1).next().is_some()
                || [row - 1, row + 1]
                    .into_iter()
                    .any(|other| touching(model, other, x0, x1).next().is_some());
            beside && carried(row, x0)
        })
    })
}

/// Cuts, ready to be asked for, through each mesh of `solids`, placed by its matrix, at `heights`.
fn cuts(
    solids: impl Iterator<Item = (Arc<Mesh>, DAffine3)>,
    heights: &[f32],
    task: &TaskContext,
) -> Result<CutPlan, Cancelled> {
    let solids = solids
        .map(|(mesh, shape)| SolidToCut {
            mesh,
            shape,
            places: vec![PlateSpot {
                turn: 0.0,
                shift: DVec2::ZERO,
            }],
            skin: None,
        })
        .collect();
    CutPlan::new(solids, heights, task)
}

/// The cells of model and supports at each of `heights`.
fn read_layers(
    model: &ModelParts,
    supports: &Mesh,
    heights: &[f32],
    task: &TaskContext,
) -> Result<Vec<Layer>, Cancelled> {
    let parts = model
        .parts
        .iter()
        .map(|(mesh, _, placement, _)| (Arc::clone(mesh), *placement));
    let model = cuts(parts, heights, task)?;
    let supports = std::iter::once((Arc::new(supports.clone()), DAffine3::IDENTITY));
    let supports = cuts(supports, heights, task)?;
    let numbers: Vec<usize> = (0..heights.len()).collect();
    let chunks = task.map_chunks(&numbers, LAYERS_AT_ONCE, |_, numbers| {
        numbers
            .iter()
            .map(|&number| {
                let model = fill(&model.outlines(number));
                let supports = fill(&supports.outlines(number));
                let both = merged(model.iter().chain(&supports).copied().collect());
                Layer {
                    model,
                    supports,
                    both,
                }
            })
            .collect::<Vec<_>>()
    })?;
    Ok(chunks.into_iter().flatten().collect())
}

/// The faces of `supports` that make the wall of each piece of each fin of `set`. A fin's faces
/// are closed shells; each belongs to the piece whose edge a corner of it comes nearest to, the
/// tines to the wall they stand on.
fn piece_meshes(set: &SupportSet, supports: &Mesh) -> Vec<Vec<Mesh>> {
    let mut start = set.tree_ends.last().copied().unwrap_or(0) as usize;
    set.fins
        .iter()
        .zip(&set.fin_ends)
        .map(|(fin, &end)| {
            let faces = &supports.faces[start..end as usize];
            start = end as usize;
            let mut parents: Vec<usize> = (0..supports.vertices.len()).collect();
            for face in faces {
                join(&mut parents, face[0] as usize, face[1] as usize);
                join(&mut parents, face[0] as usize, face[2] as usize);
            }
            let mut shells: Vec<(usize, [u32; 3])> = faces
                .iter()
                .map(|face| (top(&mut parents, face[0] as usize), *face))
                .collect();
            shells.sort_by_key(|&(shell, _)| shell);
            let mut pieces = vec![Vec::new(); fin.pieces.len()];
            for shell in shells.chunk_by(|a, b| a.0 == b.0) {
                let far = |piece: &fins::Piece| {
                    shell
                        .iter()
                        .flat_map(|(_, face)| face)
                        .flat_map(|&corner| {
                            let at = supports.vertices[corner as usize].truncate();
                            piece
                                .stations
                                .iter()
                                .map(move |station| station.top.truncate().distance(at))
                        })
                        .fold(f32::INFINITY, f32::min)
                };
                let (piece, _) = fin
                    .pieces
                    .iter()
                    .map(far)
                    .enumerate()
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .expect("a fin with faces has a piece");
                pieces[piece].extend(shell.iter().map(|&(_, face)| face));
            }
            pieces
                .into_iter()
                .map(|faces| Mesh::new(supports.vertices.clone(), faces))
                .collect()
        })
        .collect()
}

/// One piece of a fin, cut on its own.
struct WallPiece<'a> {
    fin: &'a Fin,
    piece: usize,
    /// The height the foot of the fin reaches to, millimetres.
    foot_mm: f32,
    cuts: CutPlan,
}

/// The sides of the rings of one cut through a piece and the box round them.
struct Cut {
    sides: Vec<[Vec2; 2]>,
    low: Vec2,
    high: Vec2,
}

impl Cut {
    fn of(sides: Vec<[Vec2; 2]>) -> Option<Cut> {
        let &[first, _] = sides.first()?;
        let (low, high) = sides.iter().fold((first, first), |(low, high), [at, _]| {
            (low.min(*at), high.max(*at))
        });
        Some(Cut { sides, low, high })
    }
}

/// The least free distance between two pieces of wall that are apart, over the layers above the
/// foot, and between the two ends of a piece that comes round towards itself.
fn narrowest_mm(
    set: &SupportSet,
    supports: &Mesh,
    heights: &[f32],
    task: &TaskContext,
) -> Result<f32, Cancelled> {
    let mut pieces = Vec::new();
    for (fin, meshes) in set.fins.iter().zip(piece_meshes(set, supports)) {
        let foot_mm = set.groups[usize::from(fin.group)].size.foot_height_mm;
        for (piece, mesh) in meshes.into_iter().enumerate() {
            let solid = std::iter::once((Arc::new(mesh), DAffine3::IDENTITY));
            pieces.push(WallPiece {
                fin,
                piece,
                foot_mm,
                cuts: cuts(solid, heights, task)?,
            });
        }
    }
    let numbers: Vec<usize> = (0..heights.len()).collect();
    let least = task.map_chunks(&numbers, LAYERS_AT_ONCE, |_, numbers| {
        let mut least = f32::INFINITY;
        for &number in numbers {
            let layer: Vec<Option<Cut>> = pieces
                .iter()
                .map(|piece| {
                    (heights[number] > piece.foot_mm)
                        .then(|| Cut::of(sides(&piece.cuts.outlines(number))))
                        .flatten()
                })
                .collect();
            for (at, one) in layer.iter().enumerate() {
                let Some(one) = one else { continue };
                for two in layer[at + 1..].iter().flatten() {
                    let apart = (two.low - one.high).max(one.low - two.high).max(Vec2::ZERO);
                    if apart.length() < least {
                        lessen(&mut least, &one.sides, &two.sides);
                    }
                }
                let piece = &pieces[at];
                if let Some([first, last]) = ends(&piece.fin.pieces[piece.piece], &one.sides) {
                    lessen(&mut least, &first, &last);
                }
            }
        }
        least
    })?;
    Ok(least.into_iter().fold(f32::INFINITY, f32::min))
}

/// For a piece whose two ends are nearer than half its length, the sides of its cut that lie by
/// the first and by the last quarter of its stations.
fn ends(piece: &fins::Piece, sides: &[[Vec2; 2]]) -> Option<[Vec<[Vec2; 2]>; 2]> {
    let tops: Vec<Vec2> = piece
        .stations
        .iter()
        .map(|station| station.top.truncate())
        .collect();
    let long: f32 = tops.windows(2).map(|pair| pair[0].distance(pair[1])).sum();
    if tops.first()?.distance(*tops.last()?) >= long / 2.0 {
        return None;
    }
    let quarter = tops.len() / 4;
    let mut ends: [Vec<[Vec2; 2]>; 2] = Default::default();
    for &side in sides {
        let middle = (side[0] + side[1]) / 2.0;
        let (near, _) = tops
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.distance(middle).total_cmp(&b.1.distance(middle)))?;
        if near < quarter {
            ends[0].push(side);
        } else if near >= tops.len() - quarter {
            ends[1].push(side);
        }
    }
    Some(ends)
}

/// Lowers `least` to the distance between the two sets of sides, unless they meet.
fn lessen(least: &mut f32, one: &[[Vec2; 2]], two: &[[Vec2; 2]]) {
    let mut nearest = f32::INFINITY;
    for &a in one {
        for &b in two {
            nearest = nearest.min(apart(a, b));
        }
    }
    if nearest > 0.0 {
        *least = least.min(nearest);
    }
}

/// The distance between two straight sides, 0 where they cross.
fn apart([a, b]: [Vec2; 2], [c, d]: [Vec2; 2]) -> f32 {
    let turn = |from: Vec2, to: Vec2, at: Vec2| (to - from).perp_dot(at - from);
    if turn(a, b, c) * turn(a, b, d) < 0.0 && turn(c, d, a) * turn(c, d, b) < 0.0 {
        return 0.0;
    }
    let off = |at: Vec2, from: Vec2, to: Vec2| {
        let way = to - from;
        let share = (at - from).dot(way) / way.length_squared().max(f32::MIN_POSITIVE);
        at.distance(from + way * share.clamp(0.0, 1.0))
    };
    off(a, c, d)
        .min(off(b, c, d))
        .min(off(c, a, b))
        .min(off(d, a, b))
}
