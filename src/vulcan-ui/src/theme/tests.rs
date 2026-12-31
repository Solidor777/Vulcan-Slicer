// SPDX-License-Identifier: GPL-3.0-only
//! Tests for the interface themes.

use egui::Color32;

use super::*;
use crate::fixtures::scratch_dir;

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
        let base = if dark { Base::Dark } else { Base::Light };
        let v = shell_visuals(&Theme::stock(base));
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
    let themes = Themes::load(&scratch_dir(), Base::Dark);
    apply_theme(&ctx, &ThemeChoice::Dark, &themes);
    assert_eq!(ctx.theme(), egui::Theme::Dark);
    apply_theme(&ctx, &ThemeChoice::Light, &themes);
    assert_eq!(ctx.theme(), egui::Theme::Light);
    for (look, base) in [
        (egui::Theme::Dark, Base::Dark),
        (egui::Theme::Light, Base::Light),
    ] {
        let visuals = ctx.style_of(look).visuals.clone();
        assert_eq!(visuals, shell_visuals(&Theme::stock(base)));
    }
}

/// How far apart two colours look: their distance in OKLab, where black to white is 1.
///
/// Source: Björn Ottosson, "A perceptual color space for image processing", 2020.
fn oklab_distance(a: Color32, b: Color32) -> f64 {
    let oklab = |colour: Color32| {
        let [r, g, b] = [colour.r(), colour.g(), colour.b()].map(|channel| {
            let c = f64::from(channel) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
        [
            0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
            1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
            0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
        ]
    };
    let (a, b) = (oklab(a), oklab(b));
    let squares = a.iter().zip(&b).map(|(a, b)| (a - b) * (a - b));
    squares.sum::<f64>().sqrt()
}

/// Every text and mark of both stock themes has the contrast it needs on its surface.
#[test]
fn the_stock_themes_can_be_read() {
    for base in [Base::Dark, Base::Light] {
        for &(a, b, least) in PAIRS {
            let ratio = contrast_ratio(stock(base, a), stock(base, b));
            assert!(ratio >= least, "{base:?} {a:?} on {b:?}: {ratio}");
        }
    }
}

/// A mark painted on a model looks unlike the model, chosen or not.
#[test]
fn marks_on_a_model_differ_from_it() {
    let marks = [
        Role::Island,
        Role::Overhang,
        Role::Trap,
        Role::Cup,
        Role::Paint,
        Role::Face,
    ];
    for base in [Base::Dark, Base::Light] {
        for mark in marks {
            for model in [Role::Model, Role::Selected] {
                let distance = oklab_distance(stock(base, mark), stock(base, model));
                assert!(
                    distance >= 0.10,
                    "{base:?} {mark:?} on {model:?}: {distance}"
                );
            }
        }
    }
}

/// A saved theme reads back the same, and the colours it does not name are the stock ones.
#[test]
fn a_theme_file_reads_back() {
    let folder = scratch_dir();
    let written = Theme {
        name: "Night".to_owned(),
        base: Base::Dark,
        own: [(Role::Paint, Color32::from_rgb(1, 2, 3))].into(),
    };
    let mut themes = Themes::load(&folder, Base::Dark);
    themes.save(&written).unwrap();
    let themes = Themes::load(&folder, Base::Dark);
    let read = themes.get("Night").unwrap();
    assert_eq!(*read, written);
    assert_eq!(read.colour(Role::Panel), stock(Base::Dark, Role::Panel));
}

/// A theme file that cannot be read is listed and keeps its bytes, also when a theme that would
/// have its file name is saved.
#[test]
fn an_unreadable_theme_is_named_and_left() {
    let folder = scratch_dir();
    let broken = folder.join("themes").join("broken.json");
    std::fs::create_dir_all(folder.join("themes")).unwrap();
    std::fs::write(&broken, "{").unwrap();
    let mut themes = Themes::load(&folder, Base::Dark);
    assert_eq!(themes.unusable().len(), 1);
    let mut other = Theme::stock(Base::Light);
    other.name = "broken".to_owned();
    themes.save(&other).unwrap();
    assert_eq!(std::fs::read(&broken).unwrap(), b"{");
}
