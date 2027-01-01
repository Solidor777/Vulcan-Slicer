// SPDX-License-Identifier: GPL-3.0-only
//! The fixed skeleton of the menu bar: the menus in bar order, the sections of each, the
//! submenus and the lists the shell fills itself.
//!
//! A command sits in a section because a mod placed it there, or because the skeleton names it:
//! the built-in sections that list commands among tools and kinds of step name each. A section
//! with no entry is not drawn.

use vulcan_graph::scene::{FILL, HOLES, HOLLOW, REPAIR, SKIN};

use crate::sections::*;
use crate::{Menu, MenuSection, Text};

#[cfg(test)]
mod tests;

/// One menu of the bar.
#[derive(Debug)]
pub(crate) struct MenuSpec {
    /// The menu.
    pub(crate) menu: Menu,
    /// The text of the menu's title.
    pub(crate) title: Text,
    /// The sections of the menu, top to bottom.
    pub(crate) sections: &'static [SectionSpec],
    /// Whether the menu stays open after a click on a marked entry, so several settings can be
    /// changed in one visit. A click outside the menu, Escape and a click on an unmarked entry
    /// still close it.
    pub(crate) keep_open: bool,
}

/// One section of a menu or a submenu.
#[derive(Debug)]
pub(crate) struct SectionSpec {
    /// The id a mod places entries under. `None` for a section only the shell fills.
    pub(crate) id: Option<MenuSection>,
    /// What the section holds, top to bottom.
    pub(crate) slots: &'static [Slot],
}

