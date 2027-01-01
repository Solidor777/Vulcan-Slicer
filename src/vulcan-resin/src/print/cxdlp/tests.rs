// SPDX-License-Identifier: AGPL-3.0-only

use std::fs;
use std::path::PathBuf;

use super::*;
use crate::print::bytes::checksum;
use crate::print::{
    Exposures, FileKind, LayerFile, Moves, Picture, PrintError, PrintFile, PrintSettings, TimesWay,
    Travel, pack, picture_sizes, plan_times, write_print,
};
use crate::raster::{Edges, LayerRuns, Run, Screen};

const PIXELS: [u32; 2] = [640, 480];

/// A folder of a test's own, moved to the recycle bin at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Folder {
        let name = format!("vulcan-cxdlp-{}-{test}", std::process::id());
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

/// Settings that the form holds as they are.
fn settings() -> PrintSettings {
    let moves = |lift_mm, lift_mm_s| Moves {
        lift: [
            Travel {
                height_mm: lift_mm,
                speed_mm_s: lift_mm_s,
            },
            Travel {
                height_mm: 0.0,
                speed_mm_s: 0.0,
            },
        ],
        down_speed_mm_s: [3.0, 0.0],
        rest_before_exposure_s: 2.0,
        rest_before_lift_s: 0.0,
        rest_after_lift_s: 0.0,
    };
    PrintSettings {
        machine: "CL-60".to_owned(),
        screen: Screen {
            pixels: PIXELS,
            size_mm: [68.04, 51.5],
            mirrored: false,
        },
        build_height_mm: 0.0,
        layer_mm: 0.05,
        exposure_s: 2.4,
        exposures: Exposures::default(),
        support_exposure_s: None,
        bottom_exposure_s: 33.0,
        light_power: 1.0,
        bottom_light_power: 1.0,
        bottom_layers: 2,
        transition_layers: 0,
        bottom: moves(7.0, 1.0),
        normal: moves(6.0, 2.0),
        edges: Edges {
            smooth: true,
            faintest_grey: 0,
            blur_mm: 0.0,
        },
        smooth_between_layers: false,
        resin: "Test resin".to_owned(),
        resin_maker: String::new(),
        resin_type: String::new(),
        film: String::new(),
        density_g_ml: 0.0,
        vat_celsius: 0.0,
        file: FileKind {
            format: Format::Cxdlp,
            ending: "cxdlp".to_owned(),
        },
    }
}

fn layer(runs: &[(u32, u8)]) -> LayerRuns {
    let runs = runs.iter().map(|&(length, grey)| Run { length, grey });
    LayerRuns::from_runs(PIXELS[0], PIXELS[1], runs)
}

/// Writes `drawn` to a print file in `folder`.
fn written(folder: &Folder, settings: &PrintSettings, drawn: &[LayerRuns]) -> PathBuf {
    let mut file = LayerFile::create(&folder.0.join("layers")).unwrap();
    for runs in drawn {
        let packed = pack(
            runs,
            &[],
            &settings.exposures,
            &settings.screen,
            &settings.file,
        );
        file.add(packed).unwrap();
    }
    let pictures: Vec<Picture> = picture_sizes(&settings.file)
        .iter()
        .map(|&size| Picture {
            size,
            rgba: vec![255; (size[0] * size[1] * 4) as usize],
        })
        .collect();
    let target = folder.0.join("print.cxdlp");
    let layers = file.finish().unwrap();
    write_print(&target, settings, &layers, &pictures, &mut |_| true).unwrap();
    target
}

#[test]
fn a_column_of_pixels_is_one_run_of_six_bytes() {
    // Column 300, rows 100 to 199, white.
    let runs = (0..PIXELS[1]).flat_map(|row| {
        let grey = if (100..200).contains(&row) { 255 } else { 0 };
        [(300, 0), (1, grey), (PIXELS[0] - 301, 0)]
    });
    let runs: Vec<(u32, u8)> = runs.collect();

    let code = Cxdlp.code(&layer(&runs));

    // The lit area, the number of runs, the run and the mark after it.
    assert_eq!(code[..4], 100_u32.to_be_bytes());
    assert_eq!(code[4..8], 1_u32.to_be_bytes());
    assert_eq!(code[8..], [0x03, 0x20, 0x31, 0xC1, 0x2C, 0xFF, 0x0D, 0x0A]);
}

