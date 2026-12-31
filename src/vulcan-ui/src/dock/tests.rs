// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the dock: hiding panels, the layouts file, a new panel and the panel focus.

use super::*;
use crate::fixtures::{ScratchDir, scratch_dir, strings};

fn p(id: &str) -> PanelId {
    PanelId::parse(id).unwrap()
}

fn slots() -> [Slots; 4] {
    let prepare = Slots {
        centre: vec![p("t.view")],
        bottom: vec![p("t.problems")],
        right: vec![vec![p("t.objects"), p("t.history")], vec![p("t.settings")]],
        shares: [0.2, 0.6, 0.2],
        ..Slots::default()
    };
    let support = Slots {
        centre: vec![p("t.view")],
        right: vec![vec![p("t.settings")]],
        shares: [0.2, 0.6, 0.2],
        ..Slots::default()
    };
    let preview = Slots {
        centre: vec![p("t.view")],
        right: vec![vec![p("t.settings")]],
        shares: [0.2, 0.6, 0.2],
        ..Slots::default()
    };
    let graph = Slots {
        left: vec![vec![p("t.view")]],
        centre: vec![p("t.graph")],
        right: vec![vec![p("t.settings")]],
        shares: [0.35, 0.45, 0.2],
        ..Slots::default()
    };
    [prepare, support, preview, graph]
}

fn fresh() -> (ScratchDir, PathBuf, Dock) {
    let scratch = scratch_dir();
    let path = scratch.join(LAYOUTS_FILE);
    let (dock, messages) = Dock::load(path.clone(), slots(), &strings());
    assert!(messages.is_empty(), "{messages:?}");
    (scratch, path, dock)
}

#[test]
fn a_new_panel_keeps_a_saved_layout() {
    let (_scratch, path, mut dock) = fresh();
    assert!(dock.toggle(&p("t.history")));
    assert_eq!(dock.save(), Ok(true));
    let mut more = slots();
    more[0].right[1].push(p("t.tasks"));
    more[0].left = vec![vec![p("t.tools")]];
    let (again, messages) = Dock::load(path, more, &strings());
    assert!(messages.is_empty(), "{messages:?}");
    assert!(!again.is_visible(&p("t.history")));
    assert!(again.same_tab_group(&p("t.settings"), &p("t.tasks")));
    assert!(again.is_visible(&p("t.tasks")));
    assert_eq!(again.visible_panels()[0], p("t.tools"));
}

#[test]
fn each_workspace_keeps_its_own_layout() {
    let (_scratch, path, mut dock) = fresh();
    dock.toggle(&p("t.settings"));
    dock.show_workspace(Workspace::Graph);
    assert!(dock.is_visible(&p("t.settings")));
    assert!(!dock.toggle(&p("t.graph")));
    dock.toggle(&p("t.view"));
    assert_eq!(dock.save(), Ok(true));
    let (mut again, _) = Dock::load(path, slots(), &strings());
    assert!(!again.is_visible(&p("t.settings")));
    assert!(again.is_visible(&p("t.view")));
    again.show_workspace(Workspace::Graph);
    assert!(!again.is_visible(&p("t.view")));
    again.reset();
    assert!(again.is_visible(&p("t.view")));
}

#[test]
fn a_panel_that_is_not_installed_leaves_the_rest_of_the_layout() {
    let (_scratch, path, mut dock) = fresh();
    dock.toggle(&p("t.problems"));
    dock.save().unwrap();
    let mut fewer = slots();
    fewer[0].right.pop();
    let (narrow, messages) = Dock::load(path, fewer, &strings());
    assert!(messages.is_empty(), "{messages:?}");
    assert!(!narrow.is_visible(&p("t.problems")));
    assert!(narrow.is_visible(&p("t.history")));
}

#[test]
fn reveal_brings_a_hidden_panel_to_the_front_of_its_group() {
    let (_scratch, _path, mut dock) = fresh();
    dock.toggle(&p("t.objects"));
    dock.show_panel(&p("t.history"));

    dock.reveal(&p("t.objects"));

    assert!(dock.is_visible(&p("t.objects")));
    dock.focus_next();
    dock.focus_next();
    assert!(dock.visible_panels().contains(&p("t.objects")));
}

#[test]
fn an_unusable_file_gives_the_default_and_is_kept() {
    let scratch = scratch_dir();
    let path = scratch.join(LAYOUTS_FILE);
    std::fs::write(&path, b"not json").unwrap();
    let (dock, messages) = Dock::load(path.clone(), slots(), &strings());
    assert_eq!(messages.len(), 1);
    assert_eq!(dock.unusable_message(), Some(messages[0].as_str()));
    assert_eq!(dock.save(), Ok(false));
    assert_eq!(std::fs::read(&path).unwrap(), b"not json");
}

#[test]
fn focus_moves_through_visible_panels_and_hiding_clears_it() {
    let (_scratch, _path, mut dock) = fresh();
    dock.toggle(&p("t.problems"));
    let mut seen = Vec::new();
    for _ in 0..5 {
        dock.focus_next();
        seen.push(dock.focused().cloned().unwrap());
    }
    let order = ["t.view", "t.objects", "t.history", "t.settings", "t.view"];
    assert_eq!(seen, order.map(p));
    dock.focus_next();
    dock.toggle(&p("t.objects"));
    assert_eq!(dock.focused(), None);
}
