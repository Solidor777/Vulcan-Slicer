// SPDX-License-Identifier: GPL-3.0-only
//! Tests for the menu skeleton.

use std::collections::BTreeSet;

use super::{MENUS, SectionSpec, Slot};
use crate::Menu;
use crate::sections::PLACEABLE;

/// Every section of `sections`, submenu sections included.
fn all_sections(sections: &'static [SectionSpec]) -> Vec<&'static SectionSpec> {
    let mut found = Vec::new();
    for section in sections {
        found.push(section);
        for slot in section.slots {
            if let Slot::Submenu(sub) = slot {
                found.extend(all_sections(sub.sections));
            }
        }
    }
    found
}

/// The menus stand in the bar order.
#[test]
fn the_bar_order_is_file_edit_object_step_view_help() {
    let order: Vec<Menu> = MENUS.iter().map(|spec| spec.menu).collect();
    let expected = [
        Menu::File,
        Menu::Edit,
        Menu::Object,
        Menu::Step,
        Menu::View,
        Menu::Help,
    ];
    assert_eq!(order, expected);
}

/// The ids the skeleton names are exactly the ids a mod may place into, each once.
#[test]
fn every_named_section_is_placeable_once_and_every_placeable_section_is_named() {
    let named: Vec<&str> = MENUS
        .iter()
        .flat_map(|spec| all_sections(spec.sections))
        .filter_map(|section| section.id.map(|id| id.id()))
        .collect();
    let unique: BTreeSet<&str> = named.iter().copied().collect();
    assert_eq!(named.len(), unique.len());
    let placeable: BTreeSet<&str> = PLACEABLE.iter().map(|section| section.id()).collect();
    assert_eq!(unique, placeable);
}

/// A submenu holds no submenu.
#[test]
fn no_submenu_holds_a_submenu() {
    let mut nested = Vec::new();
    for spec in &MENUS {
        for section in spec.sections {
            for slot in section.slots {
                let Slot::Submenu(sub) = slot else { continue };
                for inner in sub.sections {
                    if inner
                        .slots
                        .iter()
                        .any(|slot| matches!(slot, Slot::Submenu(_)))
                    {
                        nested.push(sub.title);
                    }
                }
            }
        }
    }
    assert!(nested.is_empty(), "{nested:?}");
}
