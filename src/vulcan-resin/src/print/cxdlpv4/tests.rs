// SPDX-License-Identifier: AGPL-3.0-only

use std::fs;
use std::path::PathBuf;

use super::*;
use crate::print::Exposures;
use crate::print::bytes::checksum;
use crate::print::tests::write_lit_twice;
use crate::print::{
    LayerFile, Picture, PrintError, PrintFile, PrintSettings, pack, picture_sizes, write_print,
};
use crate::raster::{Edges, LayerRuns, Run, Screen};

const PIXELS: [u32; 2] = [640, 480];

/// A folder of a test's own, moved to the recycle bin at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Folder {
        let name = format!("vulcan-cxdlpv4-{}-{test}", std::process::id());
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
fn settings(pairs: bool) -> PrintSettings {
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    PrintSettings {
        machine: "CL-103".to_owned(),
        screen: Screen {
            pixels: PIXELS,
            size_mm: [228.096, 128.304],
            mirrored: true,
        },
        build_height_mm: 230.0,
        layer_mm: 0.05,
        exposure_s: 2.4,
        exposures: Exposures::default(),
        support_exposure_s: None,
        bottom_exposure_s: 33.0,
        bottom_layers: 2,
        transition_layers: 1,
        bottom: Moves {
            lift: [travel(3.0, 1.0), travel(4.0, 2.5)],
            down_speed_mm_s: [4.0, 0.75],
            rest_before_exposure_s: 5.0,
            rest_before_lift_s: 1.0,
            rest_after_lift_s: 2.0,
        },
        normal: Moves {
            lift: [travel(6.0, 3.0), travel(0.0, 0.0)],
            down_speed_mm_s: [5.0, 0.0],
            rest_before_exposure_s: 1.0,
            rest_before_lift_s: 0.25,
            rest_after_lift_s: 0.5,
        },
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
        light_power: 0.5,
        bottom_light_power: 0.2,
        density_g_ml: 1.15,
        vat_celsius: 0.0,
        file: FileKind {
            format: Format::CxdlpV4 { pairs },
            ending: "cxdlpv4".to_owned(),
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
    let target = folder.0.join("print.cxdlpv4");
    let layers = file.finish().unwrap();
    write_print(&target, settings, &layers, &pictures, &mut |_| true).unwrap();
    target
}

/// The 32-bit number that stands `at` bytes behind the machine's name.
fn behind_name(bytes: &[u8], at: usize) -> u32 {
    let name = u32::from_be_bytes([bytes[15], bytes[16], bytes[17], bytes[18]]) as usize;
    let at = 19 + name + at;
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

#[test]
fn a_white_row_of_eight_pixels_is_two_bytes_of_pairs() {
    let row = LayerRuns::from_runs(
        8,
        1,
        [Run {
            length: 8,
            grey: 255,
        }],
    );

    let code = CxdlpV4 { pairs: true }.code(&row);

    // The lit area, then the pair and its three repeats.
    assert_eq!(code[..4], 8_u32.to_be_bytes());
    assert_eq!(code[4..], [0xBF, 0x03]);
}

#[test]
fn a_cxdlpv4_file_reads_back_with_either_code() {
    let every = [36, 73, 109, 146, 182, 219, 255];
    let fine: Vec<u8> = (1..=127).map(|grey| grey * 2 + 1).collect();
    for (pairs, greys) in [(false, fine.as_slice()), (true, &every[..])] {
        let folder = Folder::new(if pairs { "pairs" } else { "sevens" });
        let settings = settings(pairs);
        let graded: Vec<(u32, u8)> = greys
            .iter()
            .zip((1..=3).cycle())
            .map(|(&grey, length)| (length, grey))
            .collect();
        let drawn = [
            layer(&graded),
            layer(&[]),
            // Runs that go on into further rows, from and up to an odd column.
            layer(&[(631, 0), (1300, 255), (5, 0), (700, greys[2])]),
            layer(&[(PIXELS[0] * PIXELS[1] - 1, 0), (1, 255)]),
            layer(&[(PIXELS[0] * PIXELS[1], 255)]),
        ];
        let target = written(&folder, &settings, &drawn);

        let mut file = PrintFile::open(&target).unwrap();

        assert_eq!(file.settings(), &settings);
        assert_eq!(file.layers(), 5);
        for (index, runs) in (0..).zip(&drawn) {
            assert_eq!(&file.layer(index).unwrap(), runs, "layer {index}");
        }
        let bytes = fs::read(&target).unwrap();
        let (body, sum) = bytes.split_at(bytes.len() - 4);
        assert_eq!(sum, checksum(0, body).to_be_bytes());
        // The light power of the other and of the bottom layers, then no key.
        assert_eq!(behind_name(&bytes, 64), 51 << 16 | 128);
        assert_eq!(behind_name(&bytes, 68), 0);
        // The last number of a picture's own settings is its light power.
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let table = behind_name(&bytes, 32) as usize;
        for (row, power) in [(0, 51.0), (4, 128.0)] {
            let record = word(table + row * 40 + 12) as usize;
            assert_eq!(f32::from_bits(word(record + 40)), power, "row {row}");
        }
    }
}

#[test]
fn a_height_lit_twice_has_two_rows_with_a_small_lift() {
    let folder = Folder::new("lit-twice");
    let target = folder.0.join("print.cxdlpv4");
    let mut settings = settings(false);

    write_lit_twice(&target, &mut settings);

    let bytes = fs::read(&target).unwrap();
    // The table of layers has a row of 40 bytes for each picture: the height, then the seconds,
    // the pause and where the picture's own settings are, whose first is the lift.
    let table = behind_name(&bytes, 32) as usize;
    assert_eq!(behind_name(&bytes, 36), 6);
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let rows: Vec<(f32, f32)> = (0..6)
        .map(|row| {
            let at = table + row * 40;
            let lift = f32::from_bits(word(word(at + 12) as usize));
            (f32::from_bits(word(at)), lift)
        })
        .collect();
    assert_eq!(rows[2], (0.15, 6.0));
    assert_eq!(rows[3], (0.15, 0.1));
}

#[test]
fn a_file_with_a_key_is_refused() {
    let folder = Folder::new("key");
    let settings = settings(false);
    let target = written(&folder, &settings, &[layer(&[])]);
    let mut bytes = fs::read(&target).unwrap();
    // The key, behind the machine's name.
    bytes[19 + "CL-103\0".len() + 68] = 7;
    fs::write(&target, bytes).unwrap();

    let refused = PrintFile::open(&target).err().unwrap();

    assert!(matches!(refused, PrintError::Encrypted { .. }));
    assert_eq!(
        refused.to_string(),
        "print.cxdlpv4 is encrypted, so it cannot be read."
    );
}
