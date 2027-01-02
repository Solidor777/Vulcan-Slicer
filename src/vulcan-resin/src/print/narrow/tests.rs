// SPDX-License-Identifier: AGPL-3.0-only

use super::super::form::{Holds, Moving, Resting};
use super::super::{Exposures, FileKind, Format, Travel};
use super::*;
use crate::estimate::{print_time_s, rows_for};
use crate::raster::{Edges, Screen};

/// Moves with the two lifts, the two return speeds and the three rests.
fn moves(lift: [[f64; 2]; 2], down_speed_mm_s: [f64; 2], rests_s: [f64; 3]) -> Moves {
    Moves {
        lift: lift.map(|[height_mm, speed_mm_s]| Travel {
            height_mm,
            speed_mm_s,
        }),
        down_speed_mm_s,
        rest_before_exposure_s: rests_s[0],
        rest_before_lift_s: rests_s[1],
        rest_after_lift_s: rests_s[2],
    }
}

/// A description that uses every setting.
fn settings() -> PrintSettings {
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
        bottom_layers: 6,
        transition_layers: 4,
        bottom: moves([[3.0, 1.0], [5.0, 3.0]], [4.0, 2.0], [0.5, 1.0, 2.0]),
        normal: moves([[2.0, 2.0], [4.0, 5.0]], [5.0, 3.0], [0.2, 0.4, 0.8]),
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

/// The rests to the nanosecond, past which a sum of them differs from the written number.
fn rounded(mut settings: PrintSettings) -> PrintSettings {
    for moves in [&mut settings.bottom, &mut settings.normal] {
        for rest_s in [
            &mut moves.rest_before_exposure_s,
            &mut moves.rest_before_lift_s,
            &mut moves.rest_after_lift_s,
        ] {
            *rest_s = (*rest_s * 1e9).round() / 1e9;
        }
    }
    settings
}

#[test]
fn what_a_form_cannot_hold_gives_way_to_the_safer_side() {
    use MoveSetting::*;
    let all = Holds {
        moving: Moving::Full,
        second_stage: true,
        resting: Resting::Each,
        fades_from_first: false,
        least_grey: 1,
        transitions: true,
        whole_numbers: false,
        light_power: true,
    };
    let bottom = |setting| LeftOut::Move {
        bottom: true,
        setting,
    };
    let normal = |setting| LeftOut::Move {
        bottom: false,
        setting,
    };
    // What the form lacks, what is written instead and what is left out.
    type Row = (Holds, fn(&mut PrintSettings), Vec<LeftOut>);
    let rows: [Row; 7] = [
        (
            Holds {
                second_stage: false,
                ..all
            },
            |written| {
                written.bottom = moves([[8.0, 1.0], [0.0, 0.0]], [2.0, 0.0], [0.5, 1.0, 2.0]);
                written.normal = moves([[6.0, 2.0], [0.0, 0.0]], [3.0, 0.0], [0.2, 0.4, 0.8]);
            },
            // A second lift speed above the first one takes no part.
            [Lift2, Return2Speed]
                .map(bottom)
                .into_iter()
                .chain([Lift2, Return2Speed].map(normal))
                .collect(),
        ),
        (
            Holds {
                moving: Moving::BottomLift,
                ..all
            },
            |written| written.normal.down_speed_mm_s[0] = 4.0,
            vec![bottom(Return1Speed), normal(Return1Speed)],
        ),
        (
            Holds {
                resting: Resting::OnePause,
                ..all
            },
            |written| {
                written.bottom = moves([[3.0, 1.0], [5.0, 3.0]], [4.0, 2.0], [3.5, 0.0, 0.0]);
                written.normal = moves([[2.0, 2.0], [4.0, 5.0]], [5.0, 3.0], [1.4, 0.0, 0.0]);
            },
            vec![
                bottom(RestBeforeLift),
                bottom(RestAfterLift),
                normal(RestBeforeLift),
                normal(RestAfterLift),
            ],
        ),
        (
            Holds {
                resting: Resting::OneBeforeExposure,
                ..all
            },
            |written| {
                written.bottom = moves([[3.0, 1.0], [5.0, 3.0]], [4.0, 2.0], [0.5, 0.0, 0.0]);
                written.normal = moves([[2.0, 2.0], [4.0, 5.0]], [5.0, 3.0], [0.5, 0.0, 0.0]);
            },
            // The rests round the lift are not written at all, so they are not named.
            vec![bottom(RestBeforeExposure), normal(RestBeforeExposure)],
        ),
        (
            Holds {
                moving: Moving::Nothing,
                ..all
            },
            |written| {
                written.bottom = moves([[0.0; 2]; 2], [0.0; 2], [0.5, 1.0, 2.0]);
                written.normal = moves([[0.0; 2]; 2], [0.0; 2], [0.2, 0.4, 0.8]);
            },
            Vec::new(),
        ),
        (
            Holds {
                resting: Resting::Nothing,
                ..all
            },
            |written| {
                written.bottom = moves([[3.0, 1.0], [5.0, 3.0]], [4.0, 2.0], [0.0; 3]);
                written.normal = moves([[2.0, 2.0], [4.0, 5.0]], [5.0, 3.0], [0.0; 3]);
            },
            Vec::new(),
        ),
        (
            Holds {
                fades_from_first: true,
                ..all
            },
            |written| {
                written.bottom_layers = 1;
                written.transition_layers = 9;
            },
            vec![LeftOut::BottomLayers],
        ),
    ];

    for (holds, change, left_out) in rows {
        let mut written = settings();
        change(&mut written);
        let narrowed = narrowed_to(&settings(), holds);
        assert_eq!(rounded(narrowed.settings), written, "{holds:?}");
        assert_eq!(narrowed.left_out, left_out, "{holds:?}");
    }
}

#[test]
fn whole_numbers_are_rounded_named_and_counted_in_the_print_time() {
    use MoveSetting::*;
    let mut set = settings();
    set.file = FileKind {
        format: Format::Cxdlp,
        ending: "cxdlp".to_owned(),
    };
    set.exposure_s = 2.45;
    set.bottom_exposure_s = 32.5;
    set.bottom_layers = 1;
    set.transition_layers = 2;
    set.bottom = moves([[5.5, 1.4], [0.0, 0.0]], [2.5, 0.0], [0.0; 3]);
    set.normal = moves([[0.4, 0.2], [0.0, 0.0]], [2.5, 0.0], [1.0, 0.0, 0.0]);

    let Narrowed { settings, left_out } = narrowed(&set);

    let mut written = set.clone();
    written.exposure_s = 2.5;
    written.bottom_exposure_s = 33.0;
    written.transition_layers = 0;
    written.bottom = moves([[6.0, 1.0], [0.0, 0.0]], [3.0, 0.0], [1.0, 0.0, 0.0]);
    written.normal = moves([[1.0, 1.0], [0.0, 0.0]], [3.0, 0.0], [1.0, 0.0, 0.0]);
    assert_eq!(settings, written);
    let moved = |bottom, setting| LeftOut::Move { bottom, setting };
    assert_eq!(
        left_out,
        // The one speed down is that of both, so the bottom layers' takes no part.
        [
            LeftOut::Exposure,
            LeftOut::BottomExposure,
            moved(true, Lift1),
            moved(true, Lift1Speed),
            moved(false, Lift1),
            moved(false, Lift1Speed),
            moved(false, Return1Speed),
        ]
    );
    // One bottom layer of 33 s, 1 s of rest, 6 mm up at 1 mm/s and down at 3 mm/s, then two of
    // 2.5 s, 1 s of rest and 1 mm up at 1 mm/s and down at 3 mm/s.
    let time_s = print_time_s(&settings, &rows_for(&settings, 3));
    let expected = (33.0 + 1.0 + 6.0 + 2.0) + 2.0 * (2.5 + 1.0 + 1.0 + 1.0 / 3.0);
    assert!((time_s - expected).abs() < 1e-9, "{time_s}");
}

#[test]
fn a_job_with_one_time_has_one_rest_also_where_layers_are_lit_again() {
    let mut once = settings();
    once.exposures.way = TimesWay::Again;
    let holds = Holds {
        moving: Moving::Full,
        second_stage: true,
        resting: Resting::OnePause,
        fades_from_first: false,
        least_grey: 1,
        transitions: true,
        whole_numbers: false,
        light_power: true,
    };

    let narrowed = rounded(narrowed_to(&once, holds).settings);

    for (moves, rest_s) in [(narrowed.bottom, 3.5), (narrowed.normal, 1.4)] {
        let rests_s = [
            moves.rest_before_exposure_s,
            moves.rest_before_lift_s,
            moves.rest_after_lift_s,
        ];
        assert_eq!(rests_s, [rest_s, 0.0, 0.0]);
    }
}

#[test]
fn a_file_without_a_place_for_light_power_states_full_light_and_names_nothing() {
    let mut set = settings();
    set.transition_layers = 0;
    set.light_power = 0.5;
    set.bottom_light_power = 0.8;
    for (format, ending, held) in [
        (Format::Pwsz, "pp1m", false),
        (Format::Anycubic { version: 517 }, "px6s", false),
        (Format::Sl1, "sl1", false),
        (Format::Ctb, "ctb", true),
        (Format::Goo, "goo", true),
        (Format::Cxdlp, "cxdlp", true),
    ] {
        set.file = FileKind {
            format,
            ending: ending.to_owned(),
        };

        let narrowed = narrowed(&set);

        let lacks = without_place(&set.file).contains(&LeftOut::LightPower);
        assert_eq!(!lacks, held, "{ending}");
        let written = &narrowed.settings;
        let powers = [written.light_power, written.bottom_light_power];
        let full_or_set = if held { [0.5, 0.8] } else { [1.0, 1.0] };
        assert_eq!(powers, full_or_set, "{ending}");
        let full = PrintSettings {
            light_power: 1.0,
            bottom_light_power: 1.0,
            ..set.clone()
        };
        assert_eq!(
            narrowed.left_out,
            super::narrowed(&full).left_out,
            "{ending}"
        );
    }
}

/// A form of each kind of file, by its ending.
fn kinds() -> [(Format, &'static str); 7] {
    [
        (Format::Pwsz, "pp1m"),
        (Format::Anycubic { version: 517 }, "px6s"),
        (Format::Anycubic { version: 515 }, "pw0"),
        (Format::Ctb, "ctb"),
        (Format::Cxdlp, "cxdlp"),
        (Format::Goo, "goo"),
        (Format::Sl1, "sl1"),
    ]
}

/// The settings that the files of `format` have no place for.
fn hidden(format: Format) -> Vec<LeftOut> {
    without_place(&FileKind {
        format,
        ending: String::new(),
    })
}

#[test]
fn each_form_names_the_settings_it_has_no_place_for() {
    use LeftOut::{
        BottomLayers, BottomLightPower, Film, LightPower, TransitionLayers, VatTemperature,
    };
    use MoveSetting::*;
    let moved = |bottom, setting| LeftOut::Move { bottom, setting };
    let both = |settings: &[MoveSetting]| -> Vec<LeftOut> {
        let of = |bottom| settings.iter().map(move |&setting| moved(bottom, setting));
        of(true).chain(of(false)).collect()
    };
    let light = [LightPower, BottomLightPower];
    let stage = [Lift2, Lift2Speed, Return2Speed];
    let round = [RestBeforeLift, RestAfterLift];
    for (format, ending) in kinds() {
        let mut expected: Vec<LeftOut> = match ending {
            "pp1m" => light.to_vec(),
            "px6s" => [
                &light[..],
                &both(&round),
                &[moved(true, RestBeforeExposure)],
            ]
            .concat(),
            "pw0" => [
                &light[..],
                &both(&stage),
                &both(&round),
                &[moved(true, Return1Speed), moved(true, RestBeforeExposure)],
            ]
            .concat(),
            "ctb" => [
                &both(&stage)[..],
                &both(&round),
                &[moved(true, Return1Speed)],
            ]
            .concat(),
            "cxdlp" => [
                &[TransitionLayers][..],
                &both(&stage),
                &both(&round),
                &[moved(true, Return1Speed), moved(true, RestBeforeExposure)],
            ]
            .concat(),
            "goo" => Vec::new(),
            _ => [
                &light[..],
                &[BottomLayers],
                &both(&[
                    Lift1,
                    Lift1Speed,
                    Lift2,
                    Lift2Speed,
                    Return1Speed,
                    Return2Speed,
                    RestBeforeExposure,
                    RestBeforeLift,
                    RestAfterLift,
                ]),
            ]
            .concat(),
        };
        if ending != "pp1m" {
            expected.extend([VatTemperature, Film]);
        }
        let mut found = hidden(format);
        let order = |all: &mut Vec<LeftOut>| all.sort_by_key(|of| format!("{of:?}"));
        order(&mut expected);
        order(&mut found);
        assert_eq!(found, expected, "{ending}");
    }
}

#[test]
fn joined_settings_write_the_same_file_and_leave_nothing_in_the_hidden_ones() {
    for (format, ending) in kinds() {
        let mut set = settings();
        set.file = FileKind {
            format,
            ending: ending.to_owned(),
        };

        let joined = joined(&set);

        let (before, after) = (narrowed(&set), narrowed(&joined));
        assert_eq!(
            rounded(after.settings),
            rounded(before.settings),
            "{ending}"
        );
        let hidden = hidden(format);
        let named: Vec<&LeftOut> = (after.left_out.iter())
            .filter(|of| hidden.contains(of))
            .collect();
        assert_eq!(named, Vec::<&LeftOut>::new(), "{ending}");
    }
}

#[test]
fn joining_puts_what_takes_part_into_the_setting_the_file_holds() {
    let mut set = settings();
    set.file = FileKind {
        format: Format::Anycubic { version: 515 },
        ending: "pw0".to_owned(),
    };
    let joined_pw0 = rounded(joined(&set));
    let bottom = moves([[8.0, 1.0], [0.0, 0.0]], [0.0, 0.0], [0.0, 1.0, 2.0]);
    let normal = moves([[6.0, 2.0], [0.0, 0.0]], [2.0, 0.0], [0.5, 0.4, 0.8]);
    assert_eq!((joined_pw0.bottom, joined_pw0.normal), (bottom, normal));

    set.file = FileKind {
        format: Format::Sl1,
        ending: "sl1".to_owned(),
    };
    let joined_sl1 = joined(&set);
    assert_eq!(
        (joined_sl1.bottom_layers, joined_sl1.transition_layers),
        (1, 9)
    );
    // The printer moves by itself: no movement setting takes part, so none is touched.
    assert_eq!(joined_sl1.bottom, set.bottom);
}

#[test]
fn joining_keeps_the_rests_round_the_lift_where_layers_are_lit_again() {
    let mut set = settings();
    set.file = FileKind {
        format: Format::Ctb,
        ending: "ctb".to_owned(),
    };
    set.exposures.way = TimesWay::Again;

    let joined = joined(&set);

    let rests = |moves: &Moves| {
        [
            moves.rest_before_exposure_s,
            moves.rest_before_lift_s,
            moves.rest_after_lift_s,
        ]
    };
    assert_eq!(rests(&joined.bottom), rests(&set.bottom));
    assert_eq!(rests(&joined.normal), rests(&set.normal));
}

#[test]
fn two_alike_return_speeds_of_the_bottom_layers_are_both_named() {
    let mut set = settings();
    set.file = FileKind {
        format: Format::Ctb,
        ending: "ctb".to_owned(),
    };
    set.bottom.down_speed_mm_s = [1.0, 1.0];
    let named = |set: &PrintSettings| {
        [MoveSetting::Return1Speed, MoveSetting::Return2Speed].map(|setting| {
            let of = LeftOut::Move {
                bottom: true,
                setting,
            };
            narrowed(set).left_out.contains(&of)
        })
    };

    assert_eq!(named(&set), [true, true]);

    // Without a second stage its speed says nothing.
    set.bottom.lift[1].height_mm = 0.0;
    assert_eq!(named(&set), [true, false]);
}

#[test]
fn a_hidden_value_of_no_effect_changes_nothing_the_file_states() {
    let mut set = settings();
    set.file = FileKind {
        format: Format::Cxdlp,
        ending: "cxdlp".to_owned(),
    };
    let mut other = set.clone();
    other.transition_layers = 9;
    other.bottom.rest_after_lift_s = 30.0;

    assert_eq!(narrowed(&other), narrowed(&set));
}
