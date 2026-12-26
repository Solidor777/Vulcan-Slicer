// SPDX-License-Identifier: AGPL-3.0-only
//! The noises of a skin. Each gives a value from about -1 to 1 for a place, the same for the same
//! place and seed, so that neighbouring layers agree and a model looks the same on every run.
//!
//! All lie on lattices of cubic cells. A cell's random numbers come from the seed and the cell's
//! whole numbers by the finaliser of SplitMix64 [Steele, Lea and Flood, "Fast Splittable
//! Pseudorandom Number Generators", OOPSLA 2014], chosen because it is a few integer operations,
//! needs no table and gives the same bits on every machine.

use glam::{IVec3, Vec3};

use super::SkinSettings;

/// The directions from the middle of a cube to the middles of its edges.
const GRADIENTS: [Vec3; 12] = [
    Vec3::new(1.0, 1.0, 0.0),
    Vec3::new(-1.0, 1.0, 0.0),
    Vec3::new(1.0, -1.0, 0.0),
    Vec3::new(-1.0, -1.0, 0.0),
    Vec3::new(1.0, 0.0, 1.0),
    Vec3::new(-1.0, 0.0, 1.0),
    Vec3::new(1.0, 0.0, -1.0),
    Vec3::new(-1.0, 0.0, -1.0),
    Vec3::new(0.0, 1.0, 1.0),
    Vec3::new(0.0, -1.0, 1.0),
    Vec3::new(0.0, 1.0, -1.0),
    Vec3::new(0.0, -1.0, -1.0),
];

/// Random values on a lattice of `point_mm`, joined straight: value noise, chosen as the coherent
/// form of the point by point jitter of a fuzzy skin.
pub(super) fn classic(settings: &SkinSettings, at: Vec3) -> f32 {
    lattice(
        at / settings.point_mm,
        |share| share,
        |cell, _| signed(hash(settings.seed, cell)),
    )
}

/// Octaves of gradient noise [Perlin, "Improving Noise", SIGGRAPH 2002], chosen for smooth bumps
/// without a visible grid.
pub(super) fn perlin(settings: &SkinSettings, at: Vec3) -> f32 {
    octaves(settings, at, |noise| noise)
}

/// Octaves of the absolute value of gradient noise [Perlin, "An Image Synthesizer", SIGGRAPH
/// 1985], brought to -1 to 1; chosen for rounded lumps with sharp creases between them.
pub(super) fn billow(settings: &SkinSettings, at: Vec3) -> f32 {
    octaves(settings, at, |noise| noise.abs() * 2.0 - 1.0)
}

/// The ridged multifractal of Musgrave ["Procedural Fractal Terrains", in Ebert et al.,
/// Texturing and Modeling], with offset 1, gain 2 and each octave half as strong as the one before,
/// brought to -1 to 1; chosen for sharp ridges whose detail gathers on the ridges.
pub(super) fn ridged(settings: &SkinSettings, at: Vec3) -> f32 {
    let (mut sum, mut total, mut strength, mut weight) = (0.0, 0.0, 1.0, 1.0);
    for octave in 0..settings.detail {
        let ridge =
            1.0 - gradient(octave_seed(settings, octave), place(settings, at, octave)).abs();
        let signal = ridge * ridge * weight;
        weight = (signal * 2.0).clamp(0.0, 1.0);
        sum += signal * strength;
        total += strength;
        strength *= 0.5;
    }
    sum / total * 2.0 - 1.0
}

/// One value for each nearest point of a jittered lattice of `feature_mm` [Worley, "A Cellular
/// Texture Basis Function", SIGGRAPH 1996], chosen for flat patches of irregular shape. Each cell
/// has one point, and the cells beside the place's own are searched.
pub(super) fn cells(settings: &SkinSettings, at: Vec3) -> f32 {
    let at = at / settings.feature_mm;
    let home = at.floor().as_ivec3();
    let mut nearest = (f32::INFINITY, 0.0);
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                let cell = home + IVec3::new(x, y, z);
                let across = hash(settings.seed, cell);
                let along = mix(across);
                let up = mix(along);
                let point = cell.as_vec3() + Vec3::new(unit(across), unit(along), unit(up));
                let distance = at.distance_squared(point);
                if distance < nearest.0 {
                    nearest = (distance, signed(mix(up)));
                }
            }
        }
    }
    nearest.1
}

/// The sum of `detail` octaves of gradient noise, each passed through `shape`, half as large in
/// place as the one before and `roughness` times as strong, divided by the sum of the strengths.
fn octaves(settings: &SkinSettings, at: Vec3, shape: impl Fn(f32) -> f32) -> f32 {
    let (mut sum, mut total, mut strength) = (0.0, 0.0, 1.0);
    for octave in 0..settings.detail {
        let noise = gradient(octave_seed(settings, octave), place(settings, at, octave));
        sum += shape(noise) * strength;
        total += strength;
        strength *= settings.roughness;
    }
    sum / total
}

/// Each octave has a lattice of its own.
fn octave_seed(settings: &SkinSettings, octave: u32) -> u64 {
    mix(settings.seed).wrapping_add(u64::from(octave))
}

/// The place in the cells of an octave.
fn place(settings: &SkinSettings, at: Vec3, octave: u32) -> Vec3 {
    at / settings.feature_mm * 2_f32.powi(octave as i32)
}

/// Gradient noise on a lattice of 1.
fn gradient(seed: u64, at: Vec3) -> f32 {
    // Perlin's fade, flat in its first two derivatives at both ends.
    let fade = |share: Vec3| share * share * share * (share * (share * 6.0 - 15.0) + 10.0);
    lattice(at, fade, |cell, from_corner| {
        GRADIENTS[(hash(seed, cell) % 12) as usize].dot(from_corner)
    })
}

/// The values `corner` gives the eight corners of the cell round `at`, on a lattice of 1, joined
/// by the shares `ease` makes of the place in the cell. `corner` gets the corner and the way from
/// it to `at`.
fn lattice(at: Vec3, ease: impl Fn(Vec3) -> Vec3, corner: impl Fn(IVec3, Vec3) -> f32) -> f32 {
    let low = at.floor();
    let inside = at - low;
    let cell = low.as_ivec3();
    let share = ease(inside);
    let value = |x, y, z| {
        let step = IVec3::new(x, y, z);
        corner(cell + step, inside - step.as_vec3())
    };
    let join = |a: f32, b: f32, share: f32| a + (b - a) * share;
    let along_x = |y, z| join(value(0, y, z), value(1, y, z), share.x);
    let along_y = |z| join(along_x(0, z), along_x(1, z), share.y);
    join(along_y(0), along_y(1), share.z)
}

fn hash(seed: u64, cell: IVec3) -> u64 {
    cell.to_array()
        .into_iter()
        .fold(seed, |hash, number| mix(hash ^ u64::from(number as u32)))
}

fn mix(value: u64) -> u64 {
    let mut mixed = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

/// A number from 0 to below 1, from the upper bits of a hash.
fn unit(hash: u64) -> f32 {
    (hash >> 40) as f32 / (1_u32 << 24) as f32
}

/// A number from -1 to below 1.
fn signed(hash: u64) -> f32 {
    unit(hash) * 2.0 - 1.0
}