/// One place within a section.
#[derive(Debug)]
pub(crate) enum Slot {
    /// The commands mods placed in the section, in placement order.
    Placed,
    /// The command with this id.
    Command(&'static str),
    /// The tool of the 3D view with this id.
    Tool(&'static str),
    /// The entry that adds a step of the kind with this id to the selected model.
    Kind(&'static str),
    /// A submenu.
    Submenu(SubmenuSpec),
    /// A list the shell builds from its own state.
    Dynamic(DynamicList),
}

/// A submenu: its title and its sections. A submenu holds no submenu.
#[derive(Debug)]
pub(crate) struct SubmenuSpec {
    /// The text of the submenu's title.
    pub(crate) title: Text,
    /// The sections of the submenu, top to bottom.
    pub(crate) sections: &'static [SectionSpec],
}

/// A list of entries the shell builds from its own state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DynamicList {
    /// The recently opened projects.
    Recent,
    /// The panels of the window.
    Panels,
}

/// A section that mods place entries into.
const fn named(id: MenuSection, slots: &'static [Slot]) -> SectionSpec {
    SectionSpec {
        id: Some(id),
        slots,
    }
}

/// A section only the shell fills.
const fn shell_only(slots: &'static [Slot]) -> SectionSpec {
    SectionSpec { id: None, slots }
}

/// A slot that holds a submenu.
const fn submenu(title: Text, sections: &'static [SectionSpec]) -> Slot {
    Slot::Submenu(SubmenuSpec { title, sections })
}

/// The menus of the bar, left to right.
pub(crate) const MENUS: [MenuSpec; 6] = [
    MenuSpec {
        menu: Menu::File,
        title: Text::MenuFile,
        sections: &[
            named(
                FILE_DOCUMENT,
                &[
                    Slot::Placed,
                    submenu(
                        Text::MenuOpenRecent,
                        &[shell_only(&[Slot::Dynamic(DynamicList::Recent)])],
                    ),
                ],
            ),
            named(FILE_SAVE, &[Slot::Placed]),
            named(FILE_EXCHANGE, &[Slot::Placed]),
            named(FILE_MORE, &[Slot::Placed]),
            named(FILE_QUIT, &[Slot::Placed]),
        ],
        keep_open: false,
    },
    MenuSpec {
        menu: Menu::Edit,
        title: Text::MenuEdit,
        sections: &[
            named(EDIT_HISTORY, &[Slot::Placed]),
            named(
                EDIT_DELETE,
                &[
                    Slot::Command("clipboard.cut"),
                    Slot::Command("clipboard.copy"),
                    Slot::Command("clipboard.paste"),
                    Slot::Command("object.copy"),
                    Slot::Command("object.delete"),
                    Slot::Placed,
                ],
            ),
            named(EDIT_SELECT, &[Slot::Placed]),
            named(EDIT_MORE, &[Slot::Placed]),
            named(EDIT_PREFERENCES, &[Slot::Placed]),
        ],
        keep_open: false,
    },
    MenuSpec {
        menu: Menu::Object,
        title: Text::MenuObject,
        sections: &[
            named(
                OBJECT_TRANSFORM,
                &[
                    Slot::Command("object.move"),
                    Slot::Command("object.turn"),
                    Slot::Command("object.scale"),
                    Slot::Tool("lay_on_face"),
                    Slot::Command("object.drop"),
                    Slot::Command("object.move_in"),
                    Slot::Command("object.scale_to_fit"),
                    Slot::Command("shape.lay_on_cut"),
                    Slot::Command("plate.arrange"),
                    Slot::Command("plate.fill"),
                    Slot::Command("plate.exposure_test"),
                    Slot::Placed,
                ],
            ),
            named(
                OBJECT_SHAPE,
                &[
                    Slot::Kind(HOLLOW),
                    Slot::Kind(HOLES),
                    Slot::Kind(FILL),
                    Slot::Kind(SKIN),
                    Slot::Tool("cut"),
                    Slot::Tool("attach"),
                    Slot::Command("object.detach"),
                    submenu(
                        Text::MenuCombine,
                        &[shell_only(&[
                            Slot::Command("shape.join"),
                            Slot::Command("shape.subtract"),
                            Slot::Command("shape.intersect"),
                        ])],
                    ),
                    Slot::Placed,
                ],
            ),
            named(
                OBJECT_SUPPORT,
                &[
                    submenu(
                        Text::MenuSupports,
                        &[shell_only(&[
                            Slot::Command("support.add"),
                            Slot::Command("support.remove"),
                            Slot::Command("support.brace"),
                            Slot::Command("support.mirror"),
                        ])],
                    ),
                    Slot::Kind(REPAIR),
                    Slot::Placed,
                ],
            ),
            named(
                OBJECT_GROUP,
                &[
                    Slot::Command("object.rename"),
                    Slot::Command("object.copy"),
                    submenu(
                        Text::MenuGrouping,
                        &[shell_only(&[
                            Slot::Command("object.group"),
                            Slot::Command("object.ungroup"),
                            Slot::Command("object.set_parent"),
                            Slot::Command("object.separate"),
                        ])],
                    ),
                    Slot::Command("object.set_colour"),
                    Slot::Command("object.set_visible"),
                    Slot::Placed,
                ],
            ),
            named(OBJECT_MORE, &[Slot::Placed]),
        ],
        keep_open: false,
    },
    MenuSpec {
        menu: Menu::Step,
        title: Text::MenuStep,
        sections: &[
            named(STEP_ADD, &[Slot::Placed]),
            named(STEP_ARRANGE, &[Slot::Placed]),
            named(STEP_MORE, &[Slot::Placed]),
        ],
        keep_open: false,
    },
    MenuSpec {
        menu: Menu::View,
        title: Text::MenuView,
        sections: &[
            named(VIEW_NAVIGATION, &[Slot::Placed]),
            named(VIEW_CAMERA, &[Slot::Placed]),
            named(VIEW_WORKSPACE, &[Slot::Placed]),
            named(
                VIEW_PANELS,
                &[
                    Slot::Placed,
                    submenu(
                        Text::MenuPanels,
                        &[shell_only(&[Slot::Dynamic(DynamicList::Panels)])],
                    ),
                ],
            ),
            named(
                VIEW_MORE,
                &[
                    Slot::Placed,
                    Slot::Command("view.layer"),
                    Slot::Command("view.show"),
                    Slot::Command("view.pick_other"),
                    submenu(
                        Text::MenuIssues,
                        &[shell_only(&[
                            Slot::Command("issue.next"),
                            Slot::Command("issue.previous"),
                            Slot::Command("issue.show_all"),
                            Slot::Command("issue.close"),
                        ])],
                    ),
                ],
            ),
        ],
        keep_open: true,
    },
    MenuSpec {
        menu: Menu::Help,
        title: Text::MenuHelp,
        sections: &[
            named(HELP_PALETTE, &[Slot::Placed]),
            named(HELP_MORE, &[Slot::Placed]),
        ],
        keep_open: false,
    },
];
