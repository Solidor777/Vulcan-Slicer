// SPDX-License-Identifier: AGPL-3.0-only
//! The tag that names the time of a copy: a plate with its digits cut out as slots.

use std::collections::HashMap;

use glam::Vec3;
use vulcan_geom::Mesh;

/// The side of one cell of a tag, millimetres.
const CELL_MM: f32 = 0.4;

/// The width and height of a digit, in cells.
const DIGIT: [usize; 2] = [9, 18];

/// The width and height of the point, in cells.
const POINT: usize = 2;

/// The cells between two signs, and those round the signs.
const BETWEEN: usize = 2;
const RIM: usize = 3;

/// The seven bars of a digit, `a` to `g`, each as its lowest and highest corner in cells. One
/// cell stays between two bars, so the plate holds together.
const BARS: [[[usize; 2]; 2]; 7] = [
    [[2, 16], [7, 18]],
    [[7, 11], [9, 15]],
    [[7, 3], [9, 7]],
    [[2, 0], [7, 2]],
    [[0, 3], [2, 7]],
    [[0, 11], [2, 15]],
    [[2, 8], [7, 10]],
];

/// The bars of each digit, one bit for each of [`BARS`], `a` lowest.
const DIGITS: [u8; 10] = [
    0b011_1111, 0b000_0110, 0b101_1011, 0b100_1111, 0b110_0110, 0b110_1101, 0b111_1101, 0b000_0111,
    0b111_1111, 0b110_1111,
];

/// The text of `seconds` on a tag: up to two decimals, no closing zeros.
pub(super) fn seconds_text(seconds: f64) -> String {
    let text = format!("{seconds:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A closed plate `height_mm` millimetres high with `text`, of digits and points, open through it.
/// Its lowest corner is the origin; the text reads along x with its top towards higher y.
pub(super) fn tag_mesh(text: &str, height_mm: f64) -> Mesh {
    let widths: Vec<usize> = text
        .chars()
        .map(|sign| if sign == '.' { POINT } else { DIGIT[0] })
        .collect();
    let width = 2 * RIM + widths.iter().sum::<usize>() + BETWEEN * widths.len().saturating_sub(1);
    let depth = 2 * RIM + DIGIT[1];
    let mut solid = vec![true; width * depth];
    let mut open = |low: [usize; 2], high: [usize; 2]| {
        for y in low[1]..high[1] {
            solid[y * width + low[0]..y * width + high[0]].fill(false);
        }
    };
    let mut left = RIM;
    for (sign, sign_width) in text.chars().zip(widths) {
        match sign.to_digit(10) {
            Some(digit) => {
                for (bar, [low, high]) in BARS.iter().enumerate() {
                    if DIGITS[digit as usize] & (1 << bar) != 0 {
                        open(
                            [left + low[0], RIM + low[1]],
                            [left + high[0], RIM + high[1]],
                        );
                    }
                }
            }
            None => open([left, RIM], [left + POINT, RIM + POINT]),
        }
        left += sign_width + BETWEEN;
    }
    extrude(&solid, width, height_mm as f32)
}

/// The closed surface of the cells of `solid`, `width` to a row, from height 0 to `height`.
fn extrude(solid: &[bool], width: usize, height: f32) -> Mesh {
    let depth = solid.len() / width;
    let mut vertices = Vec::new();
    let mut faces = Vec::new();
    let mut known = HashMap::new();
    let mut corner = |x: usize, y: usize, up: bool| {
        *known.entry((x, y, up)).or_insert_with(|| {
            let z = if up { height } else { 0.0 };
            vertices.push(Vec3::new(x as f32 * CELL_MM, y as f32 * CELL_MM, z));
            (vertices.len() - 1) as u32
        })
    };
    // Each side is given counter-clockwise as seen from outside.
    let mut quad = |[a, b, c, d]: [u32; 4]| faces.extend([[a, b, c], [a, c, d]]);
    let filled = |x: usize, y: usize| x < width && y < depth && solid[y * width + x];
    for y in 0..depth {
        for x in 0..width {
            if !filled(x, y) {
                continue;
            }
            let ring = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)];
            quad(ring.map(|(x, y)| corner(x, y, true)));
            let [a, b, c, d] = ring.map(|(x, y)| corner(x, y, false));
            quad([a, d, c, b]);
            // The neighbour across each edge of the ring; one before 0 wraps to outside.
            let across = [
                (x, y.wrapping_sub(1)),
                (x + 1, y),
                (x, y + 1),
                (x.wrapping_sub(1), y),
            ];
            for (edge, (next_x, next_y)) in across.into_iter().enumerate() {
                if !filled(next_x, next_y) {
                    let (from, to) = (ring[edge], ring[(edge + 1) % 4]);
                    quad([
                        corner(from.0, from.1, false),
                        corner(to.0, to.1, false),
                        corner(to.0, to.1, true),
                        corner(from.0, from.1, true),
                    ]);
                }
            }
        }
    }
    Mesh::new(vertices, faces)
}
