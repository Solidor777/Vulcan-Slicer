// SPDX-License-Identifier: AGPL-3.0-only
//! The values a new resin starts from on a printer.

use vulcan_graph::{ParamName, Unit, Value};

use crate::machines::start;
use crate::{Kind, MachineValues, Profile};

/// The name and the origin that the resin of [`start_values`] carries.
const NAME: &str = "Start values";
const FROM: &str = "Start values, not tested";

/// The layer height, mm.
const LAYER_MM: f64 = 0.05;
/// The layers with the bottom values.
const BOTTOM_LAYERS: i64 = 5;
/// The speed the plate comes down with over the bottom layers, mm/s.
const BOTTOM_RETURN_MM_S: f64 = 1.667;
/// Exposure and bottom exposure, s, that name no printer.
const GENERAL_EXPOSURE_S: [f64; 2] = [3.0, 30.0];

/// What the resin of a printer starts with.
pub(crate) struct Start {
    /// Exposure and bottom exposure, s.
    exposure_s: [f64; 2],
    /// None for a printer that moves by itself.
    movement: Option<Movement>,
}

/// The movement of a printer. Each pair is the bottom layers, then the others.
pub(crate) struct Movement {
    /// mm.
    lift_mm: [f64; 2],
    /// mm/s.
    lift_speed_mm_s: [f64; 2],
    /// The speed down over the other layers, mm/s.
    return_speed_mm_s: f64,
    /// s; none where nothing is stated.
    rest_before_exposure_s: [Option<f64>; 2],
    /// s; none where nothing is stated.
    rest_before_lift_s: [Option<f64>; 2],
    /// s; none where nothing is stated.
    rest_after_lift_s: [Option<f64>; 2],
}

/// A movement without rests.
const fn moves(lift_mm: [f64; 2], lift_speed_mm_s: [f64; 2], return_speed_mm_s: f64) -> Movement {
    Movement {
        lift_mm,
        lift_speed_mm_s,
        return_speed_mm_s,
        rest_before_exposure_s: [None; 2],
        rest_before_lift_s: [None; 2],
        rest_after_lift_s: [None; 2],
    }
}

/// A movement with one speed for the lift and the way down, and a rest before the light on the
/// layers above the bottom ones.
const fn anycubic(lift_mm: [f64; 2], speed_mm_s: f64) -> Movement {
    Movement {
        rest_before_exposure_s: [None, Some(2.5)],
        ..moves(lift_mm, [speed_mm_s; 2], speed_mm_s)
    }
}

/// A printer that no profile names.
pub(crate) const OTHER_PRINTER: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([6.0, 6.0], [1.667, 1.667], 1.667)),
};

/// The Anycubic printers that lift 8 mm at 2 mm/s.
pub(crate) const ANYCUBIC_HIGH: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(anycubic([8.0, 8.0], 2.0)),
};

/// The Anycubic printers that lift 8 mm at 2.5 mm/s.
pub(crate) const ANYCUBIC_HIGH_QUICK: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(anycubic([8.0, 8.0], 2.5)),
};

/// The Anycubic printers that lift 6 mm.
pub(crate) const ANYCUBIC_LOW: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(anycubic([6.0, 6.0], 2.5)),
};

/// Photon Ultra.
pub(crate) const PHOTON_ULTRA: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(anycubic([6.0, 5.0], 2.5)),
};

/// Photon S and Photon Zero.
pub(crate) const PHOTON_S: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(Movement {
        rest_before_exposure_s: [None, Some(2.5)],
        ..moves([6.0, 6.0], [1.0, 1.0], 2.5)
    }),
};

/// Creality LD-002H.
pub(crate) const CREALITY_LD_002H: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([5.0, 5.0], [0.833, 0.833], 2.5)),
};

/// Creality LD-002R.
pub(crate) const CREALITY_LD_002R: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([5.0, 5.0], [1.083, 1.083], 2.5)),
};

