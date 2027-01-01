// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::print::{Exposures, FileKind, Format, TimesWay, Travel};
use crate::raster::{Edges, Screen};

/// A print with 2 bottom and 2 transition layers, lit once.
fn settings() -> PrintSettings {
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    PrintSettings {
        machine: String::new(),
        screen: Screen {
            pixels: [8, 4],
            size_mm: [8.0, 4.0],
            mirrored: true,
        },
        build_height_mm: 10.0,
        layer_mm: 0.05,
        exposure_s: 2.0,
        exposures: Exposures::default(),
        support_exposure_s: None,
        bottom_exposure_s: 32.0,
        light_power: 1.0,
        bottom_light_power: 1.0,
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
    }
}

#[test]
fn the_time_adds_exposure_rests_and_moves() {
    let settings = settings();
    // Exposures 32, 32, then the two transition layers 22 and 12, then 2: 100 s.
    // Movement and rests: 2 x 17 + 3 x 8 = 58 s.
    assert!((print_time_s(&settings, &rows_for(&settings, 5)) - 158.0).abs() < 1e-9);
}

#[test]
fn bottom_and_transition_layers_have_one_time_also_at_the_normal_exposure() {
    let mut settings = settings();
    settings.bottom_exposure_s = settings.exposure_s;
    let once_s = print_time_s(&settings, &rows_for(&settings, 5));

    settings.exposures = Exposures {
        way: TimesWay::Second,
        added_s: vec![1.0],
        shades: Vec::new(),
    };

    assert_eq!(settings.first_full_layer(), 4);
    let rows = rows_for(&settings, 5);
    assert_eq!(rows.iter().filter(|row| row.time == 1).count(), 1);
    assert!((print_time_s(&settings, &rows) - once_s - 1.0).abs() < 1e-9);
}

#[test]
fn print_time_counts_every_exposure() {
    let mut settings = settings();
    settings.bottom_layers = 1;
    settings.transition_layers = 1;
    let time_s = |way, added_s: &[f64]| {
        let mut settings = settings.clone();
        settings.exposures = Exposures {
            way,
            added_s: added_s.to_vec(),
            shades: Vec::new(),
        };
        print_time_s(&settings, &rows_for(&settings, 5))
    };
    let once_s = time_s(TimesWay::One, &[]);

    // Layers 2, 3 and 4 are lit for the normal exposure, and each is 1 s longer.
    assert!((time_s(TimesWay::Second, &[1.0]) - once_s - 3.0).abs() < 1e-9);
    // Each of the three is lit again: 1 s, 0.1 mm up at 2 mm/s and down at 1 mm/s, and the 0.5 s
    // rests before and after the lift.
    let again_s = 3.0 * (1.0 + 0.05 + 0.1 + 1.0);
    assert!((time_s(TimesWay::Again, &[1.0]) - once_s - again_s).abs() < 1e-9);
}
