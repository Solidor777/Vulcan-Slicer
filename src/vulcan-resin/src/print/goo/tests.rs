// SPDX-License-Identifier: AGPL-3.0-only

use std::fs;
use std::path::PathBuf;

use super::*;
use crate::print::LayerFacts;
use crate::print::layers::write_as;
use crate::print::tests::write_lit_twice;
use crate::print::{Layers, Picture, Row};

const PIXELS: [u32; 2] = [640, 480];

/// A folder of a test's own, moved to the recycle bin at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Folder {
        let name = format!("vulcan-goo-{}-{test}", std::process::id());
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

/// Every setting with a value of its own.
fn settings() -> PrintSettings {
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    PrintSettings {
        machine: "Test machine".to_owned(),
        screen: Screen {
            pixels: PIXELS,
            size_mm: [68.0, 51.5],
            mirrored: true,
        },
        build_height_mm: 165.0,
        layer_mm: 0.05,
        exposure_s: 2.4,
        exposures: Exposures::default(),
        support_exposure_s: None,
        bottom_exposure_s: 33.0,
        light_power: 1.0,
        bottom_light_power: 1.0,
        bottom_layers: 3,
        transition_layers: 4,
        bottom: Moves {
            lift: [travel(3.0, 1.0), travel(4.0, 2.5)],
            down_speed_mm_s: [4.0, 0.75],
            rest_before_exposure_s: 5.0,
            rest_before_lift_s: 1.1,
            rest_after_lift_s: 2.2,
        },
        normal: Moves {
            lift: [travel(2.0, 1.3), travel(5.0, 3.0)],
            down_speed_mm_s: [3.5, 0.9],
            rest_before_exposure_s: 1.5,
            rest_before_lift_s: 0.25,
            rest_after_lift_s: 0.6,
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
            format: Format::Goo,
            ending: "goo".to_owned(),
        },
    }
}

fn layer(runs: &[(u32, u8)]) -> LayerRuns {
    let runs = runs.iter().map(|&(length, grey)| Run { length, grey });
    LayerRuns::from_runs(PIXELS[0], PIXELS[1], runs)
}

/// Writes `drawn` with `form` to a file in `folder` named after the ending of `settings`.
fn written(folder: &Folder, form: &Goo, settings: &PrintSettings, drawn: &[LayerRuns]) -> PathBuf {
    let mut codes = Vec::new();
    let mut layers = Layers {
        path: folder.0.join("layers"),
        facts: Vec::new(),
        rows: Vec::new(),
    };
    for (index, runs) in (0..).zip(drawn) {
        codes.extend_from_slice(&form.code(runs));
        layers.rows.push(Row {
            layer: index,
            time: 0,
            end: codes.len() as u64,
        });
        layers.facts.push(LayerFacts {
            lit_px: runs.lit_px(),
            area_mm2: runs.area_px() * 0.01,
        });
    }
    fs::write(&layers.path, codes).unwrap();
    let pictures: Vec<Picture> = form
        .picture_sizes()
        .iter()
        .map(|&size| Picture {
            size,
            rgba: vec![255; (size[0] * size[1] * 4) as usize],
        })
        .collect();
    let target = folder.0.join(format!("print.{}", settings.file.ending));
    write_as(form, &target, settings, &layers, &pictures, &mut |_| true).unwrap();
    target
}

fn read(path: &Path) -> (PrintSettings, u32, GooFile) {
    let name = path.file_name().unwrap().to_string_lossy();
    // The printer goes by the header, not by the entries of the layers.
    let entries_count = fs::read(path).unwrap()[HEADER_BYTES as usize - 32];
    assert_eq!(entries_count, 0);
    open(BufReader::new(File::open(path).unwrap()), &name).unwrap()
}

/// The numbers among the settings.
fn numbers(settings: &PrintSettings) -> Vec<f64> {
    let mut numbers = vec![
        settings.screen.size_mm[0],
        settings.screen.size_mm[1],
        settings.build_height_mm,
        settings.layer_mm,
        settings.exposure_s,
        settings.bottom_exposure_s,
        settings.density_g_ml,
        settings.vat_celsius,
    ];
    for moves in [&settings.bottom, &settings.normal] {
        for travel in moves.lift {
            numbers.extend([travel.height_mm, travel.speed_mm_s]);
        }
        numbers.extend(moves.down_speed_mm_s);
        numbers.extend([
            moves.rest_before_exposure_s,
            moves.rest_before_lift_s,
            moves.rest_after_lift_s,
        ]);
    }
    numbers
}

/// Layer `index` of a job that holds all 256 greys, in runs of many lengths.
fn greys(index: u32) -> LayerRuns {
    let mut runs: Vec<(u32, u8)> = (0..=255)
        .map(|grey| (1 + u32::from(grey) % 3, grey))
        .collect();
    runs.extend([(20 + index, 200), (300, 77), (5_000, 0), (70_000, 255)]);
    runs.extend((0..=255).rev().map(|grey| (1, grey)));
    layer(&runs)
}

fn pixels_of(file: &mut GooFile, index: u32) -> LayerRuns {
    let runs = file.row(index).unwrap();
    LayerRuns::from_runs(PIXELS[0], PIXELS[1], runs)
}

