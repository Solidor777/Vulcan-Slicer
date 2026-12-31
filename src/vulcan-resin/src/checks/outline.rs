// SPDX-License-Identifier: AGPL-3.0-only
//! The borders of the pieces of a layer, what is measured on them and their fill with triangles.
//!
//! Borders run along pixel sides, so pieces that touch at a corner only stay apart, as
//! [`Cured`] joins them. Sources: the smallest circle round points is E. Welzl, "Smallest
//! enclosing disks (balls and ellipsoids)", 1991; rings are simplified after D. H. Douglas and
//! T. K. Peucker, "Algorithms for the reduction of the number of points required to represent a
//! digitized line or its caricature", 1973; the fill is by ear clipping through `earcutr`, a port of
//! Mapbox's earcut, chosen because it fills a border round any number of hollows.

use std::collections::BTreeMap;

use super::pieces::{Cured, Span};

/// How far simplifying a border may move it before it is filled, pixels.
const SIMPLIFY_PX: f64 = 1.0;

/// What is told of one border: that of a piece, or that of a hollow inside one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PieceOutline {
    /// The box round the border: its first corner and the one opposite, pixels from the top left.
    pub around_px: [[u32; 2]; 2],
    /// The middle of what the border encloses, pixels: of a piece the middle of its cured area.
    pub middle_px: [f64; 2],
    /// The smallest circle round the border on the screen: its centre, pixels, and its radius in
    /// pixels along x.
    pub circle_px: ([f64; 2], f64),
    /// The cured area of a piece, or the area a hollow encloses, square millimetres.
    pub area_mm2: f64,
    /// Whether this is the border of a hollow.
    pub hollow: bool,
}

/// A directed side of a pixel, from one pixel corner to the next, with the lit pixel on its
/// right as seen on the screen.
type Side = ([u32; 2], [u32; 2]);

/// The borders of the pieces of `cured` as closed rings of pixel corners. Each piece's outer
/// border runs clockwise on the screen and is followed by those of its hollows, which run the
/// other way round.
pub fn borders(cured: &Cured) -> Vec<Vec<[f64; 2]>> {
    let mut spans: Vec<Vec<&Span>> = vec![Vec::new(); cured.pieces().len()];
    for span in cured.spans() {
        spans[span.piece as usize].push(span);
    }
    spans
        .iter()
        .flat_map(|spans| rings(&sides(spans)))
        .collect()
}

/// What is told of each border of [`borders`], in the same order.
pub fn outlines(cured: &Cured) -> Vec<PieceOutline> {
    let pixel_mm = cured.pixel_mm();
    let mut piece = cured.pieces().iter();
    borders(cured)
        .iter()
        .map(|ring| {
            let (twice_area, middle) = enclosed(ring);
            let hollow = twice_area < 0.0;
            let mut around = [ring[0], ring[0]];
            for point in ring {
                for axis in 0..2 {
                    around[0][axis] = around[0][axis].min(point[axis]);
                    around[1][axis] = around[1][axis].max(point[axis]);
                }
            }
            let on_screen: Vec<[f64; 2]> = ring
                .iter()
                .map(|point| [point[0] * pixel_mm[0], point[1] * pixel_mm[1]])
                .collect();
            let (centre, radius) = smallest_circle(on_screen);
            // The outer borders come in the order of the pieces.
            let lit = if hollow { None } else { piece.next() };
            let (area_mm2, middle_px) = match lit {
                Some(piece) => (
                    piece.area_mm2,
                    [0, 1].map(|axis| piece.centre_mm[axis] / pixel_mm[axis]),
                ),
                None => (-twice_area / 2.0 * pixel_mm[0] * pixel_mm[1], middle),
            };
            PieceOutline {
                around_px: around.map(|corner| corner.map(|at| at as u32)),
                middle_px,
                circle_px: (
                    [0, 1].map(|axis| centre[axis] / pixel_mm[axis]),
                    radius / pixel_mm[0],
                ),
                area_mm2,
                hollow,
            }
        })
        .collect()
}

