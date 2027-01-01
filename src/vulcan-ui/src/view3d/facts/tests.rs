// SPDX-License-Identifier: AGPL-3.0-only

use eframe::egui::{Rect, pos2};

use super::clear_of;

#[test]
fn words_under_the_legend_move_left_of_it() {
    let area = |left, top| Rect::from_min_max(pos2(left, top), pos2(left + 100.0, top + 20.0));
    let legend = Rect::from_min_max(pos2(500.0, 0.0), pos2(700.0, 200.0));

    assert_eq!(clear_of(area(450.0, 50.0), Some(legend)), area(400.0, 50.0));
    assert_eq!(clear_of(area(100.0, 50.0), Some(legend)), area(100.0, 50.0));
    assert_eq!(
        clear_of(area(450.0, 300.0), Some(legend)),
        area(450.0, 300.0)
    );
    assert_eq!(clear_of(area(450.0, 50.0), None), area(450.0, 50.0));
}
