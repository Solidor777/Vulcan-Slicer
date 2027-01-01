// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
//! The body a print cures, as a mesh with the steps of its layers: each layer's pixels gathered
//! into square cells, and the faces between cured and uncured cells merged into few rectangles.
//!
//! Source: UVtools' `VoxelPreviewMeshBuilder`, translated to work on the runs of cells of a layer
//! in place of a grid of them.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::Vec3;
use vulcan_geom::Mesh;

use crate::raster::LayerRuns;
use crate::repair::PixelRun;

/// The most cells along the longer side of the screen. Source: UVtools (`VoxelPreviewMesh`, the
/// plane of its detailed quality).
const MOST_CELLS: u32 = 2048;
/// The most faces of a body, cells being made coarser until they hold. A face takes two
/// triangles, and one more for most corners of other faces on its sides.
const MOST_FACES: usize = 2_000_000;
/// The least grey of a pixel that counts as cured. Source: UVtools (`VoxelPreviewMeshBuilder`).
const LEAST_GREY: u8 = 128;
/// How far the marks of the layer fixes stand off the body, as a share of a cell, so that they are
/// seen over it.
const MARK_OFF: f32 = 0.1;

/// The cells `x0..x1` of one row. Rows run from the front of the plate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Span {
    row: u32,
    x0: u32,
    x1: u32,
}

/// The screen cut into cells.
#[derive(Debug, Clone, Copy)]
pub struct CellGrid {
    pixels: [u32; 2],
    mirrored: bool,
    /// The pixels along the side of a cell.
    side: u32,
}

impl CellGrid {
    /// The cells of a screen of `pixels`, whose picture is flipped in x when `mirrored`.
    pub fn new(pixels: [u32; 2], mirrored: bool) -> CellGrid {
        CellGrid {
            pixels,
            mirrored,
            side: pixels[0].max(pixels[1]).div_ceil(MOST_CELLS).max(1),
        }
    }

    /// The cells of a layer of pixels `runs`, on which the layer fixes removed `removed` and
    /// added `added`. A cell is cured when any of its pixels is.
    pub fn layer(&self, runs: &LayerRuns, added: &[PixelRun], removed: &[PixelRun]) -> LayerCells {
        let width = self.pixels[0];
        let mut cured = Vec::new();
        let mut at = 0;
        for run in runs.runs() {
            let end = at + u64::from(run.length);
            if run.grey >= LEAST_GREY {
                while at < end {
                    let (row, x0) = (at / u64::from(width), (at % u64::from(width)) as u32);
                    let length = (end - at).min(u64::from(width - x0)) as u32;
                    cured.push(self.span(row as u32, x0, x0 + length));
                    at += u64::from(length);
                }
            }
            at = end;
        }
        let marked = |pixels: &[PixelRun]| {
            let lit = pixels.iter().filter(|run| run.grey >= LEAST_GREY);
            merged(lit.map(|run| self.span(run.row, run.x0, run.x1)).collect())
        };
        let cured = merged(cured);
        let mut removed = without(&marked(removed), &cured);
        removed.shrink_to_fit();
        LayerCells {
            added: marked(added),
            removed,
            cured,
        }
    }

    /// The cells the pixels `x0..x1` of row `row` of the screen lie in.
    fn span(&self, row: u32, x0: u32, x1: u32) -> Span {
        let [across, along] = self.pixels;
        // The plate is seen from above: rows of the screen run from its back.
        let row = along - 1 - row;
        let (x0, x1) = if self.mirrored {
            (across - x1, across - x0)
        } else {
            (x0, x1)
        };
        Span {
            row: row / self.side,
            x0: x0 / self.side,
            x1: x1.div_ceil(self.side),
        }
    }

    /// The width and depth of a cell on a screen whose pixels are `pixel_mm` wide and deep.
    pub fn cell_mm(&self, pixel_mm: [f64; 2]) -> [f64; 2] {
        pixel_mm.map(|pixel| pixel * f64::from(self.side))
    }
}

/// The cells of one layer.
#[derive(Debug, Clone, Default)]
pub struct LayerCells {
    /// What is cured.
    cured: Vec<Span>,
    /// What the layer fixes added.
    added: Vec<Span>,
    /// What the layer fixes removed and nothing else cures.
    removed: Vec<Span>,
}

/// `spans` in order, with those that meet or overlap made one, in no more room than they take:
/// the cells of every layer are held until the body is built.
fn merged(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_unstable();
    let mut out: Vec<Span> = Vec::new();
    for span in spans {
        match out.last_mut() {
            Some(last) if last.row == span.row && span.x0 <= last.x1 => {
                last.x1 = last.x1.max(span.x1);
            }
            _ => out.push(span),
        }
    }
    out.shrink_to_fit();
    out
}

