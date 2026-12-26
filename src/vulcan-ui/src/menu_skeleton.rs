// SPDX-License-Identifier: GPL-3.0-only
//! The fixed skeleton of the menu bar: the menus in bar order, the sections of each, the
//! submenus and the lists the shell fills itself.
//!
//! The skeleton holds no command. A command sits in a section because a mod placed it
//! there; a section a mod never filled is not drawn.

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
    /// The steps that Add step also offers in the Object menu, each as its kind's name.
    Steps,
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
            named(EDIT_DELETE, &[Slot::Placed]),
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
            named(OBJECT_GROUP, &[Slot::Placed]),
            named(OBJECT_TRANSFORM, &[Slot::Placed]),
            named(
                OBJECT_MORE,
                &[Slot::Placed, Slot::Dynamic(DynamicList::Steps)],
            ),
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
            named(VIEW_MORE, &[Slot::Placed]),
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