/// Triangles that fill the pieces whose borders are `rings`, each outer border followed by those
/// of its hollows. The borders are simplified to a pixel first.
pub fn triangles(rings: &[Vec<[f64; 2]>]) -> Vec<[[f64; 2]; 3]> {
    let mut triangles = Vec::new();
    let mut rest = rings;
    while let Some((outer, after)) = rest.split_first() {
        let count = after
            .iter()
            .take_while(|ring| enclosed(ring).0 < 0.0)
            .count();
        let (hollows, next) = after.split_at(count);
        rest = next;

        let mut points = simplified(outer);
        let mut starts = Vec::new();
        for hollow in hollows {
            starts.push(points.len());
            points.extend(simplified(hollow));
        }
        let filled = earcutr::earcut(points.as_flattened(), &starts, 2).unwrap_or_default();
        let corners = filled.as_chunks::<3>().0.iter();
        triangles.extend(corners.map(|corners| corners.map(|at| points[at])));
    }
    triangles
}

/// The sides between the pixels of one piece, whose spans are in reading order, and the dark.
fn sides(spans: &[&Span]) -> Vec<Side> {
    let mut rows: BTreeMap<u32, Vec<[u32; 2]>> = BTreeMap::new();
    for span in spans {
        rows.entry(span.row).or_default().push([span.x0, span.x1]);
    }
    let mut sides = Vec::new();
    for (&row, lit) in &rows {
        let above = row.checked_sub(1).and_then(|row| rows.get(&row));
        let below = rows.get(&(row + 1));
        for &[x0, x1] in lit {
            sides.push(([x0, row + 1], [x0, row]));
            sides.push(([x1, row], [x1, row + 1]));
            for [from, to] in uncovered([x0, x1], above) {
                sides.push(([from, row], [to, row]));
            }
            for [from, to] in uncovered([x0, x1], below) {
                sides.push(([to, row + 1], [from, row + 1]));
            }
        }
    }
    sides
}

/// The stretches of the columns `span` that none of `others`, sorted and apart, covers.
fn uncovered([from, to]: [u32; 2], others: Option<&Vec<[u32; 2]>>) -> Vec<[u32; 2]> {
    let mut left = Vec::new();
    let mut at = from;
    for &[x0, x1] in others.into_iter().flatten() {
        if x1 <= at || x0 >= to {
            continue;
        }
        if x0 > at {
            left.push([at, x0]);
        }
        at = x1;
    }
    if at < to {
        left.push([at, to]);
    }
    left
}

/// Chains `sides` into closed rings, the one with the topmost side first. Where two pixels of a
/// ring touch at a corner, the ring turns towards its own pixel.
fn rings(sides: &[Side]) -> Vec<Vec<[f64; 2]>> {
    let mut order: Vec<usize> = (0..sides.len()).collect();
    order.sort_by_key(|&side| {
        let ([x, y], [to_x, to_y]) = sides[side];
        (y.min(to_y), x.min(to_x), y != to_y)
    });
    let mut leaving: BTreeMap<[u32; 2], Vec<usize>> = BTreeMap::new();
    for (index, side) in sides.iter().enumerate() {
        leaving.entry(side.0).or_default().push(index);
    }
    let way = |side: usize| {
        let (from, to) = sides[side];
        [0, 1].map(|axis| (i64::from(to[axis]) - i64::from(from[axis])).signum())
    };
    let mut used = vec![false; sides.len()];
    let mut rings = Vec::new();
    for start in order {
        if used[start] {
            continue;
        }
        let mut ring = Vec::new();
        let mut side = start;
        while !used[side] {
            used[side] = true;
            let heading = way(side);
            let from = &leaving[&sides[side].1];
            let right = [-heading[1], heading[0]];
            let next = from
                .iter()
                .copied()
                .find(|&next| from.len() == 1 || way(next) == right)
                .unwrap_or(from[0]);
            // A corner stands only where the ring turns.
            if way(next) != heading {
                ring.push(sides[side].1.map(f64::from));
            }
            side = next;
        }
        rings.push(ring);
    }
    rings
}

