// SPDX-License-Identifier: AGPL-3.0-only
//! The contrast of colours, and the contrast the colours of a theme need.

use egui::Color32;

use super::roles::Role;

/// The linear-light value of the sRGB channel `channel`, from 0 to 255, as a number from 0 to 1.
///
/// Source: Web Content Accessibility Guidelines 2.x, definition of relative luminance.
fn linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The relative luminance of `colour`, from 0 for black to 1 for white.
fn luminance(colour: Color32) -> f64 {
    0.2126 * linear(colour.r()) + 0.7152 * linear(colour.g()) + 0.0722 * linear(colour.b())
}

/// The contrast ratio of two colours, from 1 for equal colours to 21 for black on white. The
/// order of the colours does not matter.
///
/// Source: Web Content Accessibility Guidelines 2.x, definition of contrast ratio. Chosen
/// because its thresholds (3 for a graphical object, 4.5 for text) are the published measure of
/// a visible mark.
pub(crate) fn contrast_ratio(a: Color32, b: Color32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    let (light, dark) = if a >= b { (a, b) } else { (b, a) };
    (light + 0.05) / (dark + 0.05)
}

/// Black or white, the one that contrasts more with `fill`.
pub(crate) fn readable_on(fill: Color32) -> Color32 {
    if contrast_ratio(Color32::BLACK, fill) >= contrast_ratio(Color32::WHITE, fill) {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

/// Each mark or text, the surface it stands on and the contrast it needs there.
pub(crate) const PAIRS: &[(Role, Role, f64)] = &[
    (Role::Text, Role::Panel, 4.5),
    (Role::Text, Role::Field, 4.5),
    (Role::Text, Role::Button, 4.5),
    (Role::Text, Role::Chosen, 4.5),
    (Role::WeakText, Role::Panel, 4.5),
    (Role::WeakText, Role::Field, 4.5),
    (Role::Warning, Role::Panel, 4.5),
    (Role::Error, Role::Panel, 4.5),
    (Role::NodeText, Role::Node, 4.5),
    (Role::Focus, Role::Panel, 3.0),
    (Role::Focus, Role::Field, 3.0),
    (Role::On, Role::Node, 3.0),
    (Role::On, Role::Canvas, 3.0),
    (Role::Shown, Role::Node, 3.0),
    (Role::Shown, Role::Canvas, 3.0),
    (Role::Template, Role::Node, 3.0),
    (Role::Template, Role::Canvas, 3.0),
    (Role::Allowed, Role::Canvas, 3.0),
    (Role::Port, Role::Canvas, 3.0),
    (Role::Island, Role::Background, 3.0),
    (Role::Overhang, Role::Background, 3.0),
    (Role::Trap, Role::Background, 3.0),
    (Role::Cup, Role::Background, 3.0),
    (Role::Outside, Role::Background, 3.0),
    (Role::Empty, Role::Background, 3.0),
    (Role::New, Role::Background, 3.0),
    (Role::ChosenMark, Role::Background, 3.0),
    (Role::Lost, Role::Background, 3.0),
    (Role::Paint, Role::Background, 3.0),
    (Role::Erase, Role::Background, 3.0),
    (Role::Face, Role::Background, 3.0),
    (Role::Stable, Role::Background, 3.0),
    (Role::Unstable, Role::Background, 3.0),
    (Role::Failed, Role::Background, 3.0),
    (Role::Grid, Role::Background, 3.0),
    (Role::Selected, Role::Background, 3.0),
    (Role::Support, Role::Background, 3.0),
    (Role::Handle, Role::Background, 3.0),
    (Role::AxisX, Role::Background, 3.0),
    (Role::AxisY, Role::Background, 3.0),
    (Role::AxisZ, Role::Background, 3.0),
    (Role::Measure, Role::Background, 3.0),
    (Role::Island, Role::Panel, 3.0),
    (Role::Overhang, Role::Panel, 3.0),
    (Role::Trap, Role::Panel, 3.0),
    (Role::Cup, Role::Panel, 3.0),
    (Role::Outside, Role::Panel, 3.0),
];
