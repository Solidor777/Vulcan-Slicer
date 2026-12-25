// SPDX-License-Identifier: GPL-3.0-only
//! The interface themes: the colours of the light and dark looks, and how a choice of theme is
//! put into effect.

use egui::{Color32, Frame, Stroke, Theme, ThemePreference, Ui, Visuals};

use crate::ThemeChoice;

#[cfg(test)]
mod tests;

/// The width of the outline of the widget with the keyboard focus, in logical pixels.
const FOCUS_OUTLINE_WIDTH: f32 = 2.0;

/// The colour of the focus outline in the dark theme.
const FOCUS_OUTLINE_DARK: Color32 = Color32::from_rgb(110, 170, 255);

/// The colour of the focus outline in the light theme.
const FOCUS_OUTLINE_LIGHT: Color32 = Color32::from_rgb(0, 90, 200);

/// The space between a panel's edge and its content, in logical pixels.
pub(crate) const PANEL_MARGIN: i8 = 8;

/// The space inside a button around its text, in logical pixels.
const BUTTON_PADDING: egui::Vec2 = egui::vec2(6.0, 3.0);

/// The colour of secondary text in the dark theme.
const WEAK_TEXT_DARK: Color32 = Color32::from_gray(140);

/// The colour of secondary text in the light theme.
const WEAK_TEXT_LIGHT: Color32 = Color32::from_gray(100);

/// Draws a panel's content inside the margin every panel keeps.
pub(crate) fn panel<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new().inner_margin(PANEL_MARGIN).show(ui, add).inner
}

/// The linear-light value of the sRGB channel `channel`, from 0 to 255, as a number from 0 to 1.
///
/// Source: Web Content Accessibility Guidelines 2.x, definition of relative luminance.
#[cfg(test)]
fn linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The relative luminance of `colour`, from 0 for black to 1 for white.
#[cfg(test)]
fn luminance(colour: Color32) -> f64 {
    0.2126 * linear(colour.r()) + 0.7152 * linear(colour.g()) + 0.0722 * linear(colour.b())
}

/// The contrast ratio of two colours, from 1 for equal colours to 21 for black on white. The
/// order of the colours does not matter.
///
/// Source: Web Content Accessibility Guidelines 2.x, definition of contrast ratio. Chosen
/// because its thresholds (3 for a graphical object, 4.5 for text) are the published measure of
/// a visible outline. It exists to check the theme's colours in tests.
#[cfg(test)]
pub(crate) fn contrast_ratio(a: Color32, b: Color32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    let (light, dark) = if a >= b { (a, b) } else { (b, a) };
    (light + 0.05) / (dark + 0.05)
}

/// The visuals of the dark look when `dark` is true, and of the light look otherwise.
///
/// They are the toolkit's own, with a wider, higher-contrast outline on the widget that has the
/// keyboard focus. The toolkit draws a focused widget with its `active` visuals, so that
/// outline is the stroke of the `active` widget style.
pub(crate) fn shell_visuals(dark: bool) -> Visuals {
    let (mut visuals, colour, weak) = if dark {
        (Visuals::dark(), FOCUS_OUTLINE_DARK, WEAK_TEXT_DARK)
    } else {
        (Visuals::light(), FOCUS_OUTLINE_LIGHT, WEAK_TEXT_LIGHT)
    };
    visuals.weak_text_color = Some(weak);
    visuals.widgets.active.bg_stroke = Stroke::new(FOCUS_OUTLINE_WIDTH, colour);
    visuals
}

/// Installs the spacing, the visuals of both looks in `ctx` and makes `choice` the look in use.
pub(crate) fn apply_theme(ctx: &egui::Context, choice: ThemeChoice) {
    ctx.all_styles_mut(|style| {
        style.spacing.button_padding = BUTTON_PADDING;
        // A scroll bar has its own room beside the content, so it lies over no control.
        style.spacing.scroll = egui::style::ScrollStyle::solid();
    });
    ctx.set_visuals_of(Theme::Dark, shell_visuals(true));
    ctx.set_visuals_of(Theme::Light, shell_visuals(false));
    ctx.set_theme(match choice {
        ThemeChoice::System => ThemePreference::System,
        ThemeChoice::Light => ThemePreference::Light,
        ThemeChoice::Dark => ThemePreference::Dark,
    });
}
