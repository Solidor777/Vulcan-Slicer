// SPDX-License-Identifier: AGPL-3.0-only
use std::sync::Arc;

use eframe::egui;

use crate::view3d::lock;
use crate::view3d::tests::view_with_commands;

#[test]
fn copy_picture_puts_the_view_on_the_clipboard() {
    let (mut bench, ui_mod) = view_with_commands();
    bench.import();
    bench.run("view.copy_picture", &[]);

    // The bench draws no window, so the test answers the request for its picture.
    let view = lock(&ui_mod.shared).drawn.unwrap().1;
    let window = Arc::new(egui::ColorImage::filled([700, 700], egui::Color32::RED));
    let mut copied = None;
    for _ in 0..10 {
        bench.harness.step();
        let output = bench.harness.output();
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyImage(image) = command {
                copied = Some(image.resolution());
            }
        }
        let viewports = output.viewport_output.values();
        let commands: Vec<_> = viewports.flat_map(|of| of.commands.clone()).collect();
        for command in commands {
            if let egui::ViewportCommand::Screenshot(callback) = command {
                callback.complete(Arc::clone(&window));
            }
        }
    }

    let size = copied.expect("a picture is copied").map(|side| side as f32);
    assert_eq!(size, [view.width(), view.height()]);
}
