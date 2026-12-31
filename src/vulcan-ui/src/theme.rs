// SPDX-License-Identifier: GPL-3.0-only
//! The interface themes: the colours of the light and dark looks, and how a choice of theme is
//! put into effect.

use std::sync::Arc;

use egui::{Color32, Frame, Id, Stroke, ThemePreference, Ui, Visuals};

use crate::ThemeChoice;

mod commands;
mod contrast;
mod files;
mod render;
mod roles;
mod stock;
#[cfg(test)]
mod tests;

pub(crate) use commands::{
    CMD_CHOOSE, CMD_COPY, CMD_DELETE, CMD_RENAME, CMD_RESET, CMD_SET_COLOUR, SharedThemes,
    ThemeMod, lock, themes_info,
};
pub(crate) use contrast::{PAIRS, contrast_ratio, readable_on};
pub(crate) use files::{Theme, Themes, base_from, base_id, colour_text};
pub(crate) use render::{line_colour, mesh_colour, palette, veil};
pub(crate) use roles::{Base, Role, RoleGroup, issue_role};
pub(crate) use stock::stock;

/// The width of the outline of the widget with the keyboard focus, in logical pixels.
const FOCUS_OUTLINE_WIDTH: f32 = 2.0;

/// How far the fill of a hovered button is from that of an idle one towards the text colour, in
/// steps of each channel.
const HOVERED_STEPS: u8 = 12;

/// The same distance for a pressed button.
const PRESSED_STEPS: u8 = 24;

/// The space between a panel's edge and its content, in logical pixels.
pub(crate) const PANEL_MARGIN: i8 = 8;

/// The space inside a button around its text, in logical pixels.
const BUTTON_PADDING: egui::Vec2 = egui::vec2(6.0, 3.0);

/// Draws a panel's content inside the margin every panel keeps.
pub(crate) fn panel<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new().inner_margin(PANEL_MARGIN).show(ui, add).inner
}

/// `from` with each channel moved `steps` towards that of `to`, and not past it.
fn towards(from: Color32, to: Color32, steps: u8) -> Color32 {
    let channel = |from: u8, to: u8| {
        if to >= from {
            from + steps.min(to - from)
        } else {
            from - steps.min(from - to)
        }
    };
    Color32::from_rgb(
        channel(from.r(), to.r()),
        channel(from.g(), to.g()),
        channel(from.b(), to.b()),
    )
}

/// The share of `text` that, laid over `surface`, comes nearest to `weak`, from the means of
/// their channels.
fn share_of(text: Color32, weak: Color32, surface: Color32) -> f32 {
    let mean = |colour: Color32| {
        let sum: u16 = [colour.r(), colour.g(), colour.b()]
            .map(u16::from)
            .iter()
            .sum();
        f32::from(sum) / 3.0
    };
    let whole = mean(text) - mean(surface);
    if whole == 0.0 {
        return 1.0;
    }
    ((mean(weak) - mean(surface)) / whole).clamp(0.0, 1.0)
}