/// The cells of `a` that are not in `b`; both are [`merged`].
fn without(a: &[Span], b: &[Span]) -> Vec<Span> {
    let mut out = Vec::new();
    let mut from = 0;
    for &Span { row, mut x0, x1 } in a {
        while b.get(from).is_some_and(|of| (of.row, of.x1) <= (row, x0)) {
            from += 1;
        }
        for of in b[from..]
            .iter()
            .take_while(|of| of.row == row && of.x0 < x1)
        {
            if of.x0 > x0 {
                out.push(Span { row, x0, x1: of.x0 });
            }
            x0 = of.x1;
        }
        if x0 < x1 {
            out.push(Span { row, x0, x1 });
        }
    }
    out
}

/// `spans` with cells twice as wide and deep.
fn halved(spans: &[Span]) -> Vec<Span> {
    let half = |span: &Span| Span {
        row: span.row / 2,
        x0: span.x0 / 2,
        x1: span.x1.div_ceil(2),
    };
    merged(spans.iter().map(half).collect())
}

/// What a print cures.
#[derive(Debug, Clone)]
pub struct Body {
    /// Everything that is cured, closed; without faces for a print that cures nothing.
    pub cured: Arc<Mesh>,
    /// The part of it the layer fixes added, standing a little off it.
    pub added: Option<Arc<Mesh>>,
    /// What the layer fixes removed, standing a little off what is around it.
    pub removed: Option<Arc<Mesh>>,
    /// The width and depth of a cell, millimetres: detail finer than this is not in the body.
    pub cell_mm: [f64; 2],
    /// The width and depth of a pixel of the print, millimetres.
    pub pixel_mm: [f64; 2],
}

impl Body {
    /// The width under which a gap or a hole of the print may be closed in the body,
    /// millimetres: twice a cell, as a cell is cured when any pixel in it is. None where each cell
    /// is one pixel.
    pub fn gaps_mm(&self) -> Option<f64> {
        let [across, along] = self.cell_mm;
        (across > self.pixel_mm[0]).then(|| 2.0 * across.max(along))
    }
}

/// The body of `layers`, from the plate up, each `layer_mm` high, of the cells of `grid` on a
/// screen whose pixels are `pixel_mm` wide and deep. Cells are made twice as wide until the
/// body holds the most faces a view takes.
pub fn body(layers: Vec<LayerCells>, grid: &CellGrid, pixel_mm: [f64; 2], layer_mm: f64) -> Body {
    let cell_mm = grid.cell_mm(pixel_mm);
    body_within(layers, pixel_mm, cell_mm, layer_mm, MOST_FACES)
}

fn body_within(
    mut layers: Vec<LayerCells>,
    pixel_mm: [f64; 2],
    mut cell_mm: [f64; 2],
    layer_mm: f64,
    most: usize,
) -> Body {
    loop {
        let size = Vec3::new(cell_mm[0] as f32, cell_mm[1] as f32, layer_mm as f32);
        let off = MARK_OFF * size.x;
        let meshes = (|| {
            let (cured, faces) = meshed(&layers, |of| &of.cured, size, 0.0, most)?;
            let left = most - faces;
            let (added, faces) = meshed(&layers, |of| &of.added, size, off, left)?;
            let left = left - faces;
            let (removed, _) = meshed(&layers, |of| &of.removed, size, off, left)?;
            Some([cured, added, removed])
        })();
        if let Some([cured, added, removed]) = meshes {
            let some = |mesh: Mesh| (!mesh.faces.is_empty()).then(|| Arc::new(mesh));
            return Body {
                cured: Arc::new(cured),
                added: some(added),
                removed: some(removed),
                cell_mm,
                pixel_mm,
            };
        }
        for layer in &mut layers {
            layer.cured = halved(&layer.cured);
            layer.added = halved(&layer.added);
            layer.removed = halved(&layer.removed);
        }
        cell_mm = cell_mm.map(|side| side * 2.0);
    }
}

/// Which way a side face looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Left,
    Right,
    Front,
    Back,
}

/// A side face as one layer has it: which way it looks, the line it lies on, and where it starts
/// and ends along that line, in cells.
type Wall = (Side, u32, u32, u32);

/// A face of the body: its corners in cells, counter-clockwise as seen from where `normal`
/// points.
struct Quad {
    corners: [[u32; 3]; 4],
    normal: Vec3,
}

/// The faces of a body as they are gathered.
#[derive(Default)]
struct Builder {
    quads: Vec<Quad>,
}