/// Twice the area `ring` encloses, positive where it runs clockwise on the screen, and the middle
/// of that area.
fn enclosed(ring: &[[f64; 2]]) -> (f64, [f64; 2]) {
    let mut twice_area = 0.0;
    let mut moment = [0.0; 2];
    for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let cross = a[0] * b[1] - b[0] * a[1];
        twice_area += cross;
        for axis in 0..2 {
            moment[axis] += (a[axis] + b[axis]) * cross;
        }
    }
    (twice_area, moment.map(|moment| moment / (3.0 * twice_area)))
}

/// The smallest circle round `points`: its centre and radius.
fn smallest_circle(mut points: Vec<[f64; 2]>) -> ([f64; 2], f64) {
    // Welzl's algorithm takes the points in a random order; a fixed seed gives the same circle
    // for the same points.
    let mut random = 0x9e37_79b9_7f4a_7c15_u64;
    for last in (1..points.len()).rev() {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        points.swap(last, (random % (last as u64 + 1)) as usize);
    }
    let apart = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let holds = |(centre, radius): ([f64; 2], f64), point| apart(centre, point) <= radius + 1e-9;
    let across = |a: [f64; 2], b: [f64; 2]| {
        let centre = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        (centre, apart(centre, a))
    };
    let mut circle = (points[0], 0.0);
    for i in 1..points.len() {
        if holds(circle, points[i]) {
            continue;
        }
        circle = (points[i], 0.0);
        for j in 0..i {
            if holds(circle, points[j]) {
                continue;
            }
            circle = across(points[i], points[j]);
            for k in 0..j {
                if !holds(circle, points[k]) {
                    circle = through(points[i], points[j], points[k]);
                }
            }
        }
    }
    circle
}

/// The circle through three points that are not on one line.
fn through(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> ([f64; 2], f64) {
    let [bx, by] = [b[0] - a[0], b[1] - a[1]];
    let [cx, cy] = [c[0] - a[0], c[1] - a[1]];
    let d = 2.0 * (bx * cy - by * cx);
    let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
    let [x, y] = [(cy * b2 - by * c2) / d, (bx * c2 - cx * b2) / d];
    ([a[0] + x, a[1] + y], x.hypot(y))
}

/// `ring` without the corners that lie within [`SIMPLIFY_PX`] of what is left. A ring that would
/// lose its area stays as it is.
fn simplified(ring: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let from_first = |at: &usize| {
        let [dx, dy] = [0, 1].map(|axis| ring[*at][axis] - ring[0][axis]);
        dx * dx + dy * dy
    };
    let far = (1..ring.len())
        .max_by(|a, b| from_first(a).total_cmp(&from_first(b)))
        .unwrap_or(0);
    let closed: Vec<[f64; 2]> = ring.iter().chain(ring.first()).copied().collect();
    let mut kept = vec![ring[0]];
    for half in [&closed[..=far], &closed[far..]] {
        reduce(half, &mut kept);
    }
    kept.pop();
    if kept.len() < 3 { ring.to_vec() } else { kept }
}

/// Appends to `kept` the points of `line` after its first that simplifying keeps.
fn reduce(line: &[[f64; 2]], kept: &mut Vec<[f64; 2]>) {
    let (first, last) = (line[0], line[line.len() - 1]);
    let [dx, dy] = [last[0] - first[0], last[1] - first[1]];
    let off = |point: [f64; 2]| {
        (dx * (point[1] - first[1]) - dy * (point[0] - first[0])).abs() / dx.hypot(dy)
    };
    let furthest = (1..line.len() - 1).max_by(|&a, &b| off(line[a]).total_cmp(&off(line[b])));
    match furthest.filter(|&at| off(line[at]) > SIMPLIFY_PX) {
        Some(at) => {
            reduce(&line[..=at], kept);
            reduce(&line[at..], kept);
        }
        None => kept.push(last),
    }
}

#[cfg(test)]
mod tests;
