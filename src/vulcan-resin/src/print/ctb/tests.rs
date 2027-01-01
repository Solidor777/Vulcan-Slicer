// SPDX-License-Identifier: AGPL-3.0-only

use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use super::*;
use crate::print::layers::write_as;
use crate::print::narrow::narrowed_to;
use crate::print::tests::write_lit_twice;
use crate::print::{Exposures, LayerFacts, Layers, Picture, Row};

/// A folder of a test's own, moved to the recycle bin at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Folder {
        let name = format!("vulcan-resin-ctb-{}-{test}", std::process::id());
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

/// Settings that use every setting.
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
            mirrored: true,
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
            format: Format::Ctb,
            ending: "ctb".to_owned(),
        },
    }
}

fn layer(runs: &[(u32, u8)]) -> LayerRuns {
    let runs = runs.iter().map(|&(length, grey)| Run { length, grey });
    LayerRuns::from_runs(PIXELS[0], PIXELS[1], runs)
}

/// Twelve layers, each with greys of its own.
fn drawn() -> Vec<LayerRuns> {
    (0..12u8)
        .map(|i| {
            let run = 100 + u32::from(i) * 7;
            layer(&[(run, 0), (400, 255), (1, 1 + i * 20), (90, 0), (200, 128)])
        })
        .collect()
}

