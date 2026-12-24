// SPDX-License-Identifier: AGPL-3.0-only

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::*;
use crate::raster::{LayerRuns, Run};

const PIXELS: [u32; 2] = [11520, 8640];

/// A folder of a test's own, moved to the recycle bin at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Folder {
        let name = format!("vulcan-resin-{}-{test}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        vulcan_io::recycle(&self.0).unwrap();
    }
}

fn settings() -> PrintSettings {
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    PrintSettings {
        machine: "Test machine".to_owned(),
        screen: Screen {
            pixels: PIXELS,
            size_mm: [285.5, 214.0],
            mirrored: false,
        },
        build_height_mm: 300.0,
        layer_mm: 0.05,
        exposure_s: 2.5,
        bottom_exposure_s: 33.0,
        bottom_layers: 1,
        transition_layers: 1,
        bottom: Moves {
            lift: [travel(3.0, 1.0), travel(4.0, 2.5)],
            back: [travel(5.0, 4.0), travel(2.0, 0.75)],
            rest_before_exposure_s: 5.0,
            rest_before_lift_s: 1.0,
            rest_after_lift_s: 2.0,
        },
        // One stage only, with speeds left in the unused second one.
        normal: Moves {
            lift: [travel(6.0, 3.0), travel(0.0, 7.0)],
            back: [travel(6.0, 5.0), travel(0.0, 1.5)],
            rest_before_exposure_s: 1.0,
            rest_before_lift_s: 0.25,
            rest_after_lift_s: 0.5,
        },
        edges: Edges {
            smooth: false,
            faintest_grey: 40,
            blur_mm: 0.05,
        },
        smooth_between_layers: true,
        resin: "Test resin".to_owned(),
        resin_maker: "Test maker".to_owned(),
        resin_type: "test type".to_owned(),
        film: "Test film".to_owned(),
        density_g_ml: 1.15,
        vat_celsius: 30.0,
    }
}

fn layer(runs: &[(u32, u8)]) -> LayerRuns {
    let runs = runs.iter().map(|&(length, grey)| Run { length, grey });
    LayerRuns::from_runs(PIXELS[0], PIXELS[1], runs)
}

fn previews() -> [Picture; 2] {
    PREVIEW_SIZES.map(|size| Picture {
        size,
        rgba: vec![255; (size[0] * size[1] * 4) as usize],
    })
}

/// Packs `layers` into a file in `folder`.
fn packed(folder: &Path, settings: &PrintSettings, layers: &[LayerRuns]) -> Layers {
    let mut file = LayerFile::create(&folder.join("layers.zip")).unwrap();
    for (index, runs) in (0..).zip(layers) {
        file.add(pack(index, runs, &settings.screen)).unwrap();
    }
    file.finish().unwrap()
}

#[test]
fn a_print_file_reads_back_the_same() {
    let folder = Folder::new("reads-back");
    let target = folder.0.join("print.pp1m");
    let settings = settings();
    // Each grey with what the sixteen steps make of it, the next step at or above.
    let greys = [
        (1, 17),
        (16, 17),
        (17, 17),
        (100, 102),
        (239, 255),
        (255, 255),
    ];
    let with_greys = |pick: fn((u8, u8)) -> u8| {
        let runs: Vec<(u32, u8)> = greys.iter().map(|&pair| (20, pick(pair))).collect();
        layer(&runs)
    };
    let drawn = [
        layer(&[]),
        layer(&[(100, 0), (10_000, 255)]),
        with_greys(|(grey, _)| grey),
    ];
    let layers = packed(&folder.0, &settings, &drawn);
    write_pp1m(&target, &settings, &layers, &previews(), &mut |_| true).unwrap();

    let mut file = PrintFile::open(&target).unwrap();
    // What the file has no place for comes back as its start value.
    let mut held = settings;
    held.screen.mirrored = true;
    held.edges.faintest_grey = 0;
    held.edges.blur_mm = 0.0;
    held.smooth_between_layers = false;
    held.bottom.back[0].height_mm = 4.0;
    held.bottom.back[1].height_mm = 3.0;
    held.normal.lift[1].speed_mm_s = 0.0;
    held.normal.back[1].speed_mm_s = 0.0;
    assert_eq!(file.settings(), &held);
    assert_eq!(file.layers(), 3);
    assert_eq!(file.layer(0).unwrap(), drawn[0]);
    assert_eq!(file.layer(1).unwrap(), drawn[1]);
    assert_eq!(file.layer(2).unwrap(), with_greys(|(_, step)| step));
}

#[test]
fn empty_names_are_left_out() {
    let folder = Folder::new("empty-names");
    let target = folder.0.join("print.pp1m");
    let mut settings = settings();
    settings.resin_maker.clear();
    settings.film.clear();
    let layers = packed(&folder.0, &settings, &[layer(&[])]);
    write_pp1m(&target, &settings, &layers, &previews(), &mut |_| true).unwrap();

    let mut zip = zip::ZipArchive::new(File::open(&target).unwrap()).unwrap();
    let mut text = String::new();
    zip.by_name("anycubic_photon_resins.pwsp")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    let machine: Value = serde_json::from_str(&text).unwrap();
    for list in ["user_resins", "factory_resins"] {
        let property = &machine["machine_extern"][list][0]["property"];
        assert_eq!(property["resin_name"], "Test resin");
        assert_eq!(property.get("brand_name"), None);
        assert_eq!(property.get("film_name"), None);
    }
}

#[test]
fn a_save_that_cannot_be_written_keeps_the_old_file() {
    let folder = Folder::new("keeps-old");
    let target = folder.0.join("print.pp1m");
    fs::write(&target, b"the old file").unwrap();
    let settings = settings();
    let mut layers = packed(&folder.0, &settings, &[layer(&[])]);
    // A layer that the file of layers does not hold stops the writing part way through.
    layers.facts.push(layers.facts[0]);

    let written = write_pp1m(&target, &settings, &layers, &previews(), &mut |_| true);

    assert!(matches!(written, Err(PrintError::Io { .. })));
    assert_eq!(fs::read(&target).unwrap(), b"the old file");
}
