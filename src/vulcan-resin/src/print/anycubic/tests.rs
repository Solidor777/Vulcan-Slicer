// SPDX-License-Identifier: AGPL-3.0-only

use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use super::*;
use crate::print::layers::write_as;
use crate::print::narrow::{LeftOut, narrowed_to};
use crate::print::{LayerFacts, Layers, Picture, Row};

/// A folder of a test's own, moved to the recycle bin at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Folder {
        let name = format!("vulcan-resin-anycubic-{}-{test}", std::process::id());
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

const PIXELS: [u32; 2] = [64, 40];

/// Settings that use every setting, on a screen of square pixels.
fn settings() -> PrintSettings {
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    PrintSettings {
        machine: "Test machine".to_owned(),
        screen: Screen {
            pixels: PIXELS,
            size_mm: [32.0, 20.0],
            mirrored: false,
        },
        build_height_mm: 165.0,
        layer_mm: 0.05,
        exposure_s: 2.5,
        exposures: Exposures::default(),
        support_exposure_s: None,
        bottom_exposure_s: 33.0,
        light_power: 1.0,
        bottom_light_power: 1.0,
        bottom_layers: 2,
        transition_layers: 3,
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
            smooth: true,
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
            format: Format::Anycubic { version: 517 },
            ending: "pm5".to_owned(),
        },
    }
}

fn layer(size: [u32; 2], runs: &[(u32, u8)]) -> LayerRuns {
    let runs = runs.iter().map(|&(length, grey)| Run { length, grey });
    LayerRuns::from_runs(size[0], size[1], runs)
}

/// Writes `drawn` as a file of `form` at `target`.
fn write(form: &Anycubic, target: &Path, settings: &PrintSettings, drawn: &[LayerRuns]) {
    let path = target.with_extension("layers");
    let (mut codes, mut rows, mut facts) = (Vec::new(), Vec::new(), Vec::new());
    for (index, runs) in (0..).zip(drawn) {
        codes.extend(form.code(runs));
        rows.push(Row {
            layer: index,
            time: 0,
            end: codes.len() as u64,
        });
        facts.push(LayerFacts {
            lit_px: runs.lit_px(),
            area_mm2: runs.area_px() * 0.25,
        });
    }
    fs::write(&path, &codes).unwrap();
    let layers = Layers { path, facts, rows };
    let pictures: Vec<Picture> = form
        .picture_sizes()
        .iter()
        .map(|&size| Picture {
            size,
            rgba: vec![200; (size[0] * size[1] * 4) as usize],
        })
        .collect();
    write_as(form, target, settings, &layers, &pictures, &mut |_| true).unwrap();
}

fn open_at(path: &Path) -> Result<(PrintSettings, u32, AnycubicFile), PrintError> {
    let file = BufReader::new(File::open(path).unwrap());
    open(file, path.file_name().unwrap().to_str().unwrap())
}

/// Twelve layers, each with greys of its own.
fn drawn() -> Vec<LayerRuns> {
    (0..12u8)
        .map(|i| {
            let run = 100 + u32::from(i) * 7;
            layer(
                PIXELS,
                &[(run, 0), (400, 255), (30, 1 + i * 20), (90, 0), (200, 128)],
            )
        })
        .collect()
}

/// What a file of `form` states of `settings`: the movement as narrowed, and nothing for what
/// the form has no place for.
fn held(form: &Anycubic, settings: &PrintSettings) -> PrintSettings {
    let mut held = narrowed_to(settings, form.holds()).settings;
    held.file.format = Format::Anycubic {
        version: form.version,
    };
    if form.version == 1 {
        held.machine.clear();
        held.build_height_mm = 0.0;
    }
    held.screen.mirrored = true;
    held.edges.faintest_grey = 0;
    held.edges.blur_mm = 0.0;
    held.smooth_between_layers = false;
    held.resin.clear();
    held.resin_maker.clear();
    held.resin_type.clear();
    held.film.clear();
    held.vat_celsius = 0.0;
    // A second stage that climbs nothing has no speeds of its own.
    held.normal.lift[1].speed_mm_s = 0.0;
    held.normal.down_speed_mm_s[1] = 0.0;
    held
}

#[test]
fn each_version_reads_back_as_it_was_narrowed() {
    let folder = Folder::new("reads-back");
    let settings = settings();
    let drawn = drawn();
    for version in [1, 516, 517, 518] {
        let target = folder.0.join(format!("v{version}.pm5"));
        let form = Anycubic {
            version,
            on_off: false,
        };
        write(&form, &target, &settings, &drawn);

        let (read, count, mut file) = open_at(&target).unwrap();

        assert_eq!(read, held(&form, &settings), "version {version}");
        assert_eq!(count, 12);
        for (index, runs) in (0..).zip(&drawn) {
            // The sixteen steps take a grey to the next one at or above it.
            let stepped: Vec<(u32, u8)> = runs
                .runs()
                .map(|run| (run.length, run.grey.div_ceil(17) * 17))
                .collect();
            let got = LayerRuns::from_runs(PIXELS[0], PIXELS[1], file.layer(index).unwrap());
            assert_eq!(
                got,
                layer(PIXELS, &stepped),
                "version {version}, layer {index}"
            );
        }
    }
}

#[test]
fn a_photon_s_layer_is_eight_pictures_added_up() {
    let folder = Folder::new("photon-s");
    let target = folder.0.join("print.pws");
    let form = Anycubic {
        version: 1,
        on_off: true,
    };
    let mut settings = settings();
    settings.screen.pixels = [256, 1];
    let greys: Vec<(u32, u8)> = (0..=255).map(|grey| (1, grey)).collect();
    write(&form, &target, &settings, &[layer([256, 1], &greys)]);

    let (_, _, mut file) = open_at(&target).unwrap();

    let read: Vec<u8> = file
        .layer(0)
        .unwrap()
        .iter()
        .flat_map(|run| std::iter::repeat_n(run.grey, run.length as usize))
        .collect();
    assert_eq!(read.len(), 256);
    assert_eq!((read[0], read[255]), (0, 255));
    for (grey, &back) in (0..=255u8).zip(&read) {
        assert!(grey.abs_diff(back) <= 32, "{grey} read back as {back}");
    }
    // A faintest grey that the pictures would hold as dark is raised to the least they light.
    for (set, held, gave_way) in [
        (0, 0, false),
        (1, 29, true),
        (28, 29, true),
        (29, 29, false),
    ] {
        settings.edges.faintest_grey = set;
        let narrowed = narrowed_to(&settings, form.holds());
        assert_eq!(narrowed.settings.edges.faintest_grey, held, "{set}");
        let listed = narrowed.left_out.contains(&LeftOut::FaintestGrey);
        assert_eq!(listed, gave_way, "{set}");
    }
}

#[test]
fn a_broken_file_is_refused() {
    let folder = Folder::new("broken");
    let target = folder.0.join("print.pm5");
    let form = Anycubic {
        version: 517,
        on_off: false,
    };
    write(&form, &target, &settings(), &drawn());
    let whole = fs::read(&target).unwrap();
    // The mark's tenth word says where the layer table lies; the first row's address stands
    // behind the table's name, length and count.
    let table = u32::from_le_bytes(whole[36..40].try_into().unwrap()) as usize;
    let mut past_end = whole.clone();
    past_end[table + 20..table + 24].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());

    for broken in [&whole[..whole.len() / 2], &past_end] {
        fs::write(&target, broken).unwrap();

        assert!(matches!(
            open_at(&target),
            Err(PrintError::NotAPrintFile { .. })
        ));
    }
}