/// Creality LD-006.
pub(crate) const CREALITY_LD_006: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([7.0, 7.0], [1.167, 1.167], 1.333)),
};

/// Elegoo Mars and Elegoo Mars C.
pub(crate) const ELEGOO_MARS: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([5.0, 5.0], [1.5, 1.667], 2.5)),
};

/// Elegoo Mars 4, Elegoo Mars 4 DLP, Elegoo Mars 4 Max, Elegoo Mars 4 Ultra, Elegoo Mars 5 and Phrozen Sonic Mini 8K S.
pub(crate) const ELEGOO_MARS_4: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(Movement {
        rest_before_exposure_s: [Some(3.0), Some(2.5)],
        rest_before_lift_s: [Some(3.0), Some(1.0)],
        rest_after_lift_s: [Some(0.0), Some(0.0)],
        ..moves([7.0, 5.0], [1.333, 1.667], 2.5)
    }),
};

/// Elegoo Saturn, Elegoo Saturn 3 and Elegoo Saturn 3 Ultra.
pub(crate) const ELEGOO_SATURN: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([7.0, 7.0], [1.167, 1.167], 3.5)),
};

/// Elegoo Saturn 4.
pub(crate) const ELEGOO_SATURN_4: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(Movement {
        rest_before_exposure_s: [Some(0.5), Some(0.5)],
        ..moves([7.0, 7.0], [1.167, 1.167], 3.5)
    }),
};

/// EPAX E10 Mono, EPAX X10 and EPAX X10 4K Mono.
pub(crate) const EPAX_E10_MONO: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([7.0, 7.0], [0.667, 1.0], 2.5)),
};

/// EPAX E6 Mono, EPAX X1 and EPAX X1K 2K Mono.
pub(crate) const EPAX_E6_MONO: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([5.0, 5.0], [0.667, 1.0], 2.5)),
};

/// EPAX X133 4K Mono and EPAX X156 4K Color.
pub(crate) const EPAX_X133_4K_MONO: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([15.0, 12.0], [0.667, 0.667], 2.5)),
};

/// Peopoly Phenom.
pub(crate) const PEOPOLY_PHENOM: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([15.0, 12.0], [0.6, 0.8], 2.5)),
};

/// Peopoly Phenom L.
pub(crate) const PEOPOLY_PHENOM_L: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([12.0, 9.0], [0.533, 0.75], 2.5)),
};

/// Peopoly Phenom Noir.
pub(crate) const PEOPOLY_PHENOM_NOIR: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([8.0, 8.0], [0.6, 0.75], 2.5)),
};

/// Peopoly Phenom XXL.
pub(crate) const PEOPOLY_PHENOM_XXL: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([15.0, 14.0], [0.533, 0.583], 1.667)),
};

/// Phrozen Shuffle 16.
pub(crate) const PHROZEN_SHUFFLE_16: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([10.0, 8.0], [1.083, 1.083], 2.5)),
};

/// Phrozen Sonic 4K and Phrozen Sonic Mini 4K.
pub(crate) const PHROZEN_SONIC_4K: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([5.0, 5.0], [1.083, 1.083], 2.5)),
};

/// Phrozen Sonic Mighty 4K.
pub(crate) const PHROZEN_SONIC_MIGHTY_4K: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([8.0, 6.0], [1.0, 1.0], 2.5)),
};

/// QIDI I-Box Mono.
pub(crate) const QIDI_I_BOX_MONO: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([7.0, 7.0], [1.333, 1.333], 2.0)),
};

/// QIDI S-Box.
pub(crate) const QIDI_S_BOX: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([10.0, 7.0], [1.667, 1.083], 1.083)),
};

/// QIDI Shadow5.5 and QIDI Shadow6.0 Pro.
pub(crate) const QIDI_SHADOW: Start = Start {
    exposure_s: GENERAL_EXPOSURE_S,
    movement: Some(moves([5.0, 5.0], [1.667, 1.083], 1.083)),
};

