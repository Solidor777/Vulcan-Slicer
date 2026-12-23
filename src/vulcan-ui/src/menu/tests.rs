// SPDX-License-Identifier: GPL-3.0-only
//! Tests of how a menu entry is drawn.

use vulcan_cmd::CheckKind;

use super::{EntryLook, entry_response};
use crate::ThemeChoice;
use crate::theme;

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
    theme::apply_theme(
        &ctx,
        if dark {
            ThemeChoice::Dark
        } else {
            ThemeChoice::Light
        },
    );
    let look = EntryLook {
        text: "Move Tool",
        shortcut: None,
        enabled: true,
        check: Some((CheckKind::Choice, true)),
        reason: None,
        gutter: false,
        icon: None,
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
    let stroke = theme::shell_visuals(dark).widgets.active.bg_stroke;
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
