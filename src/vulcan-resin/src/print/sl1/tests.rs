// SPDX-License-Identifier: AGPL-3.0-only

use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use zip::ZipArchive;

use super::*;
use crate::print::layers::{Layers, write_as};
use crate::print::narrow::narrowed_to;
use crate::print::pwsz::tests::settings;
use crate::print::{LayerFacts, Picture, Row};
use crate::raster::{Rings, draw};

/// A screen of 1 mm pixels, wider than deep.
const SCREEN: Screen = Screen {
    pixels: [16, 10],
    size_mm: [16.0, 10.0],
    mirrored: true,
};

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

/// Writes `drawn` as the `.sl1` file `print.sl1` in `folder`.
fn written(folder: &Path, settings: &PrintSettings, drawn: &[LayerRuns]) -> PathBuf {
    let (mut codes, mut rows) = (Vec::new(), Vec::new());
    for (index, runs) in (0..).zip(drawn) {
        codes.extend(Sl1.code(runs));
        rows.push(Row {
            layer: index,
            time: 0,
            end: codes.len() as u64,
        });
    }
    let layers = Layers {
        path: folder.join("layers"),
        facts: vec![
            LayerFacts {
                lit_px: 1,
                area_mm2: 1.0,
            };
            drawn.len()
        ],
        rows,
    };
    fs::write(&layers.path, codes).unwrap();
    let pictures: Vec<Picture> = PICTURE_SIZES
        .iter()
        .map(|&size| Picture {
            size,
            rgba: vec![255; (size[0] * size[1] * 4) as usize],
        })
        .collect();
    let target = folder.join("print.sl1");
    write_as(&Sl1, &target, settings, &layers, &pictures, &mut |_| true).unwrap();
    target
}

fn archive(path: &Path) -> ZipArchive<BufReader<File>> {
    ZipArchive::new(BufReader::new(File::open(path).unwrap())).unwrap()
}

#[test]
fn an_sl1_file_reads_back_as_it_was_narrowed() {
    let folder = Folder::new("sl1-reads-back");
    // Stretches of every length up to seven and many greys, so that neighbouring rows and
    // columns differ in every way.
    let drawn: Vec<LayerRuns> = (0..3)
        .map(|layer| {
            let runs = (0..60).map(|step| Run {
                length: (step * 5 + layer) % 7 + 1,
                grey: [0, 255, 0, 119, 1][(step * 3 + layer) as usize % 5],
            });
            LayerRuns::from_runs(SCREEN.pixels[0], SCREEN.pixels[1], runs)
        })
        .collect();
    for mirrored in [true, false] {
        let mut settings = settings();
        settings.screen = Screen { mirrored, ..SCREEN };
        let target = written(&folder.0, &settings, &drawn);

        let (read, count, mut file) = open(archive(&target), "print.sl1").unwrap();

        let mut held = narrowed_to(&settings, Sl1.holds()).settings;
        // What the file has no place for comes back as its start value.
        held.edges.faintest_grey = 0;
        held.edges.blur_mm = 0.0;
        held.smooth_between_layers = false;
        held.film.clear();
        held.vat_celsius = 0.0;
        held.file = FileKind {
            format: Format::Sl1,
            ending: "sl1".to_owned(),
        };
        assert_eq!(read, held);
        assert_eq!(count, 3);
        for (index, runs) in (0..).zip(&drawn) {
            let read = file.layer(index).unwrap();
            let read = LayerRuns::from_runs(SCREEN.pixels[0], SCREEN.pixels[1], read);
            assert_eq!(&read, runs, "layer {index}, mirrored {mirrored}");
        }
    }
}

#[test]
fn the_marked_corner_lies_where_prusa_puts_it() {
    let folder = Folder::new("sl1-corner");
    // A block 3 mm along the plate's width and 2 mm along its depth at the front left.
    let points = [[0.0, 0.0], [3.0, 0.0], [3.0, 2.0], [0.0, 2.0]].map(glam::Vec2::from);
    let block = Rings {
        points: &points,
        ring_ends: &[4],
    };
    let edges = Edges {
        smooth: false,
        faintest_grey: 0,
        blur_mm: 0.0,
    };
    let mut settings = settings();
    settings.screen = SCREEN;
    let target = written(&folder.0, &settings, &[draw(&[block], &SCREEN, &edges)]);

    let mut png = Vec::new();
    archive(&target)
        .by_name("print00000.png")
        .unwrap()
        .read_to_end(&mut png)
        .unwrap();
    let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
    let mut dots = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut dots).unwrap();

    // PrusaSlicer, portrait with display_mirror_x: the picture is as wide as the plate is deep,
    // a column is the distance from the front and a row the distance from the right. The front
    // left is therefore the first two columns of the last three rows.
    assert_eq!([reader.info().width, reader.info().height], [10, 16]);
    let expected: Vec<u8> = (0..16)
        .flat_map(|row| (0..10).map(move |column| (row, column)))
        .map(|(row, column)| if row >= 13 && column < 2 { 255 } else { 0 })
        .collect();
    assert_eq!(dots, expected);
}

#[test]
fn a_prusa_printer_finds_its_own_model_code_in_the_file() {
    for (rows, code) in [(1440, "SL1"), (1620, "SL1S")] {
        let folder = Folder::new(&format!("sl1-model-{rows}"));
        let mut settings = settings();
        settings.machine = "Resin printer in the hall".to_owned();
        settings.screen = Screen {
            pixels: [2560, rows],
            ..SCREEN
        };
        let dark = Run {
            length: 2560 * rows,
            grey: 0,
        };
        let target = written(
            &folder.0,
            &settings,
            &[LayerRuns::from_runs(2560, rows, [dark])],
        );

        let mut zip = archive(&target);
        for (entry, key) in [(CONFIG, "printerModel"), (SLICER, "printer_model")] {
            assert_eq!(values(&mut zip, entry, "print.sl1").unwrap()[key], code);
        }
        // The count takes in the layer after the fade, so the last transition layer is still lit
        // for longer than a normal one.
        let fade = settings.bottom_layers + settings.transition_layers + 1;
        let stated = values(&mut zip, CONFIG, "print.sl1").unwrap();
        assert_eq!(stated["numFade"], fade.to_string());
    }
}
