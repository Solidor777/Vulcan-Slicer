// SPDX-License-Identifier: AGPL-3.0-only

use std::fs;
use std::path::{Path, PathBuf};

use glam::Vec3;
use vulcan_geom::Mesh;
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

use super::*;
use crate::print::{
    Exposures, FileKind, Format, LayerFile, Moves, Picture, PrintSettings, Travel, pack,
    picture_sizes, write_print,
};
use crate::raster::{Edges, Run};

const PIXELS: [u32; 2] = [200, 160];
const PITCH_MM: f64 = 0.05;

/// The two boxes of the model, as the first and one past the last column and row of the pixels
/// they cover in the second file. The smaller one covers 150 pixels.
const BOXES: [[u32; 4]; 2] = [[40, 30, 120, 90], [140, 50, 155, 60]];

/// A folder of the test's own, moved to the recycle bin at the end.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        vulcan_io::recycle(&self.0).unwrap();
    }
}

fn settings() -> PrintSettings {
    let travel = Travel {
        height_mm: 5.0,
        speed_mm_s: 1.0,
    };
    let moves = Moves {
        lift: [travel; 2],
        down_speed_mm_s: [1.0; 2],
        rest_before_exposure_s: 1.0,
        rest_before_lift_s: 1.0,
        rest_after_lift_s: 1.0,
    };
    PrintSettings {
        machine: "Test machine".to_owned(),
        screen: Screen {
            pixels: PIXELS,
            size_mm: PIXELS.map(|pixels| f64::from(pixels) * PITCH_MM),
            mirrored: true,
        },
        build_height_mm: 300.0,
        layer_mm: 0.05,
        exposure_s: 2.5,
        exposures: Exposures::default(),
        support_exposure_s: None,
        bottom_exposure_s: 30.0,
        light_power: 1.0,
        bottom_light_power: 1.0,
        bottom_layers: 1,
        transition_layers: 0,
        bottom: moves,
        normal: moves,
        edges: Edges {
            smooth: true,
            faintest_grey: 0,
            blur_mm: 0.0,
        },
        smooth_between_layers: false,
        resin: "Test resin".to_owned(),
        resin_maker: String::new(),
        resin_type: "test type".to_owned(),
        film: String::new(),
        density_g_ml: 1.1,
        vat_celsius: 25.0,
        file: FileKind {
            format: Format::Pwsz,
            ending: "pp1m".to_owned(),
        },
    }
}

/// A layer with each of `boxes` lit, moved `left` columns to the left.
fn layer(boxes: &[[u32; 4]], left: u32) -> LayerRuns {
    let runs = (0..PIXELS[1]).flat_map(|row| {
        (0..PIXELS[0]).map(move |column| {
            let lit = boxes.iter().any(|&[x0, y0, x1, y1]| {
                (x0..x1).contains(&(column + left)) && (y0..y1).contains(&row)
            });
            Run {
                length: 1,
                grey: if lit { 255 } else { 0 },
            }
        })
    });
    LayerRuns::from_runs(PIXELS[0], PIXELS[1], runs)
}

fn print_file(folder: &Path, name: &str, layers: &[LayerRuns]) -> PrintFile {
    let settings = settings();
    let mut packed = LayerFile::create(&folder.join(format!("{name}.zip"))).unwrap();
    for runs in layers {
        let layer = pack(
            runs,
            &[],
            &settings.exposures,
            &settings.screen,
            &settings.file,
        );
        packed.add(layer).unwrap();
    }
    let previews: Vec<Picture> = picture_sizes(&settings.file)
        .iter()
        .map(|&size| Picture {
            size,
            rgba: vec![255; (size[0] * size[1] * 4) as usize],
        })
        .collect();
    let path = folder.join(format!("{name}.pp1m"));
    write_print(
        &path,
        &settings,
        &packed.finish().unwrap(),
        &previews,
        &mut |_| true,
    )
    .unwrap();
    PrintFile::open(&path).unwrap()
}

/// The boxes as closed solids five layers high, away from where the files show them.
fn model() -> Mesh {
    let mut mesh = Mesh::default();
    for [x0, y0, x1, y1] in BOXES {
        // The screen is mirrored, and rows count from the far edge.
        let x = [PIXELS[0] - x1, PIXELS[0] - x0];
        let y = [PIXELS[1] - y1, PIXELS[1] - y0];
        let first = mesh.vertices.len() as u32;
        for corner in 0..8usize {
            mesh.vertices.push(Vec3::new(
                (f64::from(x[corner & 1]) * PITCH_MM - 20.0) as f32,
                (f64::from(y[corner >> 1 & 1]) * PITCH_MM + 7.0) as f32,
                if corner & 4 == 0 { 1.0 } else { 1.25 },
            ));
        }
        let sides = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        for [a, b, c, d] in sides {
            mesh.faces.push([a, b, c].map(|corner| first + corner));
            mesh.faces.push([a, c, d].map(|corner| first + corner));
        }
    }
    mesh
}

#[test]
fn a_known_shift_and_a_missing_region_are_found() {
    let folder =
        Folder(std::env::temp_dir().join(format!("vulcan-resin-{}-compare", std::process::id())));
    fs::create_dir_all(&folder.0).unwrap();
    let mut ours: Vec<LayerRuns> = (0..5).map(|_| layer(&BOXES, 3)).collect();
    ours[3] = layer(&BOXES[..1], 3);
    let theirs: Vec<LayerRuns> = (0..5).map(|_| layer(&BOXES, 0)).collect();
    let mut ours = print_file(&folder.0, "ours", &ours);
    let mut theirs = print_file(&folder.0, "theirs", &theirs);
    let model = model();

    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "compare", move |task| {
        compare(&mut ours, &mut theirs, &model, task).unwrap()
    });
    let TaskEnd::Done(report) = task.wait() else {
        panic!("the comparison did not finish");
    };

    let [across, down] = report.shift_px;
    assert!((across - 3.0).abs() < 0.05, "{across}");
    assert!(down.abs() < 0.05, "{down}");
    let worst = &report.layers[0];
    assert_eq!(worst.layer, 3);
    assert_eq!(
        worst.regions,
        [Region {
            lit_by: Side::Theirs,
            pixels: 150,
            wide_px: 150,
            at_px: [140, 50],
            size_px: [15, 10],
            right: Side::Theirs,
        }]
    );
    assert_eq!(report.totals.only_ours_px, 0);
    assert_eq!(report.totals.only_theirs_px, 150);
    assert_eq!(report.totals.large_regions_ours_wrong, 1);
}

#[test]
fn a_one_pixel_line_is_no_large_fault() {
    let folder =
        Folder(std::env::temp_dir().join(format!("vulcan-resin-{}-line", std::process::id())));
    fs::create_dir_all(&folder.0).unwrap();
    let theirs: Vec<LayerRuns> = (0..5).map(|_| layer(&BOXES, 0)).collect();
    let mut ours = theirs.clone();
    ours[0] = layer(&[BOXES[0], BOXES[1], [10, 120, 170, 121]], 0);
    let mut ours = print_file(&folder.0, "ours", &ours);
    let mut theirs = print_file(&folder.0, "theirs", &theirs);
    let model = model();

    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "compare", move |task| {
        compare(&mut ours, &mut theirs, &model, task).unwrap()
    });
    let TaskEnd::Done(report) = task.wait() else {
        panic!("the comparison did not finish");
    };

    assert_eq!(report.totals.only_ours_px, 160);
    assert_eq!(report.totals.large_regions_ours_wrong, 0);
}
