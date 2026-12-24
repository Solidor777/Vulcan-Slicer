// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Reading a print file back: its settings at once, each layer when asked.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use serde_json::Value;
use zip::ZipArchive;
use zip::result::ZipError;

use super::layers::layer_name;
use super::settings::{LAYERS, MACHINE, PLAIN_ANTI_COUNT};
use super::{Moves, PrintError, PrintSettings, Travel, code, file_name};
use crate::raster::{Edges, LayerRuns, Screen};

/// A print file with its settings read and its layers still in it. It reads the files of this
/// program and of others that write the same form.
///
/// The form has no place for some of the [`PrintSettings`], so these are not read back and hold
/// their start values: the screen is mirrored, the faintest grey is 0, the blur is 0 and there
/// is no smoothing between layers. The way down retraces the lift, and a movement without a
/// second stage holds no speed for one.
pub struct PrintFile {
    path: PathBuf,
    zip: ZipArchive<BufReader<File>>,
    settings: PrintSettings,
    layers: u32,
}

impl PrintFile {
    /// Opens the print file at `path`.
    pub fn open(path: &Path) -> Result<PrintFile, PrintError> {
        let file = File::open(path).map_err(|error| PrintError::io(path, &error))?;
        let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|error| broken(path, error))?;
        let machine = json(&mut zip, path, MACHINE)?;
        let layers = json(&mut zip, path, LAYERS)?;
        let (Some(layers), Some(settings)) = (whole(&layers["count"]), settings_of(&machine))
        else {
            return Err(not_a_print_file(path));
        };
        Ok(PrintFile {
            path: path.to_owned(),
            zip,
            settings,
            layers,
        })
    }

    /// What the file states.
    pub fn settings(&self) -> &PrintSettings {
        &self.settings
    }

    /// How many layers it holds.
    pub fn layers(&self) -> u32 {
        self.layers
    }

    /// The pixels of layer `index`, counted from 0.
    pub fn layer(&mut self, index: u32) -> Result<LayerRuns, PrintError> {
        let data = read(&mut self.zip, &self.path, &layer_name(index))?;
        let runs = code::decode(&data).ok_or_else(|| not_a_print_file(&self.path))?;
        let [width, height] = self.settings.screen.pixels;
        Ok(LayerRuns::from_runs(width, height, runs))
    }
}

/// The settings the machine entry states. `None` where the screen or the resin is missing.
fn settings_of(machine: &Value) -> Option<PrintSettings> {
    let kind = &machine["machine_type"];
    let active = &machine["machine_extern"]["active_resins"][0];
    let resins = machine["machine_extern"]["user_resins"].as_array()?;
    let resin = resins
        .iter()
        .find(|resin| &resin["property"]["name"] == active)
        .or_else(|| resins.first())?;
    let (property, slice) = (&resin["property"], &resin["slicepara"]);
    let stages = &resin["slice_extpara"]["multi_state_paras"];
    let moves = |block: &str, prefix: &str, off: &str| {
        moves_of(
            [&stages[format!("{block}_0")], &stages[format!("{block}_1")]],
            [
                number(&slice[off]),
                number(&slice[format!("{prefix}wait_before_lift")]),
                number(&slice[format!("{prefix}wait_after_lift")]),
            ],
        )
    };
    Some(PrintSettings {
        machine: string(&kind["name"]),
        screen: Screen {
            pixels: [whole(&kind["res_x"])?, whole(&kind["res_y"])?],
            size_mm: [number(&kind["print_xsize"]), number(&kind["print_ysize"])],
            // The screens of this family show the picture flipped.
            mirrored: true,
        },
        build_height_mm: number(&kind["print_zsize"]),
        layer_mm: number(&slice["zthick"]),
        exposure_s: number(&slice["exposure_time"]),
        bottom_exposure_s: number(&slice["bott_time"]),
        bottom_layers: whole(&slice["bott_layers"]).unwrap_or_default(),
        transition_layers: whole(&resin["slice_extpara"]["transition_layercount"])
            .unwrap_or_default(),
        bottom: moves("bott", "bott_", "bott_off_time"),
        normal: moves("normal", "", "off_time"),
        edges: Edges {
            smooth: whole(&slice["anti_count"]).is_none_or(|count| count > PLAIN_ANTI_COUNT),
            faintest_grey: 0,
            blur_mm: 0.0,
        },
        smooth_between_layers: false,
        resin: string(&property["name"]),
        resin_maker: string(&property["brand_name"]),
        resin_type: string(&property["type"]),
        film: string(&property["film_name"]),
        density_g_ml: number(&property["density"]),
        vat_celsius: number(&property["target_temperature"]),
    })
}

/// The movement two stages and three rests describe. The stages state no heights for the way
/// down, so it retraces the lift.
fn moves_of(stages: [&Value; 2], rests: [f64; 3]) -> Moves {
    let [first, second] = stages;
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    let [height, second_height] = stages.map(|stage| number(&stage["height"]));
    let up = travel(height, number(&first["up_speed"]));
    let down = number(&first["down_speed"]);
    // A second stage that climbs nothing is no stage, and its speeds are only filling.
    let (lift, back) = if second_height > 0.0 {
        (
            [up, travel(second_height, number(&second["up_speed"]))],
            [
                travel(second_height, number(&second["down_speed"])),
                travel(height, down),
            ],
        )
    } else {
        (
            [up, travel(0.0, 0.0)],
            [travel(height, down), travel(0.0, 0.0)],
        )
    };
    Moves {
        lift,
        back,
        rest_before_exposure_s: rests[0],
        rest_before_lift_s: rests[1],
        rest_after_lift_s: rests[2],
    }
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or_default()
}

fn whole(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|whole| u32::try_from(whole).ok())
}

fn string(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// The bytes of the entry `name`.
fn read(
    zip: &mut ZipArchive<BufReader<File>>,
    path: &Path,
    name: &str,
) -> Result<Vec<u8>, PrintError> {
    let mut bytes = Vec::new();
    zip.by_name(name)
        .map_err(|error| broken(path, error))?
        .read_to_end(&mut bytes)
        .map_err(|error| PrintError::io(path, &error))?;
    Ok(bytes)
}

fn json(
    zip: &mut ZipArchive<BufReader<File>>,
    path: &Path,
    name: &str,
) -> Result<Value, PrintError> {
    let bytes = read(zip, path, name)?;
    serde_json::from_slice(&bytes).map_err(|_| not_a_print_file(path))
}

/// The error of an archive that does not read as a print file.
fn broken(path: &Path, error: ZipError) -> PrintError {
    match error {
        ZipError::Io(error) => PrintError::io(path, &error),
        _ => not_a_print_file(path),
    }
}

fn not_a_print_file(path: &Path) -> PrintError {
    PrintError::NotAPrintFile {
        file: file_name(path),
    }
}
