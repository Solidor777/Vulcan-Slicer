// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The print file's JSON entries. The keys and the constants among them are those of the known
//! files of this family.

use serde_json::{Value, json};

use super::scene::micron;
use super::{LayerFacts, Moves, PREVIEW_SIZES, PrintSettings};
use crate::estimate::{print_time_s, resin_ml};

/// The entry that names the program.
pub(super) const SOFTWARE: &str = "software_info.conf";
/// The entry that names the machine and the resin.
pub(super) const MACHINE: &str = "anycubic_photon_resins.pwsp";
/// The entry that lists every layer's exposure, height and lift.
pub(super) const LAYERS: &str = "layers_controller.conf";

/// Which resin the settings name: the format's code for a standard resin.
const STANDARD_RESIN_CODE: &str = "10";

/// The greys the layer images carry.
const GREY_STEPS: u32 = 16;

/// The anti-alias count and the edge blur that known files state where there is neither.
pub(super) const PLAIN_ANTI_COUNT: u32 = 4;
const PLAIN_BLUR_PX: u32 = 2;

/// Which program wrote the file.
pub(super) fn software_info() -> Vec<u8> {
    text(&json!({
        "mark": "Vulcan Slicer",
        "opengl": "3.3-CoreProfile",
        "os": std::env::consts::OS,
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

/// Every layer's exposure, height and lift, which the firmware prints by.
pub(super) fn layers_controller(settings: &PrintSettings, layers: u32) -> Vec<u8> {
    let rows: Vec<Value> = (0..layers)
        .map(|index| {
            let lift = settings.moves_of_layer(index).lift[0];
            json!({
                "exposure_time": settings.exposure_of_layer_s(index),
                "layer_index": index,
                "layer_minheight": micron(f64::from(index) * settings.layer_mm),
                "layer_thickness": micron(settings.layer_mm),
                "zup_height": lift.height_mm,
                "zup_speed": lift.speed_mm_s,
            })
        })
        .collect();
    text(&json!({ "count": rows.len(), "paras": rows }))
}

/// What the print costs and takes, as the machine shows it before it starts.
pub(super) fn print_info(settings: &PrintSettings, layers: &[LayerFacts]) -> Vec<u8> {
    text(&json!({
        "cost": 0.0,
        "currency": "$",
        "print_time": print_time_s(settings, layers.len() as u32).round() as u64,
        "volume": resin_ml(layers, settings.layer_mm),
    }))
}

/// The machine and the resin it prints with.
pub(super) fn machine(settings: &PrintSettings) -> Vec<u8> {
    let resin = resin(settings);
    text(&json!({
        "machine_extern": {
            "active_resins": [settings.resin],
            "alias": settings.machine,
            "cloud_property": 0,
            "device_cn_code": "",
            // The same values as the user's resin, so that a printer which reads the factory
            // entry in place of the user's prints the same.
            "factory_resins": [resin],
            "firmware_calc_exp_time_paras": firmware_exposure_constants(),
            "firmware_calc_print_time": 1,
            "firmware_calc_print_time_paras": firmware_motion_constants(),
            "picture": format!("{}.png", settings.machine.replace(' ', "_")),
            "user_resins": [resin],
            "version": "2",
        },
        "machine_type": machine_type(settings),
        "version": "3",
    }))
}

fn machine_type(settings: &PrintSettings) -> Value {
    let screen = &settings.screen;
    let [width_px, height_px] = screen.pixels;
    let [width_mm, depth_mm] = screen.size_mm;
    let [preview, preview2] = PREVIEW_SIZES;
    json!({
        "child_screen": [{ "x": 0, "y": 0, "width": width_px, "height": height_px }],
        "cloudprev_back_color": [0.007_812_5, 0.281_25, 0.390_625],
        "cloudprev_imag_size": [800, 600],
        "key_image_format": "pwszImg",
        "key_suffix": "pp1m",
        "max_file_version": 518,
        "max_samples": 16,
        "name": settings.machine,
        "prev2_back_color": [0.078_43, 0.105_88, 0.160_78],
        "prev2_image_size": preview2,
        "prev_back_color": [0.007_812_5, 0.281_25, 0.390_625],
        "prev_image_size": preview,
        "prev_model_color": [0.804_687_5, 0.804_687_5, 0.804_687_5],
        "prev_supports_color": [0.074_218_75, 0.925_781_25, 0.929_687_5],
        // The two heights the build platform is homed at.
        "print_platform_zheights": [0.0, 35.0],
        "print_xsize": width_mm,
        "print_ysize": depth_mm,
        "print_zsize": settings.build_height_mm,
        "property": 119,
        "raster_antialiasing": 4,
        "raster_segments_capacity": 100_000,
        "res_x": width_px,
        "res_y": height_px,
        "rotate_z": 180.0,
        "version": "3",
        "xy_pixel": width_mm / f64::from(width_px) * 1000.0,
        "xy_pixel_y": depth_mm / f64::from(height_px) * 1000.0,
    })
}

/// The resin with its settings, under its own name.
fn resin(settings: &PrintSettings) -> Value {
    let [normal_0, normal_1] = stages(&settings.normal);
    let [bott_0, bott_1] = stages(&settings.bottom);
    let mut property = json!({
        "code": STANDARD_RESIN_CODE,
        "currency": "$",
        "density": settings.density_g_ml,
        "name": settings.resin,
        "price": 0.0,
        "subfunc_code": 0,
        "target_temperature": settings.vat_celsius,
        "type": settings.resin_type,
        "version": "3",
        "volume": 1000,
    });
    // A file that states one of these names empty is refused, so it is left out.
    for (key, name) in [
        ("brand_name", &settings.resin_maker),
        ("resin_name", &settings.resin),
        ("film_name", &settings.film),
    ] {
        if !name.is_empty() {
            property[key] = json!(name);
        }
    }
    let zdown_speed = normal_0["down_speed"].clone();
    json!({
        "depth_penetration_curve": penetration_constants(),
        "property": property,
        "slice_extpara": {
            "exposure_compensate": 0,
            "intelli_mode": 1,
            "max_acceleration": 2,
            "multi_state_paras": {
                "bott_0": bott_0,
                "bott_1": bott_1,
                "normal_0": normal_0,
                "normal_1": normal_1,
            },
            "multi_state_used": 1,
            "separate_support_exposure_delayed": 0,
            "transition_layercount": settings.transition_layers,
            "transition_type": 0,
            "version": "3",
        },
        "slicepara": slice_parameters(settings, &zdown_speed),
        "version": "2",
    })
}

/// The two stages the format always states, mm and mm/s: the first lift with the last way down,
/// which cross the same heights, then the second lift with the first way down. Without a second
/// stage it climbs nothing at the first's speeds, which a firmware estimating time divides by.
fn stages(moves: &Moves) -> [Value; 2] {
    let stage = |height: f64, up: f64, down: f64| json!({ "height": height, "up_speed": up, "down_speed": down });
    let [lift, second_lift] = moves.lift;
    let [back, second_back] = moves.back;
    if second_lift.height_mm > 0.0 || second_back.height_mm > 0.0 {
        [
            stage(lift.height_mm, lift.speed_mm_s, second_back.speed_mm_s),
            stage(
                second_lift.height_mm,
                second_lift.speed_mm_s,
                back.speed_mm_s,
            ),
        ]
    } else {
        [
            stage(lift.height_mm, lift.speed_mm_s, back.speed_mm_s),
            stage(0.0, lift.speed_mm_s, back.speed_mm_s),
        ]
    }
}

/// The resin's single-stage settings, which the firmware prints by where a layer does
/// not state its own.
fn slice_parameters(settings: &PrintSettings, zdown_speed: &Value) -> Value {
    let pixel_mm = settings.screen.size_mm[0] / f64::from(settings.screen.pixels[0]);
    let blur_px = match (settings.edges.blur_mm / pixel_mm).round() as u32 {
        0 => PLAIN_BLUR_PX,
        blur_px => blur_px,
    };
    let (normal, bottom) = (&settings.normal, &settings.bottom);
    let lift = normal.lift[0];
    json!({
        "anti_count": if settings.edges.smooth { GREY_STEPS } else { PLAIN_ANTI_COUNT },
        "blur_level": blur_px,
        "bott_layers": settings.bottom_layers,
        "bott_off_time": bottom.rest_before_exposure_s,
        "bott_time": settings.bottom_exposure_s,
        "bott_time_dual": settings.bottom_exposure_s,
        "bott_wait_after_lift": bottom.rest_after_lift_s,
        "bott_wait_before_lift": bottom.rest_before_lift_s,
        "exposure_time": settings.exposure_s,
        // The format states the edge blur here as well.
        "gray_level": blur_px,
        "off_time": normal.rest_before_exposure_s,
        "use_indivi_layerpara": 0,
        "use_random_erode": 0,
        "wait_after_lift": normal.rest_after_lift_s,
        "wait_before_lift": normal.rest_before_lift_s,
        // The speed of the first stage's way down.
        "zdown_speed": zdown_speed,
        "zthick": settings.layer_mm,
        "zup_height": lift.height_mm,
        "zup_speed": lift.speed_mm_s,
    })
}

/// How the resin cures with depth, the same for every resin.
fn penetration_constants() -> Value {
    json!({
        "current_tempcurve_selector": 0,
        "light_intensity": 9000,
        "safety_coefficient": 1.6,
        "temperature_coefficients": [
            { "temperature": 25, "x_coefficient": 197.78, "y_compensation": 1803.2 },
            { "temperature": 10, "x_coefficient": 184.27, "y_compensation": 1675.8 },
            { "temperature": 55, "x_coefficient": 166.76, "y_compensation": 1474.1 },
            { "temperature": 35, "x_coefficient": 161.19, "y_compensation": 1417.3 },
            { "temperature": 45, "x_coefficient": 167.31, "y_compensation": 1480.9 },
        ],
        "zthick_max": 0.2,
        "zthick_min": 0.01,
    })
}

/// What the firmware estimates exposure with; the same for every machine.
fn firmware_exposure_constants() -> Value {
    json!({
        "energy_coeff": 0,
        "machine_exposure_ton": 0.4,
        "precision_coeff_value": [0.024, 0.01, -0.2],
        "precision_per_volume": 5,
        "precision_range_branch": [0, 5, 25],
    })
}

/// What the firmware estimates print time with; the same for every machine.
fn firmware_motion_constants() -> Value {
    json!({
        "FUNCTION": 1,
        "HEIGHT_COMPENSATE": [0, 0, 0, 0],
        "LAYER_COMPENSATE": [0, 0, 0, 0],
        "MACHINE_AXIS_STEPS_PER_UNIT": [100, 100, 3200, 94],
        "MACHINE_BLOCK_BUFFER_SIZE": 32,
        "MACHINE_DEFAULT_ACCELERATION": 1000,
        "MACHINE_DEFAULT_MINSEGMENTTIME": 20000,
        "MACHINE_DEFAULT_XYJERK": 20,
        "MACHINE_DEFAULT_ZJERK": 0.2,
        "MACHINE_GENERATE_FRAME_TIME": 450,
        "MACHINE_MAX_ACCELERATION": [1000, 1000, 160, 1000],
        "MACHINE_MAX_FEEDRATE": [200, 200, 20, 45],
        "MACHINE_MAX_STEP_FREQUENCY": 256_000,
        "MACHINE_MINIMUM_PLANNER_SPEED": 0.05,
        "MACHINE_MODE_ACCELERATION": [0, 0, 0, 0],
        "MACHINE_NOR_LAYER_DOWN_HEIGHT_DIV": 0.25,
        "MACHINE_NOR_LAYER_DOWN_SPEED_DIV": 0.5,
        "MACHINE_NOR_LAYER_UP_HEIGHT_DIV": 0.25,
        "MACHINE_NOR_LAYER_UP_SPEED_DIV": 0.5,
        "MACHINE_STEP_MUL": 1,
        "MACHINE_TIME_COMPENSATE": 0,
        "MACHINE_TIM_PRES": 30,
        "MACHINE_TIM_RCC_CLK": 60,
        "TIMES_COMPENSATE": [0, 0, 0, 0],
        "version": "2",
    })
}

fn text(value: &Value) -> Vec<u8> {
    serde_json::to_vec_pretty(value).expect("a JSON value is written to memory")
}
