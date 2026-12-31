// SPDX-License-Identifier: GPL-3.0-only
//! The named sections of the menus, which a mod places its commands into.

use crate::{Menu, MenuSection};

/// Making and opening a project.
pub const FILE_DOCUMENT: MenuSection = MenuSection::new("file.document");
/// Saving and exporting the project.
pub const FILE_SAVE: MenuSection = MenuSection::new("file.save");
/// Saving the print file.
pub const FILE_EXCHANGE: MenuSection = MenuSection::new("file.exchange");
/// What else mods add to File.
pub const FILE_MORE: MenuSection = MenuSection::new("file.more");
/// Quitting.
pub const FILE_QUIT: MenuSection = MenuSection::new("file.quit");
/// Undo and redo.
pub const EDIT_HISTORY: MenuSection = MenuSection::new("edit.history");
/// Cutting, copying, pasting and deleting.
pub const EDIT_DELETE: MenuSection = MenuSection::new("edit.delete");
/// Selecting.
pub const EDIT_SELECT: MenuSection = MenuSection::new("edit.select");
/// What else mods add to Edit.
pub const EDIT_MORE: MenuSection = MenuSection::new("edit.more");
/// Preferences.
pub const EDIT_PREFERENCES: MenuSection = MenuSection::new("edit.preferences");
/// Naming and grouping.
pub const OBJECT_GROUP: MenuSection = MenuSection::new("object.group");
/// Placing models on the plate.
pub const OBJECT_TRANSFORM: MenuSection = MenuSection::new("object.transform");
/// Changing the shape of a model.
pub const OBJECT_SHAPE: MenuSection = MenuSection::new("object.shape");
/// Supporting and repairing a model.
pub const OBJECT_SUPPORT: MenuSection = MenuSection::new("object.support");
/// What else mods add to Object.
pub const OBJECT_MORE: MenuSection = MenuSection::new("object.more");
/// Adding and removing steps.
pub const STEP_ADD: MenuSection = MenuSection::new("step.add");
/// Switching and ordering steps.
pub const STEP_ARRANGE: MenuSection = MenuSection::new("step.arrange");
/// What else mods add to Step.
pub const STEP_MORE: MenuSection = MenuSection::new("step.more");
/// Framing and moving the view.
pub const VIEW_NAVIGATION: MenuSection = MenuSection::new("view.navigation");
/// Cameras and named views.
pub const VIEW_CAMERA: MenuSection = MenuSection::new("view.camera");
/// Choosing the workspace.
pub const VIEW_WORKSPACE: MenuSection = MenuSection::new("view.workspace");
/// Showing and arranging panels.
pub const VIEW_PANELS: MenuSection = MenuSection::new("view.panels");
/// What else mods add to View.
pub const VIEW_MORE: MenuSection = MenuSection::new("view.more");
/// Finding a command.
pub const HELP_PALETTE: MenuSection = MenuSection::new("help.palette");
/// What else mods add to Help.
pub const HELP_MORE: MenuSection = MenuSection::new("help.more");

/// Every section a command can be placed into.
pub(crate) const PLACEABLE: [MenuSection; 25] = [
    FILE_DOCUMENT,
    FILE_SAVE,
    FILE_EXCHANGE,
    FILE_MORE,
    FILE_QUIT,
    EDIT_HISTORY,
    EDIT_DELETE,
    EDIT_SELECT,
    EDIT_MORE,
    EDIT_PREFERENCES,
    OBJECT_GROUP,
    OBJECT_TRANSFORM,
    OBJECT_SHAPE,
    OBJECT_SUPPORT,
    OBJECT_MORE,
    STEP_ADD,
    STEP_ARRANGE,
    STEP_MORE,
    VIEW_NAVIGATION,
    VIEW_CAMERA,
    VIEW_WORKSPACE,
    VIEW_PANELS,
    VIEW_MORE,
    HELP_PALETTE,
    HELP_MORE,
];

/// The section that takes a command placed into a menu as a whole.
pub(crate) fn closing_section(menu: Menu) -> MenuSection {
    match menu {
        Menu::File => FILE_MORE,
        Menu::Edit => EDIT_MORE,
        Menu::Object => OBJECT_MORE,
        Menu::Step => STEP_MORE,
        Menu::View => VIEW_MORE,
        Menu::Help => HELP_MORE,
    }
}
