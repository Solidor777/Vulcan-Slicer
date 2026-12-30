// SPDX-License-Identifier: AGPL-3.0-only

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::form::{Form, Holds, Job, Moving, Resting, WriteSeek};
use super::layers::write_as;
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
            down_speed_mm_s: [4.0, 0.75],
            rest_before_exposure_s: 5.0,
            rest_before_lift_s: 1.0,
            rest_after_lift_s: 2.0,
        },
        // One stage only, with speeds left in the unused second one.
        normal: Moves {
            lift: [travel(6.0, 3.0), travel(0.0, 7.0)],
            down_speed_mm_s: [5.0, 1.5],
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
        file: FileKind {
            format: Format::Pwsz,
            ending: "pp1m".to_owned(),
        },
    }
}

fn layer(runs: &[(u32, u8)]) -> LayerRuns {
    let runs = runs.iter().map(|&(length, grey)| Run { length, grey });
    LayerRuns::from_runs(PIXELS[0], PIXELS[1], runs)
}

fn previews() -> Vec<Picture> {
    picture_sizes(&settings().file)
        .iter()
        .map(|&size| Picture {
            size,
            rgba: vec![255; (size[0] * size[1] * 4) as usize],
        })
        .collect()
}

/// Packs `layers` into a file in `folder`.
fn packed(folder: &Path, settings: &PrintSettings, layers: &[LayerRuns]) -> Layers {
    let mut file = LayerFile::create(&folder.join("layers.zip")).unwrap();
    for (index, runs) in (0..).zip(layers) {
        file.add(pack(index, runs, &settings.screen, &settings.file))
            .unwrap();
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
    write_print(&target, &settings, &layers, &previews(), &mut |_| true).unwrap();

    let mut file = PrintFile::open(&target).unwrap();
    // What the file has no place for comes back as its start value.
    let mut held = settings;
    held.screen.mirrored = true;
    held.edges.faintest_grey = 0;
    held.edges.blur_mm = 0.0;
    held.smooth_between_layers = false;
    held.normal.lift[1].speed_mm_s = 0.0;
    held.normal.down_speed_mm_s[1] = 0.0;
    assert_eq!(file.settings(), &held);
    assert_eq!(file.layers(), 3);
    assert_eq!(file.layer(0).unwrap(), drawn[0]);
    assert_eq!(file.layer(1).unwrap(), drawn[1]);
    assert_eq!(file.layer(2).unwrap(), with_greys(|(_, step)| step));
}

#[test]
fn greys_in_a_layer_tell_that_edges_are_smooth() {
    let folder = Folder::new("smooth-by-greys");
    let target = folder.0.join("print.pp1m");
    let settings = settings();
    assert!(!settings.edges.smooth);
    let layers = packed(
        &folder.0,
        &settings,
        &[layer(&[(100, 0), (20, 119), (50, 255)])],
    );
    write_print(&target, &settings, &layers, &previews(), &mut |_| true).unwrap();

    assert!(PrintFile::open(&target).unwrap().settings().edges.smooth);
}

#[test]
fn empty_names_are_left_out() {
    let folder = Folder::new("empty-names");
    let target = folder.0.join("print.pp1m");
    let mut settings = settings();
    settings.resin_maker.clear();
    settings.film.clear();
    let layers = packed(&folder.0, &settings, &[layer(&[])]);
    write_print(&target, &settings, &layers, &previews(), &mut |_| true).unwrap();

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
    layers.ends.push(layers.ends[0] + 1);

    let written = write_print(&target, &settings, &layers, &previews(), &mut |_| true);

    assert!(matches!(written, Err(PrintError::Io { .. })));
    assert_eq!(fs::read(&target).unwrap(), b"the old file");
}

/// The FNV-1a hash of `bytes`, the same on every system and compiler.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The entries of the print file at `path`, each as its name and its bytes as they are stored.
/// The entry that names the system and the version of the program is left out, and the version in
/// the scene entry is blanked, so that the rest is the same on every system and for every version.
fn lasting_bytes(path: &Path) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
    let mut bytes = Vec::new();
    for index in 0..zip.len() {
        let name = zip
            .by_index_raw(index)
            .unwrap()
            .name()
            .unwrap()
            .into_owned();
        if name == "software_info.conf" {
            continue;
        }
        bytes.extend_from_slice(name.as_bytes());
        if name == "scene.slice" {
            let start = bytes.len();
            let mut entry = zip.by_index(index).unwrap();
            entry.read_to_end(&mut bytes).unwrap();
            // The program's name and version, behind the mark of the entry.
            bytes[start + 16..start + 80].fill(0);
        } else {
            let mut entry = zip.by_index_raw(index).unwrap();
            entry.read_to_end(&mut bytes).unwrap();
        }
    }
    bytes
}

#[test]
fn a_pp1m_is_written_as_it_was() {
    let folder = Folder::new("as-it-was");
    let target = folder.0.join("print.pp1m");
    let settings = settings();
    let drawn = [
        layer(&[]),
        layer(&[(100, 0), (10_000, 255)]),
        layer(&[(20, 1), (20, 100), (20, 255)]),
    ];
    let layers = packed(&folder.0, &settings, &drawn);
    write_print(&target, &settings, &layers, &previews(), &mut |_| true).unwrap();

    assert_eq!(hash(&lasting_bytes(&target)), 0x5417_d602_f455_c60a);
}

/// A form that addresses no more than 32 bits of bytes, and is never to be written.
struct Limited;

impl Form for Limited {
    fn holds(&self) -> Holds {
        Holds {
            moving: Moving::Full,
            second_stage: true,
            resting: Resting::Each,
            fades_from_first: false,
            least_grey: 1,
        }
    }

    fn picture_sizes(&self) -> &'static [[u32; 2]] {
        &[]
    }

    fn most_bytes(&self) -> Option<u64> {
        Some(4_294_967_295)
    }

    fn code(&self, _: u32, _: &LayerRuns) -> Vec<u8> {
        unreachable!("the test codes no layer")
    }

    fn write(
        &self,
        _: &mut dyn WriteSeek,
        _: &Job<'_>,
        _: &mut dyn FnMut(f32) -> bool,
    ) -> std::io::Result<bool> {
        unreachable!("a file over the limit is not begun")
    }
}

#[test]
fn a_file_over_the_limit_is_refused_before_it_is_begun() {
    let folder = Folder::new("over-limit");
    let target = folder.0.join("print.pp1m");
    let layers = Layers {
        path: folder.0.join("layers"),
        facts: Vec::new(),
        ends: vec![5_000_000_000],
    };

    let written = write_as(&Limited, &target, &settings(), &layers, &[], &mut |_| true);

    assert!(matches!(written, Err(PrintError::TooLarge)));
    assert!(!target.exists());
}
