// SPDX-License-Identifier: GPL-3.0-only
//! Tests for the interface themes.

use egui::Color32;

use super::*;

/// The contrast ratio follows the WCAG 2.x formula and does not depend on the order.
#[test]
fn contrast_ratio_matches_the_wcag_formula() {
    assert!((contrast_ratio(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 1e-9);
    assert!((contrast_ratio(Color32::WHITE, Color32::BLACK) - 21.0).abs() < 1e-9);
    let grey = Color32::from_rgb(119, 119, 119);
    assert!((contrast_ratio(grey, Color32::WHITE) - 4.48).abs() < 0.01);
    assert!((contrast_ratio(Color32::RED, Color32::RED) - 1.0).abs() < 1e-9);
}

/// The focus outline is at least 2 logical pixels wide and has a contrast of at least 3 against
/// the panel and window fills of its theme.
#[test]
fn the_focus_outline_is_wide_and_visible_in_both_themes() {
    for dark in [false, true] {
        let v = shell_visuals(dark);
        let stroke = v.widgets.active.bg_stroke;
        assert!(stroke.width >= 2.0);
        assert!(
            contrast_ratio(stroke.color, v.panel_fill) >= 3.0,
            "dark {dark}"
        );
        assert!(
            contrast_ratio(stroke.color, v.window_fill) >= 3.0,
            "dark {dark}"
        );
    }
}

/// Applying a choice puts that look in use and gives both looks the shell's visuals.
#[test]
fn applying_a_theme_installs_both_looks_and_selects_one() {
    let ctx = egui::Context::default();
    apply_theme(&ctx, ThemeChoice::Dark);
    assert_eq!(ctx.theme(), Theme::Dark);
    apply_theme(&ctx, ThemeChoice::Light);
    assert_eq!(ctx.theme(), Theme::Light);
    for (theme, dark) in [(Theme::Dark, true), (Theme::Light, false)] {
        let stroke = ctx.style_of(theme).visuals.widgets.active.bg_stroke;
        assert_eq!(stroke, shell_visuals(dark).widgets.active.bg_stroke);
    }
}
