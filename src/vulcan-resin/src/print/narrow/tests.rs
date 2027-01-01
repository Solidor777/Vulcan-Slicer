// SPDX-License-Identifier: AGPL-3.0-only

use super::super::form::{Holds, Moving, Resting};
use super::super::{Exposures, FileKind, Format, Travel};
use super::*;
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
            [Lift2, Lift2Speed, Return2Speed]
                .map(bottom)
                .into_iter()
                .chain([Lift2, Lift2Speed, Return2Speed].map(normal))
                .collect(),
        ),
        (
            Holds {
                moving: Moving::BottomLift,
                ..all
            },
            |written| written.normal.down_speed_mm_s[0] = 4.0,
            vec![normal(Return1Speed)],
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
            vec![
                bottom(RestBeforeLift),
                bottom(RestAfterLift),
                normal(RestBeforeExposure),
                normal(RestBeforeLift),
                normal(RestAfterLift),
            ],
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
            {
                let each = [
                    Lift1,
                    Lift1Speed,
                    Lift2,
                    Lift2Speed,
                    Return1Speed,
                    Return2Speed,
                ];
                each.map(bottom)
                    .into_iter()
                    .chain(each.map(normal))
                    .collect()
            },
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
            {
                let each = [RestBeforeExposure, RestBeforeLift, RestAfterLift];
                each.map(bottom)
                    .into_iter()
                    .chain(each.map(normal))
                    .collect()
            },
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
fn a_job_with_one_time_has_one_rest_also_where_layers_are_lit_again() {
    let mut once = settings();
    once.exposures.way = TimesWay::Again;
    let holds = Holds {
        moving: Moving::Full,
        second_stage: true,
        resting: Resting::OnePause,
        fades_from_first: false,
        least_grey: 1,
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
