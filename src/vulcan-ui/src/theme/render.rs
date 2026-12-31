// SPDX-License-Identifier: AGPL-3.0-only
//! The colours of the theme in use as the 3D view hands them to the renderer and to the painter
//! over its picture.

use egui::{Color32, Context};
use vulcan_render::{Palette, Rgb, Rgba};

use super::{Role, colour};

/// The colour of `role` as red, green and blue.
fn rgb(ctx: &Context, role: Role) -> Rgb {
    let [red, green, blue, _] = colour(ctx, role).to_array();
    [red, green, blue]
}

/// The colour of `role` as a mesh takes it: red, green and blue from 0 to 1.
pub(crate) fn mesh_colour(ctx: &Context, role: Role) -> [f32; 3] {
    rgb(ctx, role).map(|channel| f32::from(channel) / 255.0)
}

/// The colour of `role` as a line or a face drawn with the handles takes it.
pub(crate) fn line_colour(ctx: &Context, role: Role) -> Rgba {
    Rgba(colour(ctx, role).to_array())
}

/// The colour of `role` at the opacity `alpha`, from 0 for nothing to 255 for opaque.
pub(crate) fn veil(ctx: &Context, role: Role, alpha: u8) -> Color32 {
    let [red, green, blue] = rgb(ctx, role);
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

/// The colours of a picture of the 3D view in the theme in use.
pub(crate) fn palette(ctx: &Context) -> Palette {
    let rgb = |role| rgb(ctx, role);
    let outside = rgb(Role::Outside);
    // The dark stripe is the light one at two fifths of its strength.
    let dark = outside.map(|channel| (u16::from(channel) * 2 / 5) as u8);
    Palette {
        background: rgb(Role::Background),
        grid: rgb(Role::Grid),
        selected: rgb(Role::Selected),
        cut_face: rgb(Role::CutFace),
        pointer: rgb(Role::Handle),
        axes: [rgb(Role::AxisX), rgb(Role::AxisY), rgb(Role::AxisZ)],
        centre: rgb(Role::ChosenMark),
        overhang: [rgb(Role::Mild), rgb(Role::Steep)],
        outside: [outside, dark],
    }
}
