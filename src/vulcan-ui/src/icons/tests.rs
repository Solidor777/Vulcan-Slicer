// SPDX-License-Identifier: GPL-3.0-only
//! Tests for the bundled icon font.

use super::*;

/// Runs one headless pass on `ctx`, so that the fonts queued on it load.
fn run_one_pass(ctx: &egui::Context) {
    let output = ctx.run_ui(egui::RawInput::default(), |_ui| {});
    output.drop_without_applying_deltas();
}

/// Whether the fonts of `ctx` hold a glyph for `ch` in the family of `font`.
fn has_glyph(ctx: &egui::Context, font: &egui::FontId, ch: char) -> bool {
    ctx.fonts_mut(|fonts| fonts.has_glyph(font, ch))
}

/// Every icon has a glyph in the bundled font.
#[test]
fn every_icon_has_a_glyph_in_the_bundled_font() {
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let font = egui::FontId::new(16.0, egui::FontFamily::Name(ICON_FAMILY.into()));
    run_one_pass(&ctx);
    for icon in Icon::ALL {
        assert!(has_glyph(&ctx, &font, icon.0), "{:x}", icon.0 as u32);
    }
}

/// The key symbols of the macOS shortcut labels have glyphs in the text families.
#[test]
fn the_modifier_key_symbols_have_glyphs_in_the_text_families() {
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    run_one_pass(&ctx);
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let font = egui::FontId::new(14.0, family);
        for ch in ['⌃', '⌥', '⇧', '⌘'] {
            assert!(has_glyph(&ctx, &font, ch), "{:x}", ch as u32);
        }
    }
}

/// The symbol font's licence ships beside it.
#[test]
fn the_symbol_font_licence_ships_beside_the_font() {
    let licence = include_str!("../../assets/noto-sans-symbols-2/OFL.txt");
    assert!(licence.contains("SIL Open Font License, Version 1.1"));
}

/// The licence ships beside the font and names the licences of the font and the icons.
#[test]
fn the_licence_ships_beside_the_font() {
    let licence = include_str!("../../assets/font-awesome/LICENSE.txt");
    assert!(licence.contains("SIL OFL 1.1"));
    assert!(licence.contains("CC BY 4.0"));
}
