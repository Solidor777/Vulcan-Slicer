// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the settings window, drawn inside a panel of the panel bench.

use std::cell::RefCell;
use std::rc::Rc;

use egui_kittest::kittest::Queryable;

use super::*;
use crate::fixtures::{PanelBench, scratch_dir};
use crate::theme::Base;
use crate::{PanelContext, PanelView};

/// The window over a fixed set of preferences, keeping what the user changed.
struct Shown {
    window: PrefsWindow,
    preferences: Preferences,
    themes: Themes,
    changes: Rc<RefCell<Vec<PrefsChange>>>,
}

impl PanelView for Shown {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let remote = RemoteView {
            preferences: &self.preferences.remote,
            address: None,
            error: None,
        };
        let answer = self.window.show(
            ui.ctx(),
            cx.env(),
            &self.preferences,
            &self.themes,
            Some(remote),
            false,
        );
        self.changes.borrow_mut().extend(answer.changes);
    }
}

#[test]
fn the_pages_report_theme_memory_and_outside_control_changes() {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let preferences = Preferences {
        remote: RemotePreferences {
            key: Some("secret".to_owned()),
            ..RemotePreferences::default()
        },
        ..Preferences::default()
    };
    let folder = scratch_dir();
    let mut bench = PanelBench::new(Box::new(Shown {
        window: PrefsWindow::new(),
        preferences,
        themes: Themes::load(&folder, Base::Dark),
        changes: Rc::clone(&changes),
    }));
    let harness = &mut bench.harness;
    harness.run();
    let click = |harness: &mut egui_kittest::Harness<'_, _>, label: &str| {
        harness.get_by_label(label).click();
        harness.run();
    };
    click(harness, "Dark");
    click(harness, "Memory");
    click(harness, "Limit memory");
    click(harness, "Outside control");
    click(harness, "Allow outside control");
    click(harness, "Copy");
    click(harness, "New access key");
    assert_eq!(
        *changes.borrow(),
        [
            PrefsChange::Theme(ThemeChoice::Dark),
            PrefsChange::MemoryLimit(Some(4 * GIB)),
            PrefsChange::RemoteOn(true),
            PrefsChange::CopyKey,
            PrefsChange::RenewKey,
        ]
    );
}