#[test]
fn a_goo_file_reads_back_unchanged() {
    let folder = Folder::new("reads-back");
    let settings = settings();
    let drawn: Vec<LayerRuns> = (0..12).map(greys).collect();
    let form = Goo { differences: true };
    assert!(
        crate::print::narrow::narrowed_to(&settings, form.holds())
            .left_out
            .is_empty()
    );
    let target = written(&folder, &form, &settings, &drawn);

    let (mut read, layers, mut file) = read(&target);

    // What the form has no field for comes back as its start value.
    let mut held = settings;
    held.edges.faintest_grey = 0;
    held.edges.blur_mm = 0.0;
    held.smooth_between_layers = false;
    held.resin_maker.clear();
    held.resin_type.clear();
    held.film.clear();
    held.vat_celsius = 0.0;
    for (read, held) in numbers(&read).into_iter().zip(numbers(&held)) {
        assert!((read - held).abs() < 1e-4, "{read} for {held}");
    }
    read.screen.size_mm = held.screen.size_mm;
    read.build_height_mm = held.build_height_mm;
    read.layer_mm = held.layer_mm;
    read.exposure_s = held.exposure_s;
    read.bottom_exposure_s = held.bottom_exposure_s;
    read.density_g_ml = held.density_g_ml;
    read.bottom = held.bottom;
    read.normal = held.normal;
    assert_eq!(read, held);
    assert_eq!(layers, 12);
    for (index, runs) in (0..).zip(&drawn) {
        assert_eq!(&pixels_of(&mut file, index), runs);
    }
}

#[test]
fn a_prz_layer_holds_no_differences() {
    let folder = Folder::new("prz");
    // A soft ramp of greys, each one above the last by one, that fills a screen of one row. All
    // are below 128 and come once, so only the head of a difference chunk has its top bits at 10.
    let ramp = (1..128).map(|grey| Run { length: 1, grey });
    let drawn = [LayerRuns::from_runs(127, 1, ramp)];
    let differences = |code: &[u8]| code[1..code.len() - 1].iter().any(|byte| byte >> 6 == 0b10);
    let prz = Goo { differences: false };
    assert!(!differences(&prz.code(&drawn[0])));
    assert!(differences(&Goo { differences: true }.code(&drawn[0])));

    let mut settings = settings();
    settings.screen.pixels = [127, 1];
    settings.file.ending = "prz".to_owned();
    let (read, _, mut file) = read(&written(&folder, &prz, &settings, &drawn));

    assert_eq!(read.file.ending, "prz");
    assert_eq!(LayerRuns::from_runs(127, 1, file.row(0).unwrap()), drawn[0]);
}

#[test]
fn a_damaged_layer_is_noticed() {
    let folder = Folder::new("damaged");
    let drawn = [greys(0)];
    let target = written(&folder, &Goo { differences: true }, &settings(), &drawn);
    let mut bytes = fs::read(&target).unwrap();
    bytes[HEADER_BYTES as usize + ENTRY_BYTES + 5] ^= 1;
    fs::write(&target, bytes).unwrap();

    let (_, _, mut file) = read(&target);

    assert_eq!(file.row(0), None);
}

#[test]
fn a_height_lit_twice_reads_back() {
    let folder = Folder::new("lit-twice");
    let target = folder.0.join("print.goo");
    let mut settings = settings();

    write_lit_twice(&target, &mut settings);

    let bytes = fs::read(&target).unwrap();
    let (_, rows, first) = read_header(&bytes[..HEADER_BYTES as usize], "print.goo").unwrap();
    assert_eq!(rows, 6);
    // The entries of the layers count, as one height has two.
    assert_eq!(bytes[HEADER_BYTES as usize - 32], 1);
    let mut at = first as usize;
    for _ in 0..3 {
        let length = &bytes[at + ENTRY_BYTES - 4..at + ENTRY_BYTES];
        let length = u32::from_be_bytes(length.try_into().unwrap());
        at += ENTRY_BYTES + length as usize + DELIMITER.len();
    }
    let number_at =
        |place: usize| f32::from_be_bytes(bytes[at + place..at + place + 4].try_into().unwrap());
    // The three rests follow the pause, the two heights, the exposure and an unused number: the
    // two round the lift, then the one before the light, which a repeated row does not have.
    assert_eq!([18, 22, 26].map(number_at), [0.25, 0.6, 0.0]);
    // 0.1 mm up at the speed next to the layer, 1.3 mm/s, and down at 0.9 mm/s, the last speed
    // of the way down.
    assert_eq!([30, 34].map(number_at), [0.1, 78.0]);
    assert_eq!([46, 50].map(number_at), [0.1, 54.0]);
}

#[test]
fn the_light_power_is_in_the_header_and_in_every_layer() {
    let folder = Folder::new("light-power");
    let mut settings = settings();
    settings.light_power = 0.5;
    settings.bottom_light_power = 0.2;
    let drawn: Vec<LayerRuns> = (0..4).map(greys).collect();

    let target = written(&folder, &Goo { differences: true }, &settings, &drawn);

    let bytes = fs::read(&target).unwrap();
    // The bottom layers' power, then the normal ones', ahead of the mark of the entries.
    let header = HEADER_BYTES as usize;
    assert_eq!(bytes[header - 36..header - 32], [0, 51, 0, 128]);
    let mut at = header;
    let mut powers = Vec::new();
    for _ in 0..4 {
        powers.push(u16::from_be_bytes([
            bytes[at + ENTRY_BYTES - 8],
            bytes[at + ENTRY_BYTES - 7],
        ]));
        let length = &bytes[at + ENTRY_BYTES - 4..at + ENTRY_BYTES];
        let length = u32::from_be_bytes(length.try_into().unwrap());
        at += ENTRY_BYTES + length as usize + DELIMITER.len();
    }
    // Three bottom layers, then a transition layer.
    assert_eq!(powers, [51, 51, 51, 128]);
    let (read, _, _) = read(&target);
    assert_eq!([read.light_power, read.bottom_light_power], [0.5, 0.2]);
}
