// SPDX-License-Identifier: GPL-3.0-only
//! Tests of how a menu entry is drawn.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use vulcan_cmd::engine::{Engine, EngineConfig};
use vulcan_cmd::{CheckKind, Mod, Platform};
use vulcan_task::PoolConfig;

use super::{EntryLook, MenuBar, MenuEntry, entry_response};
use crate::dock::Workspace;
use crate::fixtures::scratch_dir;
use crate::navigation::NavigationMap;
use crate::panel_context::PanelEnv;
use crate::preview::PreviewUiMod;
use crate::shell_mod::{self, Bus};
use crate::shell_ui_mod::ShellUiMod;
use crate::support::SupportUiMod;
use crate::theme::{self, ThemeMod, Themes};
use crate::view3d::View3dText;
use crate::{
    GraphUiMod, ListsUiMod, Menu, Strings, TextKey, ThemeChoice, UiMod, UiRegistry, View3dUiMod,
};

/// The entries of `menu`, with the commands and the menus of the whole program.
fn with_bar<R>(read: impl FnOnce(&MenuBar<'_>) -> R) -> R {
    let folder = scratch_dir();
    let bus = Bus::default();
    let view = View3dUiMod::default();
    let themes = Themes::load(&folder, theme::Base::Dark);
    let themes = Arc::new(Mutex::new(themes));
    let mut mods: Vec<Box<dyn Mod>> = vec![Box::new(ListsUiMod), Box::new(view.clone())];
    mods.push(Box::new(PreviewUiMod));
    mods.extend(shell_mod::window_mods(&bus));
    mods.push(Box::new(ThemeMod(themes)));
    #[cfg(feature = "profile")]
    mods.push(Box::new(crate::ProfilerUiMod));
    let engine = Engine::new(EngineConfig {
        data: folder.join("data"),
        pool: PoolConfig {
            workers: 2,
            screen_workers: 0,
        },
        memory_limit_bytes: None,
        mods,
        steps: Vec::new(),
        pictures: None,
    })
    .unwrap();
    let graph = GraphUiMod::default();
    let ui_mods: &[&dyn UiMod] = &[
        &ShellUiMod,
        &ListsUiMod,
        &view,
        &graph,
        &PreviewUiMod,
        &SupportUiMod,
        #[cfg(feature = "profile")]
        &crate::ProfilerUiMod,
    ];
    let placements = UiRegistry::build(engine.session().registry(), ui_mods).unwrap();
    let strings = Strings::new(Arc::clone(engine.session().registry()));
    let navigation = NavigationMap::default();
    let toggles = shell_mod::toggles().collect::<BTreeMap<_, _>>();
    let env = PanelEnv {
        engine: &engine,
        strings: &strings,
        navigation: &navigation,
        toggles: &toggles,
        graph: &graph,
        platform: Platform::current(),
        gpu: None,
        keys_blocked: false,
        recent: &[],
    };
    read(&MenuBar {
        env,
        placements: &placements,
        recent: &[],
        visible: &[],
        view: &view,
        workspace: Workspace::Prepare,
    })
}

/// The text of each entry of `entries`, with a dash for a line.
fn texts(entries: &[MenuEntry]) -> Vec<&str> {
    entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Item { text, .. }
            | MenuEntry::With { text, .. }
            | MenuEntry::Recent { text, .. }
            | MenuEntry::Note { text } => text.as_str(),
            MenuEntry::Group { label, .. } => label.as_str(),
            MenuEntry::Separator => "-",
        })
        .collect()
}

#[test]
fn the_two_ways_to_save_have_two_names() {
    with_bar(|bar| {
        let file = bar.entries(Menu::File);
        let saving = ["Save", "Save as…", "Export…", "-", "Save print…"];
        let texts = texts(&file);
        assert!(texts.windows(5).any(|lines| lines == saving), "{texts:?}");
    });
}

