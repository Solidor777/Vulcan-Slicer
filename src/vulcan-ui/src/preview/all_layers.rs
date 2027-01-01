// SPDX-License-Identifier: AGPL-3.0-only
//! The picture of all layers of a slice.

use std::sync::Arc;

use vulcan_cmd::slice::AllLayers;

use crate::PanelContext;
use crate::strings::define_texts;

define_texts! {
    enum AllLayersText {
        Picture => "preview.all_layers_picture" = "All layers picture",
        Help => "preview.all_layers_picture_help"
            = "The plate from above: brighter is hardened in more layers, white in all.",
    }
}

/// The picture of all layers, held as it is drawn.
#[derive(Default)]
pub(super) struct AllLayersView(Option<(Arc<AllLayers>, egui::TextureHandle)>);

impl AllLayersView {
    /// Draws the picture of all layers as large as the room left takes it.
    pub(super) fn show(&mut self, ui: &mut egui::Ui, cx: &PanelContext<'_>) {
        let Some(all) = cx.all_layers() else {
            return;
        };
        let drawn = self.0.take().filter(|(of, _)| Arc::ptr_eq(of, &all));
        let (_, texture) = self.0.insert(drawn.unwrap_or_else(|| {
            let size = all.size.map(|side| side as usize);
            let image = egui::ColorImage::from_gray(size, &all.share);
            let texture = ui
                .ctx()
                .load_texture("all.layers", image, egui::TextureOptions::LINEAR);
            (Arc::clone(&all), texture)
        }));
        let strings = cx.strings();
        let image = egui::Image::new(&*texture)
            .shrink_to_fit()
            .alt_text(strings.text(AllLayersText::Picture));
        ui.add(image)
            .on_hover_text(strings.text(AllLayersText::Help));
    }
}
