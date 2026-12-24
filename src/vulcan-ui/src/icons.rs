// SPDX-License-Identifier: GPL-3.0-only
//! The bundled icon font and the icons the interface draws from it.
//!
//! The font is the solid style of the free edition of an open icon set, shipped under the
//! assets folder with its licence. Each icon is one private-use code point of that font.

#[cfg(test)]
mod tests;

/// The name of the font family that holds the icon font.
pub(crate) const ICON_FAMILY: &str = "icons";

/// The bytes of the bundled icon font.
const ICON_FONT: &[u8] = include_bytes!("../assets/font-awesome/fa-solid-900.otf");

/// The name of the font that supplies the modifier-key symbols the macOS shortcut labels use.
const SYMBOL_FONT_NAME: &str = "modifier-symbols";

/// The bytes of the bundled symbol font. It draws the command, option and shift key symbols,
/// which neither the toolkit's default fonts nor the icon font hold.
const SYMBOL_FONT: &[u8] =
    include_bytes!("../assets/noto-sans-symbols-2/NotoSansSymbols2-Regular.ttf");

/// An icon: the code point of its glyph in the bundled icon font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Icon(pub(crate) char);

impl Icon {
    /// An open folder, for an imported file.
    pub(crate) const OPEN: Icon = Icon('\u{f07c}');
    /// An arrow turning left, for putting a value back.
    pub(crate) const UNDO: Icon = Icon('\u{f2ea}');
    /// A cube, for models.
    pub(crate) const CUBE: Icon = Icon('\u{f1b2}');
    /// Four arrows pointing up, down, left and right, for a step.
    pub(crate) const UP_DOWN_LEFT_RIGHT: Icon = Icon('\u{f0b2}');

    /// Every icon named here.
    #[cfg(test)]
    pub(crate) const ALL: [Icon; 4] =
        [Icon::OPEN, Icon::UNDO, Icon::CUBE, Icon::UP_DOWN_LEFT_RIGHT];
}

/// Adds the icon font to `ctx` as the font family named by `ICON_FAMILY`, and the symbol font as a
/// last-resort fallback of the proportional and monospace families. The icon font also backs
/// those two families, for the control-key symbol it holds. The default fonts stay first.
///
/// The macOS shortcut labels (`Chord::label`) are made of the control, option, shift and command
/// key symbols, so a font must hold them or the labels draw as empty boxes.
pub(crate) fn install_fonts(ctx: &egui::Context) {
    let fallback = |family| egui::epaint::text::InsertFontFamily {
        family,
        priority: egui::epaint::text::FontPriority::Lowest,
    };
    let icons = egui::epaint::text::InsertFontFamily {
        family: egui::FontFamily::Name(ICON_FAMILY.into()),
        priority: egui::epaint::text::FontPriority::Highest,
    };
    ctx.add_font(egui::FontInsert::new(
        ICON_FAMILY,
        egui::FontData::from_static(ICON_FONT),
        vec![
            icons,
            fallback(egui::FontFamily::Proportional),
            fallback(egui::FontFamily::Monospace),
        ],
    ));
    ctx.add_font(egui::FontInsert::new(
        SYMBOL_FONT_NAME,
        egui::FontData::from_static(SYMBOL_FONT),
        vec![
            fallback(egui::FontFamily::Proportional),
            fallback(egui::FontFamily::Monospace),
        ],
    ));
}