/// Before a slice the View menu greys what the view's own menus grey, and says why.
#[test]
fn the_view_menu_greys_what_the_view_cannot_show_yet() {
    with_bar(|bar| {
        let view = bar.entries(Menu::View);
        for (menu, choice) in [("Models or layers", "Sliced layers"), ("Colours", "Peel")] {
            let choices = view.iter().find_map(|entry| match entry {
                MenuEntry::Group { label, entries } if label == menu => Some(entries),
                _ => None,
            });
            let found = choices.into_iter().flatten().find_map(|entry| match entry {
                MenuEntry::Item {
                    text,
                    enabled,
                    reason,
                    ..
                } if text == choice => Some((*enabled, reason.as_deref())),
                _ => None,
            });
            let first = View3dText::SliceFirst.english();
            assert_eq!(found, Some((false, Some(first))), "{choice}");
        }
    });
}

/// Every command a person can run stands in a named part of a menu.
#[test]
fn every_built_in_command_has_a_place() {
    with_bar(|bar| {
        let unplaced = bar.unplaced_groups();
        assert!(unplaced.is_empty(), "{unplaced:#?}");
    });
}

/// A menu of long entries, many times what one column of a low window holds, keeps every entry on
/// one line.
#[test]
fn a_menu_in_columns_keeps_every_entry_on_one_line() {
    with_bar(|bar| {
        let names: Vec<String> = (0..60)
            .map(|number| format!("Set the colour of part {number}"))
            .collect();
        let entries: Vec<MenuEntry> = names
            .iter()
            .map(|name| MenuEntry::Note { text: name.clone() })
            .collect();
        let session = bar.env.session();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1280.0, 480.0))
            .build_ui(|ui| {
                ui.menu_button("Object", |ui| {
                    super::draw(ui, session, &entries, &mut Vec::new(), &mut Vec::new());
                });
            });
        harness.get_by_label("Object").click();
        harness.run();
        harness.run();
        for name in &names {
            let rect = harness.get_by_label(name).rect();
            let one_line = rect.height() < 30.0 && rect.width() > 100.0;
            assert!(one_line, "{name}: {rect:?}");
        }
    });
}

/// The number of rectangle outlines in `shape` whose stroke is `stroke`.
fn outlines(shape: &egui::Shape, stroke: egui::Stroke) -> usize {
    match shape {
        egui::Shape::Rect(rect) if rect.stroke == stroke => 1,
        egui::Shape::Vec(shapes) => shapes.iter().map(|shape| outlines(shape, stroke)).sum(),
        _ => 0,
    }
}

/// Draws one checked entry for a frame, in the style the toolkit gives a menu, with the keyboard focus on it when `focused`, and returns
/// how many outlines in the focus stroke of `dark` or light look the frame drew.
fn focus_outlines(dark: bool, focused: bool) -> usize {
    let ctx = egui::Context::default();
    let (choice, base) = if dark {
        (ThemeChoice::Dark, theme::Base::Dark)
    } else {
        (ThemeChoice::Light, theme::Base::Light)
    };
    let themes = theme::Themes::load(&scratch_dir(), base);
    theme::apply_theme(&ctx, &choice, &themes);
    let look = EntryLook {
        text: "Move Tool",
        shortcut: None,
        enabled: true,
        check: Some((CheckKind::Choice, true)),
        reason: None,
        gutter: false,
    };
    let id = std::cell::Cell::new(None);
    let frame = |ctx: &egui::Context| {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::containers::menu::menu_style(ui.style_mut());
            id.set(Some(entry_response(ui, &look).id));
        });
        output.textures_delta.clear();
        output
    };
    frame(&ctx);
    if focused {
        ctx.memory_mut(|memory| memory.request_focus(id.get().unwrap()));
    }
    frame(&ctx);
    let output = frame(&ctx);
    let stroke = theme::shell_visuals(&theme::Theme::stock(base))
        .widgets
        .active
        .bg_stroke;
    output
        .shapes
        .iter()
        .map(|clipped| outlines(&clipped.shape, stroke))
        .sum()
}

/// A checked entry with the keyboard focus carries the focus outline of the theme, in both looks,
/// and the same entry without the focus carries none.
#[test]
fn a_focused_checked_entry_carries_the_focus_outline() {
    for dark in [true, false] {
        assert_eq!(focus_outlines(dark, false), 0, "dark: {dark}");
        assert_eq!(focus_outlines(dark, true), 1, "dark: {dark}");
    }
}
