// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the preview pictures of print files.

use glam::DVec3;
use vulcan_cmd::slice::PlatePictures;

use super::ViewPictures;

/// The side of the picture, in pixels.
const SIDE: u32 = 400;

/// The colour of the top-left pixel of `picture`.
fn corner(picture: &[u8]) -> [u8; 3] {
    [picture[0], picture[1], picture[2]]
}

/// The colour of the brightest pixel of `picture`: on an empty plate, one that a grid line
/// covers whole.
fn grid_dot(picture: &[u8]) -> [u8; 3] {
    let (dots, _) = picture.as_chunks::<4>();
    dots.iter()
        .map(|dot| [dot[0], dot[1], dot[2]])
        .max()
        .expect("the picture has pixels")
}

#[test]
fn print_pictures_keep_their_colours() {
    let picture = ViewPictures::default()
        .draw(&[], DVec3::splat(100.0), [SIDE, SIDE])
        .expect("a graphics device");
    assert_eq!(corner(&picture), [41, 43, 48]);
    assert_eq!(grid_dot(&picture), [140, 140, 140]);
}