impl Builder {
    /// Adds the rectangle with the corners `corners`, looking along `normal`.
    fn quad(&mut self, corners: [[u32; 3]; 4], normal: Vec3) {
        self.quads.push(Quad { corners, normal });
    }

    /// The level faces over the cells `spans` at height `z`, looking up or down.
    fn level(&mut self, spans: &[Span], z: u32, up: bool) {
        // Runs alike in rows that follow each other make one rectangle.
        let mut open: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
        let mut done = Vec::new();
        for span in spans {
            let key = (span.x0, span.x1);
            match open.get_mut(&key) {
                Some((_, end)) if *end == span.row => *end += 1,
                _ => {
                    if let Some(rows) = open.insert(key, (span.row, span.row + 1)) {
                        done.push((key, rows));
                    }
                }
            }
        }
        for ((x0, x1), (y0, y1)) in done.into_iter().chain(open) {
            let corners = [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]];
            if up {
                self.quad(corners, Vec3::Z);
            } else {
                let [a, b, c, d] = corners;
                self.quad([a, d, c, b], Vec3::NEG_Z);
            }
        }
    }

    /// The face of `wall` from height `z0` to `z1`.
    fn wall(&mut self, (side, line, from, to): Wall, z0: u32, z1: u32) {
        let (a, b, normal) = match side {
            Side::Left => ([line, to], [line, from], Vec3::NEG_X),
            Side::Right => ([line, from], [line, to], Vec3::X),
            Side::Front => ([from, line], [to, line], Vec3::NEG_Y),
            Side::Back => ([to, line], [from, line], Vec3::Y),
        };
        let corners = [
            [a[0], a[1], z0],
            [b[0], b[1], z0],
            [b[0], b[1], z1],
            [a[0], a[1], z1],
        ];
        self.quad(corners, normal);
    }
}

/// The side faces of the cells `spans` of one layer, in order.
fn walls(spans: &[Span]) -> Vec<Wall> {
    let mut walls = Vec::new();
    // The ends of the runs: those on one line in rows that follow each other make one face.
    for side in [Side::Left, Side::Right] {
        let mut ends: Vec<(u32, u32)> = spans
            .iter()
            .map(|span| {
                let line = if side == Side::Left { span.x0 } else { span.x1 };
                (line, span.row)
            })
            .collect();
        ends.sort_unstable();
        for run in ends.chunk_by(|a, b| a.0 == b.0 && a.1 + 1 == b.1) {
            walls.push((side, run[0].0, run[0].1, run[0].1 + run.len() as u32));
        }
    }
    // What the row in front or behind does not cover.
    let behind: Vec<Span> = spans
        .iter()
        .map(|&span| Span {
            row: span.row + 1,
            ..span
        })
        .collect();
    let front = without(spans, &behind);
    walls.extend(front.iter().map(|of| (Side::Front, of.row, of.x0, of.x1)));
    let open = without(&behind, spans);
    walls.extend(open.iter().map(|of| (Side::Back, of.row, of.x0, of.x1)));
    walls.sort_unstable();
    walls
}

/// The mesh of the cells `of` picks from each of `layers`, of cells `cell` large, millimetres;
/// and the number of its faces; none when there would be more than `most`. With `off` at 0 the
/// mesh is closed and its faces share their corners; else each face stands `off` millimetres off
/// its place.
fn meshed(
    layers: &[LayerCells],
    of: fn(&LayerCells) -> &Vec<Span>,
    cell: Vec3,
    off: f32,
    most: usize,
) -> Option<(Mesh, usize)> {
    let mut builder = Builder::default();
    // The side faces that go on, each with the height it starts at.
    let mut open: BTreeMap<Wall, u32> = BTreeMap::new();
    let empty = Vec::new();
    for (z, layer) in (0_u32..).zip(layers) {
        let here = of(layer);
        let below = z.checked_sub(1).map_or(&empty, |z| of(&layers[z as usize]));
        let above = layers.get(z as usize + 1).map_or(&empty, of);
        builder.level(&without(here, below), z, false);
        builder.level(&without(here, above), z + 1, true);
        let mut going = BTreeMap::new();
        for wall in walls(here) {
            going.insert(wall, open.remove(&wall).unwrap_or(z));
        }
        for (wall, from) in std::mem::replace(&mut open, going) {
            builder.wall(wall, from, z);
        }
        if builder.quads.len() > most {
            return None;
        }
    }
    for (wall, from) in open {
        builder.wall(wall, from, layers.len() as u32);
    }
    let faces = builder.quads.len();
    if faces > most {
        return None;
    }
    let mut mesh = if off == 0.0 {
        stitched(&builder.quads, cell)
    } else {
        apart(&builder.quads, cell, off)
    };
    mesh.vertices.shrink_to_fit();
    mesh.faces.shrink_to_fit();
    Some((mesh, faces))
}