/// The toolkit's visuals of `theme`: the toolkit's own look of the theme's base with the colours
/// of the roles.
///
/// The outline on the widget that has the keyboard focus is wider than the toolkit's. The toolkit
/// draws a focused widget with its `active` visuals, so that outline is the stroke of the
/// `active` widget style.
pub(crate) fn shell_visuals(theme: &Theme) -> Visuals {
    let mut visuals = match theme.base {
        Base::Dark => Visuals::dark(),
        Base::Light => Visuals::light(),
    };
    let colour = |role| theme.colour(role);
    let (text, button) = (colour(Role::Text), colour(Role::Button));
    let hovered = towards(button, text, HOVERED_STEPS);
    let pressed = towards(button, text, PRESSED_STEPS);
    visuals.panel_fill = colour(Role::Panel);
    visuals.window_fill = colour(Role::Panel);
    visuals.extreme_bg_color = colour(Role::Field);
    visuals.selection.bg_fill = colour(Role::Chosen);
    // The toolkit outlines a focused text field with this stroke.
    visuals.selection.stroke = Stroke::new(FOCUS_OUTLINE_WIDTH, text);
    visuals.weak_text_color = Some(colour(Role::WeakText));
    visuals.warn_fg_color = colour(Role::Warning);
    visuals.error_fg_color = colour(Role::Error);
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = colour(Role::Panel);
    widgets.noninteractive.weak_bg_fill = colour(Role::Panel);
    widgets.noninteractive.fg_stroke.color = text;
    for (style, fill) in [
        (&mut widgets.inactive, button),
        (&mut widgets.hovered, hovered),
        (&mut widgets.active, pressed),
        (&mut widgets.open, hovered),
    ] {
        style.bg_fill = fill;
        style.weak_bg_fill = fill;
        style.fg_stroke.color = text;
    }
    widgets.active.bg_stroke = Stroke::new(FOCUS_OUTLINE_WIDTH, colour(Role::Focus));
    if theme.base == Base::Light {
        // The fills of a field and of a box without a tick are near that of the panel, so a
        // line shows where they are.
        widgets.inactive.bg_stroke = Stroke::new(1.0, colour(Role::WeakText));
        // A greyed widget fades into the panel until its text is the weak text.
        visuals.disabled_alpha = share_of(text, colour(Role::WeakText), colour(Role::Panel));
    }
    visuals
}

/// Where the context keeps the themes in use.
fn in_use_id() -> Id {
    Id::unique("themes_in_use")
}

/// The stock theme whose look `look` is.
fn base_of(look: egui::Theme) -> Base {
    match look {
        egui::Theme::Dark => Base::Dark,
        egui::Theme::Light => Base::Light,
    }
}

/// The colour of `role` in the theme in use in `ctx`.
pub(crate) fn colour(ctx: &egui::Context, role: Role) -> Color32 {
    let base = base_of(ctx.theme());
    let in_use: Option<Arc<[Theme; 2]>> = ctx.data(|data| data.get_temp(in_use_id()));
    let theme = in_use
        .as_deref()
        .and_then(|themes| themes.iter().find(|theme| theme.base == base));
    theme.map_or_else(|| stock(base, role), |theme| theme.colour(role))
}

/// Installs the spacing and the visuals of both looks in `ctx`, keeps their themes there for
/// `colour` and makes the look of `choice` the one in use.
///
/// An own theme takes the place of the stock theme it starts from. One that `themes` does not
/// hold leaves both stock themes, with the look `themes` falls back to.
pub(crate) fn apply_theme(ctx: &egui::Context, choice: &ThemeChoice, themes: &Themes) {
    let mut in_use = [Theme::stock(Base::Dark), Theme::stock(Base::Light)];
    let preference = |base| match base {
        Base::Dark => ThemePreference::Dark,
        Base::Light => ThemePreference::Light,
    };
    let preference = match choice {
        ThemeChoice::System => ThemePreference::System,
        ThemeChoice::Light => ThemePreference::Light,
        ThemeChoice::Dark => ThemePreference::Dark,
        ThemeChoice::Own(name) => match themes.get(name) {
            Some(own) => {
                for theme in &mut in_use {
                    if theme.base == own.base {
                        theme.clone_from(own);
                    }
                }
                preference(own.base)
            }
            None => preference(themes.fallback()),
        },
    };
    ctx.all_styles_mut(|style| {
        style.spacing.button_padding = BUTTON_PADDING;
        // A scroll bar has its own room beside the content, so it lies over no control.
        style.spacing.scroll = egui::style::ScrollStyle::solid();
    });
    let [dark, light] = &in_use;
    ctx.set_visuals_of(egui::Theme::Dark, shell_visuals(dark));
    ctx.set_visuals_of(egui::Theme::Light, shell_visuals(light));
    ctx.data_mut(|data| data.insert_temp(in_use_id(), Arc::new(in_use)));
    ctx.set_theme(preference);
}
