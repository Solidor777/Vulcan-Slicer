// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the command palette: the scoring and ranking of its entries, and the palette
//! driven in a panel over a real engine.

use std::cell::RefCell;
use std::rc::Rc;

use egui_kittest::kittest::Queryable;

use vulcan_graph::scene::HOLLOW;

use super::*;
use crate::fixtures::PanelBench;
use crate::{PanelContext, PanelView};

/// The open palette, if any, and the labels it lists.
#[derive(Default)]
struct Shown {
    palette: Option<Palette>,
    labels: Vec<String>,
}

/// A panel that shows the palette and runs what is chosen.
struct Host(Rc<RefCell<Shown>>);

impl PanelView for Host {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let mut shown = self.0.borrow_mut();
        let entries = entries(cx.env(), &[]);
        let Some(palette) = &mut shown.palette else {
            return;
        };
        let answer = palette.show(ui.ctx(), &entries, cx.strings());
        let labels = palette.shown(&entries);
        shown.labels = labels.iter().map(|at| entries[*at].label.clone()).collect();
        match answer {
            PaletteAnswer::Open => {}
            PaletteAnswer::Close => shown.palette = None,
            PaletteAnswer::Choose(entry) => {
                match entry.action {
                    PaletteAction::Command(command) if entry.enabled => cx.invoke(command),
                    PaletteAction::With(command, params) if entry.enabled => {
                        cx.run_command(command, params, None);
                    }
                    _ => {}
                }
                shown.palette = None;
            }
        }
    }
}

fn open_palette() -> (PanelBench, Rc<RefCell<Shown>>) {
    let shown = Rc::new(RefCell::new(Shown::default()));
    let mut bench = PanelBench::new(Box::new(Host(Rc::clone(&shown))));
    shown.borrow_mut().palette = Some(Palette::new());
    bench.harness.run();
    (bench, shown)
}

fn type_query(bench: &mut PanelBench, query: &str) {
    bench
        .harness
        .get_by_label("Find a command")
        .type_text(query);
    bench.harness.run();
}

fn press(bench: &mut PanelBench, key: egui::Key) {
    bench.harness.key_press(key);
    bench.harness.run();
}

#[test]
fn fuzzy_score_prefers_word_starts_and_runs() {
    assert_eq!(fuzzy_score("", "Save"), Some(0));
    assert_eq!(fuzzy_score("save", "Save"), Some(18));
    assert_eq!(fuzzy_score("sa", "Save As…"), Some(10));
    assert_eq!(fuzzy_score("sa", "Reset Layout"), Some(2));
    assert_eq!(fuzzy_score("SL", "Save Layout…"), Some(12));
    assert_eq!(fuzzy_score("s l", "Save Layout…"), Some(12));
    assert_eq!(fuzzy_score("xyz", "Save"), None);
}

#[test]
fn ranking_orders_by_score_and_keeps_input_order_on_ties() {
    let labels = ["Reset Layout", "Save As…", "Save", "Quit"];
    assert_eq!(rank(&labels, "sa"), [1, 2, 0]);
    assert_eq!(
        rank(&["Save As…", "Save Layout…", "Save"], "save"),
        [2, 0, 1]
    );
    assert_eq!(rank(&["B", "A"], ""), [0, 1]);
}

#[test]
fn typing_filters_and_enter_runs_the_top_entry() {
    let (mut bench, shown) = open_palette();
    bench.import();
    type_query(&mut bench, "undo");
    assert_eq!(shown.borrow().labels[0], "Undo");
    press(&mut bench, egui::Key::Enter);
    assert!(shown.borrow().palette.is_none());
    assert_eq!(
        bench
            .engine()
            .session()
            .editor()
            .document()
            .objects()
            .count(),
        2
    );
}

#[test]
fn arrow_keys_move_the_choice_and_escape_closes() {
    let (mut bench, shown) = open_palette();
    let choice = || shown.borrow().palette.as_ref().map(Palette::choice);
    assert_eq!(choice(), Some(0));
    press(&mut bench, egui::Key::ArrowDown);
    press(&mut bench, egui::Key::ArrowDown);
    press(&mut bench, egui::Key::ArrowUp);
    assert_eq!(choice(), Some(1));
    press(&mut bench, egui::Key::Escape);
    assert_eq!(choice(), None);
}

#[test]
fn find_says_when_nothing_matches() {
    let (mut bench, shown) = open_palette();
    type_query(&mut bench, "qqqq");
    assert!(shown.borrow().labels.is_empty());
    bench.harness.get_by_label("Nothing found");
}

#[test]
fn every_entry_of_find_has_its_own_name() {
    let (mut bench, shown) = open_palette();
    bench.import();

    let mut labels = shown.borrow().labels.clone();
    labels.sort();
    let mut twice: Vec<&String> = labels
        .windows(2)
        .filter(|w| w[0] == w[1])
        .map(|w| &w[0])
        .collect();
    twice.dedup();
    assert!(twice.is_empty(), "{twice:?}");
}

#[test]
fn find_knows_the_kinds_of_steps() {
    let (mut bench, shown) = open_palette();
    bench.import();
    type_query(&mut bench, "hollow");
    assert_eq!(shown.borrow().labels.first().unwrap(), "Hollow");

    press(&mut bench, egui::Key::Enter);

    bench.first_of(HOLLOW);
}
