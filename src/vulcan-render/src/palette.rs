// SPDX-License-Identifier: AGPL-3.0-only
//! The colours of a picture of the 3D view.

/// An opaque sRGB colour: red, green, blue.
pub type Rgb = [u8; 3];

/// The colours a picture of the 3D view is drawn in, apart from those of its objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// Behind everything.
    pub background: Rgb,
    /// The lines of the plate's grid.
    pub grid: Rgb,
    /// A selected object.
    pub selected: Rgb,
    /// The flat face where the objects are cut open.
    pub cut_face: Rgb,
    /// The handle under the pointer.
    pub pointer: Rgb,
    /// The handles of the axes x, y and z.
    pub axes: [Rgb; 3],
    /// The handle that scales all axes alike.
    pub centre: Rgb,
    /// The overhang colouring: a mild slope and a steep one.
    pub overhang: [Rgb; 2],
    /// What lies outside the build volume: the light and the dark stripe.
    pub outside: [Rgb; 2],
}

impl Palette {
    /// The colours of the pictures that print files carry. The overhang colours are those of
    /// UVtools (`LayerModel3DView`).
    pub const PRINT: Palette = Palette {
        background: [41, 43, 48],
        grid: [140, 140, 140],
        selected: [242, 166, 51],
        cut_face: [204, 204, 153],
        pointer: [255, 217, 51],
        axes: [[230, 64, 64], [89, 204, 77], [64, 115, 242]],
        centre: [217, 217, 217],
        overhang: [[255, 220, 0], [245, 30, 0]],
        outside: [[255, 51, 51], [102, 0, 0]],
    };
}
