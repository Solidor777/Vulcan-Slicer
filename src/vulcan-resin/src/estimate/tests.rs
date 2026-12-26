// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::print::{FileKind, Format, Travel};
use crate::raster::{Edges, Screen};

#[test]
fn the_time_adds_exposure_rests_and_moves() {
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    let settings = PrintSettings {
        machine: String::new(),
        screen: Screen {
            pixels: [8, 4],
            size_mm: [8.0, 4.0],
            mirrored: true,
        },
        build_height_mm: 10.0,
        layer_mm: 0.05,
        exposure_s: 2.0,
        bottom_exposure_s: 32.0,
        bottom_layers: 2,
        transition_layers: 2,
        // 3 + 2 s up, 1 + 3 s down and 8 s of rests: 17 s a layer besides its exposure.
        bottom: Moves {
            lift: [travel(3.0, 1.0), travel(4.0, 2.0)],
            down_speed_mm_s: [4.0, 1.0],
            rest_before_exposure_s: 5.0,
            rest_before_lift_s: 1.0,
            rest_after_lift_s: 2.0,
        },
        // 1 + 2 s up, 1 + 2 s down and 2 s of rests: 8 s a layer besides its exposure.
        normal: Moves {
            lift: [travel(2.0, 2.0), travel(6.0, 3.0)],
            down_speed_mm_s: [6.0, 1.0],
            rest_before_exposure_s: 1.0,
            rest_before_lift_s: 0.5,
            rest_after_lift_s: 0.5,
        },
        edges: Edges {
            smooth: true,
            faintest_grey: 0,
            blur_mm: 0.0,
        },
        smooth_between_layers: false,
        resin: String::new(),
        resin_maker: String::new(),
        resin_type: String::new(),
        film: String::new(),
        density_g_ml: 1.1,
        vat_celsius: 20.0,
        file: FileKind {
            format: Format::Pwsz,
            ending: "pp1m".to_owned(),
        },
    };
    // Exposures 32, 32, then the two transition layers 22 and 12, then 2: 100 s.
    // Movement and rests: 2 x 17 + 3 x 8 = 58 s.
    assert!((print_time_s(&settings, 5) - 158.0).abs() < 1e-9);
}