/// Prusa SL1.
pub(crate) const PRUSA_SL1: Start = Start {
    exposure_s: [9.75, 35.0],
    movement: None,
};

/// Prusa SL1S SPEED.
pub(crate) const PRUSA_SL1S_SPEED: Start = Start {
    exposure_s: [2.9, 20.0],
    movement: None,
};

/// A resin for `machine` to start from, with every value it sets marked to be checked. No print
/// has tested these values.
///
/// The exposure and bottom exposure of every printer but Prusa's are UVtools' general values,
/// which name no printer and were measured for none of them. Those of the Prusa SL1 and SL1S SPEED
/// are the medians of the resins of PrusaSlicer's presets at 0.05 mm. The layer height, the bottom
/// layers, the lifts, speeds and rests are those of UVtools' printer and print profiles; a printer
/// without a profile there gets UVtools' general movement.
///
/// Sources, both AGPL-3.0:
/// - UVtools, commit 7793720ba646e36269a8b441dc0f35333fac9e69, `Copyright 2020-<year> © PTRTECH`:
///   `PrusaSlicer/printer/*.ini`, `PrusaSlicer/sla_print/*.ini` and
///   `UVtools.Core/FileFormats/FileFormat.cs`.
/// - PrusaSlicer, commit e45e1e9d08781ef3aac1bfaed6af4be1e14b23fb, "Copyright (c) Prusa Research
///   2017 - 2023": `resources/presets/prusa-research-sla/PrusaResearchSLA/*.yaml`.
pub fn start_values(machine: &Profile) -> Profile {
    let stated = start(&MachineValues::of(machine).print_name);
    let seconds = |value| Value::Number {
        value,
        unit: Unit::Second,
    };
    let speed = |value| Value::Number {
        value,
        unit: Unit::MillimetrePerSecond,
    };
    let [exposure_s, bottom_exposure_s] = stated.exposure_s;
    let mut values = vec![
        ("layer_height".to_owned(), Value::mm(LAYER_MM)),
        ("exposure".to_owned(), seconds(exposure_s)),
        ("bottom_exposure".to_owned(), seconds(bottom_exposure_s)),
        ("bottom_layers".to_owned(), Value::Int(BOTTOM_LAYERS)),
        ("transition_layers".to_owned(), Value::Int(0)),
    ];
    if let Some(movement) = &stated.movement {
        for (at, prefix) in ["bottom", "normal"].into_iter().enumerate() {
            let return_speed = [BOTTOM_RETURN_MM_S, movement.return_speed_mm_s][at];
            values.push((format!("{prefix}_lift_1"), Value::mm(movement.lift_mm[at])));
            values.push((
                format!("{prefix}_lift_1_speed"),
                speed(movement.lift_speed_mm_s[at]),
            ));
            values.push((format!("{prefix}_return_1_speed"), speed(return_speed)));
            for (rest, stated) in [
                ("before_exposure", movement.rest_before_exposure_s),
                ("before_lift", movement.rest_before_lift_s),
                ("after_lift", movement.rest_after_lift_s),
            ] {
                if let Some(rest_s) = stated[at] {
                    values.push((format!("{prefix}_rest_{rest}"), seconds(rest_s)));
                }
            }
        }
    }
    let mut resin = Profile::new(Kind::Resin, NAME);
    let mut set = |setting: &str, value: Value| {
        let setting = ParamName::new(setting).expect("a built-in name is valid");
        resin
            .set(&setting, value)
            .expect("a built-in start value fits its setting");
        setting
    };
    set("machine", Value::Text(machine.name.clone()));
    set("values_from", Value::Text(FROM.to_owned()));
    let marked: Vec<ParamName> = values
        .into_iter()
        .map(|(setting, value)| set(&setting, value))
        .collect();
    resin.to_check.extend(marked);
    resin
}