/// The mesh of `quads`, each with corners of its own, standing `off` along its normal.
fn apart(quads: &[Quad], cell: Vec3, off: f32) -> Mesh {
    let mut mesh = Mesh::new(Vec::new(), Vec::new());
    for quad in quads {
        let start = mesh.vertices.len() as u32;
        let place = |point| at(point, cell) + quad.normal * off;
        mesh.vertices.extend(quad.corners.map(place));
        let faces = [[0, 1, 2], [0, 2, 3]].map(|face| face.map(|corner| start + corner));
        mesh.faces.extend(faces);
    }
    mesh
}

/// Where the corner `point`, in cells of size `cell`, lies in millimetres.
fn at([x, y, z]: [u32; 3], cell: Vec3) -> Vec3 {
    Vec3::new(x as f32, y as f32, z as f32) * cell
}

/// The bits of one part of the number of a corner.
const PART: u32 = 21;
const PART_MASK: u64 = (1 << PART) - 1;

/// A corner as a number that puts the corners of one line along `axis` next to each other, in
/// their order on it.
fn number(point: [u32; 3], axis: usize) -> u64 {
    let [across, up] = [(axis + 1) % 3, (axis + 2) % 3].map(|other| u64::from(point[other]));
    (across << (2 * PART)) | (up << PART) | u64::from(point[axis])
}

/// The mesh of `quads` in which a corner that lies on the side of a face is a corner of that face
/// too. A graphics card leaves single pixels
/// uncovered where a corner only touches a side (a T-junction), and the fill of a cross-section
/// shows each as a speck. Source: Akenine-Moller et al., Real-Time Rendering, 4th ed., 2018,
/// "Consolidation", on T-vertices.
fn stitched(quads: &[Quad], cell: Vec3) -> Mesh {
    let lines = [0, 1, 2].map(|axis| {
        let corners = quads.iter().flat_map(|quad| quad.corners);
        let mut line: Vec<u64> = corners.map(|point| number(point, axis)).collect();
        line.sort_unstable();
        line.dedup();
        line.shrink_to_fit();
        line
    });
    // The corners of the mesh are those of the first line, in its order.
    let vertex = |point| lines[0].partition_point(|&held| held < number(point, 0)) as u32;
    let vertices = lines[0].iter().map(|&held| {
        let part = |shift: u32| ((held >> shift) & PART_MASK) as u32;
        at([part(0), part(2 * PART), part(PART)], cell)
    });
    let mut mesh = Mesh::new(vertices.collect(), Vec::new());
    let mut ring: Vec<u32> = Vec::new();
    for quad in quads {
        ring.clear();
        // Where each corner of the face stands in the ring, and how many lie on the side after
        // it.
        let (mut starts, mut between) = ([0; 4], [0; 4]);
        for side in 0..4 {
            let (from, to) = (quad.corners[side], quad.corners[(side + 1) % 4]);
            starts[side] = ring.len();
            ring.push(vertex(from));
            let axis = usize::from(from[1] != to[1]) + 2 * usize::from(from[2] != to[2]);
            let (low, high) = (number(from, axis), number(to, axis));
            let (low, high) = (low.min(high), low.max(high));
            let line = &lines[axis];
            let first = line.partition_point(|&held| held <= low);
            let after = line.partition_point(|&held| held < high);
            between[side] = after - first;
            let on_side = |&held: &u64| {
                let mut point = from;
                point[axis] = (held & PART_MASK) as u32;
                vertex(point)
            };
            let inner = line[first..after].iter().map(on_side);
            if from[axis] < to[axis] {
                ring.extend(inner);
            } else {
                ring.extend(inner.rev());
            }
        }
        let corners = ring.len();
        // From a corner whose two sides hold no other, every triangle has an area.
        let bare = (0..4).find(|&side| between[side] == 0 && between[(side + 3) % 4] == 0);
        if let Some(side) = bare {
            let from = |step| ring[(starts[side] + step) % corners];
            let fan = (1..corners - 1).map(|step| [from(0), from(step), from(step + 1)]);
            mesh.faces.extend(fan);
        } else {
            let middle = mesh.vertices.len() as u32;
            let sum: Vec3 = quad.corners.iter().map(|&point| at(point, cell)).sum();
            mesh.vertices.push(sum / 4.0);
            let fan = (0..corners).map(|k| [middle, ring[k], ring[(k + 1) % corners]]);
            mesh.faces.extend(fan);
        }
    }
    mesh
}