#[test]
fn the_area_of_a_layer_is_all_inside_the_outline_of_its_largest_piece() {
    // A ring of 20 by 20 pixels round a hollow of 10 by 10, and a solid square of 18 by 18 that
    // has more lit pixels than the ring.
    let lit = |x: u32, y: u32| {
        let ring = x < 20 && y < 20 && !((5..15).contains(&x) && (5..15).contains(&y));
        let square = (30..48).contains(&x) && y < 18;
        if ring || square { 255 } else { 0 }
    };
    let runs: Vec<(u32, u8)> = (0..PIXELS[1])
        .flat_map(|y| (0..PIXELS[0]).map(move |x| (1, lit(x, y))))
        .collect();

    let code = Cxdlp.code(&layer(&runs));

    assert_eq!(code[..4], 400_u32.to_be_bytes());
}

#[test]
fn the_checksum_is_that_of_the_format() {
    assert_eq!(checksum(0, b"123456789"), 0x2DFD_2D88);
    assert_eq!(checksum(checksum(0, b"1234"), b"56789"), 0x2DFD_2D88);
}

#[test]
fn a_cxdlp_file_reads_back_unchanged() {
    let folder = Folder::new("reads-back");
    let settings = settings();
    let greys: Vec<(u32, u8)> = (0..=255).map(|grey| (1 + grey % 3, grey as u8)).collect();
    let drawn = [
        layer(&greys),
        layer(&[]),
        // Runs that go on into further rows, up to the last pixel of the screen.
        layer(&[(630, 0), (1300, 255), (5, 0), (700, 128)]),
        layer(&[(PIXELS[0] * PIXELS[1] - 1, 0), (1, 1)]),
        layer(&[(PIXELS[0] * PIXELS[1], 255)]),
    ];
    let target = written(&folder, &settings, &drawn);

    let mut file = PrintFile::open(&target).unwrap();

    assert_eq!(file.settings(), &settings);
    assert_eq!(file.layers(), 5);
    for (index, runs) in (0..).zip(&drawn) {
        assert_eq!(&file.layer(index).unwrap(), runs, "layer {index}");
    }
    assert_eq!(file.exposures(0).unwrap(), [(33.0, drawn[0].clone())]);
    let bytes = fs::read(&target).unwrap();
    let (body, sum) = bytes.split_at(bytes.len() - 4);
    assert_eq!(sum, checksum(0, body).to_be_bytes());
    // Full light power, for the bottom and for the other layers.
    let power = power_at();
    assert_eq!(bytes[power..power + 4], [0, 255, 0, 255]);
}

#[test]
fn the_light_power_of_bottom_and_of_other_layers_is_written() {
    let folder = Folder::new("light-power");
    let mut settings = settings();
    settings.light_power = 0.5;
    settings.bottom_light_power = 0.2;

    let target = written(&folder, &settings, &[layer(&[])]);

    // The bottom layers' power, then the normal ones'.
    let bytes = fs::read(&target).unwrap();
    let power = power_at();
    assert_eq!(bytes[power..power + 4], [0, 51, 0, 128]);
    let read = PrintFile::open(&target).unwrap();
    assert_eq!(read.settings(), &settings);
}

/// Where the two light powers stand in a file of [`settings`]: behind the three pictures, the
/// sizes and nine numbers.
fn power_at() -> usize {
    let pictures: usize = [116, 290, 290].map(|side| side * side * 2 + 2).iter().sum();
    let header = 15 + 4 + "CL-60\0".len() + 6 + 64;
    let texts: usize = ["68.04", "51.5", "0.05"]
        .map(|text| 4 + 2 * text.len())
        .iter()
        .sum();
    header + pictures + texts + 9 * 2
}

#[test]
fn another_version_is_refused() {
    let folder = Folder::new("other-version");
    let target = written(&folder, &settings(), &[layer(&[])]);
    let mut bytes = fs::read(&target).unwrap();
    bytes[14] = 2;
    fs::write(&target, bytes).unwrap();

    let refused = PrintFile::open(&target).err().unwrap();

    assert!(matches!(refused, PrintError::OtherVersion { .. }));
    assert_eq!(
        refused.to_string(),
        "print.cxdlp is a version 2 print file, which cannot be read."
    );
}

#[test]
fn times_of_greys_start_from_the_time_the_file_holds() {
    let mut plan = plan_times(TimesWay::Grey, 2.44, &[2.44]);

    plan.hold_greys(202, &settings().file);

    assert_eq!(plan.base_s(), 2.4);
}