/// Writes `drawn` as a file at `target`.
fn write(target: &Path, settings: &PrintSettings, drawn: &[LayerRuns]) {
    let path = target.with_extension("layers");
    let (mut codes, mut rows, mut facts) = (Vec::new(), Vec::new(), Vec::new());
    for (index, runs) in (0..).zip(drawn) {
        codes.extend(Ctb.code(runs));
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
    let pictures: Vec<Picture> = Ctb
        .picture_sizes()
        .iter()
        .map(|&size| Picture {
            size,
            rgba: vec![200; (size[0] * size[1] * 4) as usize],
        })
        .collect();
    write_as(&Ctb, target, settings, &layers, &pictures, &mut |_| true).unwrap();
}

fn open_at(path: &Path) -> Result<(PrintSettings, u32, CtbFile), PrintError> {
    let file = BufReader::new(File::open(path).unwrap());
    open(file, path.file_name().unwrap().to_str().unwrap())
}

/// What the file states of `settings`: the movement as narrowed, and nothing for what the form
/// has no place for.
fn held(settings: &PrintSettings) -> PrintSettings {
    let mut held = narrowed_to(settings, Ctb.holds()).settings;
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

/// `read` with each number that lies within 0.01 of the one in `held` taken from there, so that
/// an equality shows what differs by more.
fn near(mut read: PrintSettings, held: &PrintSettings) -> PrintSettings {
    let snap = |value: &mut f64, target: f64| {
        if (*value - target).abs() <= 0.01 {
            *value = target;
        }
    };
    snap(&mut read.screen.size_mm[0], held.screen.size_mm[0]);
    snap(&mut read.screen.size_mm[1], held.screen.size_mm[1]);
    snap(&mut read.build_height_mm, held.build_height_mm);
    snap(&mut read.layer_mm, held.layer_mm);
    snap(&mut read.exposure_s, held.exposure_s);
    snap(&mut read.bottom_exposure_s, held.bottom_exposure_s);
    snap(&mut read.density_g_ml, held.density_g_ml);
    for (moves, target) in [
        (&mut read.bottom, &held.bottom),
        (&mut read.normal, &held.normal),
    ] {
        for stage in 0..2 {
            let (travel, to) = (&mut moves.lift[stage], target.lift[stage]);
            snap(&mut travel.height_mm, to.height_mm);
            snap(&mut travel.speed_mm_s, to.speed_mm_s);
            snap(
                &mut moves.down_speed_mm_s[stage],
                target.down_speed_mm_s[stage],
            );
        }
        snap(
            &mut moves.rest_before_exposure_s,
            target.rest_before_exposure_s,
        );
        snap(&mut moves.rest_before_lift_s, target.rest_before_lift_s);
        snap(&mut moves.rest_after_lift_s, target.rest_after_lift_s);
    }
    read
}

fn greys(runs: impl IntoIterator<Item = Run>) -> Vec<u8> {
    runs.into_iter()
        .flat_map(|run| std::iter::repeat_n(run.grey, run.length as usize))
        .collect()
}

#[test]
fn a_ctb_file_reads_back_as_it_was_narrowed() {
    let folder = Folder::new("reads-back");
    let target = folder.0.join("print.ctb");
    let settings = settings();
    let drawn = drawn();
    write(&target, &settings, &drawn);

    let (read, count, mut file) = open_at(&target).unwrap();

    let held = held(&settings);
    assert_eq!(near(read, &held), held);
    assert_eq!(count, 12);
    for (index, runs) in (0..).zip(&drawn) {
        let set = greys(runs.runs());
        let back = greys(file.row(index).unwrap());
        assert_eq!(back.len(), set.len(), "layer {index}");
        for (&set, &back) in set.iter().zip(&back) {
            let most = if matches!(set, 0 | 255) { 0 } else { 2 };
            assert!(
                set.abs_diff(back) <= most && (set > 0) == (back > 0),
                "layer {index}: {set} read back as {back}"
            );
        }
    }
}

#[test]
fn two_files_of_one_project_are_equal() {
    let folder = Folder::new("equal");
    let [first, second] = ["first.ctb", "second.ctb"].map(|name| folder.0.join(name));
    write(&first, &settings(), &drawn());
    write(&second, &settings(), &drawn());

    assert_eq!(fs::read(first).unwrap(), fs::read(second).unwrap());
}

#[test]
fn a_page_begins_after_four_gigabytes() {
    assert_eq!(page_of(4_294_967_296 + 100), [1, 100]);
}

#[test]
fn version_4_is_refused() {
    let folder = Folder::new("version-4");
    let target = folder.0.join("print.ctb");
    write(&target, &settings(), &drawn());
    let whole = fs::read(&target).unwrap();

    // The version alone, the magic number of version 4 and that of the encrypted form.
    for (at, value) in [(4, 4), (0, 0x12FD_0106), (0, 0x12FD_0107u32)] {
        let mut changed = whole.clone();
        changed[at..at + 4].copy_from_slice(&value.to_le_bytes());
        fs::write(&target, changed).unwrap();

        assert!(matches!(
            open_at(&target),
            Err(PrintError::NotAPrintFile { .. })
        ));
    }
}

#[test]
fn a_height_lit_twice_reads_back() {
    let folder = Folder::new("lit-twice");
    let target = folder.0.join("print.ctb");
    let mut settings = settings();

    write_lit_twice(&target, &mut settings);

    let bytes = fs::read(&target).unwrap();
    // The number of rows and where their table starts, as the header states them.
    let word_at = |place: usize| u32::from_le_bytes(bytes[place..place + 4].try_into().unwrap());
    let number_at = |place: usize| f32::from_bits(word_at(place));
    let table_at = word_at(16 * 4) as usize;
    assert_eq!(word_at(17 * 4), 6);
    // Row 3 lights the height of row 2 again. Its pause has the rests round the lift, 0.25 s and
    // 0.5 s, and 0.1 mm up at 3 mm/s and down at the one way down of the file, the bottom layers'
    // slower 0.75 mm/s, without the 1 s before the light.
    let repeated = table_at + 3 * ROW_BYTES as usize;
    assert_eq!(number_at(repeated + 2 * 4), 0.92);
    // The long row stands ahead of the data: the row, its size, then the lift and its speed.
    let data_at = word_at(repeated + 3 * 4);
    let long_row = (data_at - LONG_ROW_BYTES) as usize;
    let lift = long_row + ROW_BYTES as usize + 4;
    assert_eq!([number_at(lift), number_at(lift + 4)], [0.1, 180.0]);
    // The way down, after two words that are empty.
    assert_eq!(number_at(lift + 4 * 4), 45.0);
}

#[test]
fn the_light_power_is_in_the_header_and_in_every_layer() {
    let folder = Folder::new("light-power");
    let target = folder.0.join("print.ctb");
    let mut settings = settings();
    settings.light_power = 0.5;
    settings.bottom_light_power = 0.2;

    write(&target, &settings, &drawn());

    let bytes = fs::read(&target).unwrap();
    // The light of the normal layers, then that of the bottom ones.
    assert_eq!(bytes[96..100], [128, 0, 51, 0]);
    let table_at = word(&bytes, 16) as usize;
    let layer_power = |layer: usize| {
        let row = &bytes[table_at + layer * ROW_BYTES as usize..];
        // The light is the last number of the long row, which ends where the data starts.
        let data_at = word(row, 3) as usize;
        number(&bytes[data_at - 4..], 0)
    };
    assert_eq!([0, 1, 2, 11].map(layer_power), [51.0, 51.0, 128.0, 128.0]);
    let (read, _, _) = open_at(&target).unwrap();
    assert_eq!([read.light_power, read.bottom_light_power], [0.5, 0.2]);
}
