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
pub struct Icon(pub char);

impl Icon {
    /// A blank file, for the new command.
    pub const NEW: Icon = Icon('\u{f15b}');
    /// An open folder, for the open command.
    pub const OPEN: Icon = Icon('\u{f07c}');
    /// A floppy disk, for the save command.
    pub const SAVE: Icon = Icon('\u{f0c7}');
    /// An arrow turning left, for the undo command.
    pub const UNDO: Icon = Icon('\u{f2ea}');
    /// An arrow turning right, for the redo command.
    pub const REDO: Icon = Icon('\u{f2f9}');
    /// A magnifying glass, for finding a command.
    pub const PALETTE: Icon = Icon('\u{f002}');
    /// A gear, for the settings window.
    pub const PREFERENCES: Icon = Icon('\u{f013}');
    /// An arrow pointer, for the Select tool.
    pub const ARROW_POINTER: Icon = Icon('\u{f245}');

    /// A cube, for models.
    pub const CUBE: Icon = Icon('\u{f1b2}');

    /// A magnet, for snapping.
    pub const MAGNET: Icon = Icon('\u{f076}');

    /// Four arrows pointing up, down, left and right, for the Move tool.
    pub const UP_DOWN_LEFT_RIGHT: Icon = Icon('\u{f0b2}');
    /// A circular arrow, for the Turn tool.
    pub const ROTATE: Icon = Icon('\u{f2f1}');
    /// Two arrows pointing to opposite corners, for the Scale tool.
    pub const UP_RIGHT_AND_DOWN_LEFT_FROM_CENTER: Icon = Icon('\u{f424}');
    /// Four arrows pointing outwards to the corners, for framing the view.
    pub const EXPAND: Icon = Icon('\u{f065}');

    /// Every icon the interface ships.
    pub const ALL: [Icon; 14] = [
        Icon::NEW,
        Icon::OPEN,
        Icon::SAVE,
        Icon::UNDO,
        Icon::REDO,
        Icon::PALETTE,
        Icon::PREFERENCES,
        Icon::ARROW_POINTER,
        Icon::CUBE,
        Icon::MAGNET,
        Icon::UP_DOWN_LEFT_RIGHT,
        Icon::ROTATE,
        Icon::UP_RIGHT_AND_DOWN_LEFT_FROM_CENTER,
        Icon::EXPAND,
    ];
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
