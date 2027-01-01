// SPDX-License-Identifier: AGPL-3.0-only

use std::fs::{self, File};
use std::io::Read;

use serde_json::Value;
use zip::ZipArchive;

use crate::print::{
    Exposures, FileKind, Format, LayerFile, Moves, Picture, PrintFile, PrintSettings, TimesWay,
    Travel, code, pack, picture_sizes, write_print,
};
use crate::raster::{Edges, LayerRuns, Run, Screen};

const SCREEN: Screen = Screen {
    pixels: [64, 32],
    size_mm: [64.0, 32.0],
    mirrored: true,
};

/// Settings with a value of its own in every field, for the tests of the forms.
pub(in crate::print) fn settings() -> PrintSettings {
    let travel = |height_mm, speed_mm_s| Travel {
        height_mm,
        speed_mm_s,
    };
    let moves = |height_mm, rest_s| Moves {
        lift: [travel(height_mm, 1.0), travel(2.0, 2.5)],
        down_speed_mm_s: [4.0, 0.75],
        rest_before_exposure_s: rest_s,
        rest_before_lift_s: 0.25,
        rest_after_lift_s: 0.5,
    };
    PrintSettings {
        machine: "Test machine".to_owned(),
        screen: SCREEN,
        build_height_mm: 300.0,
        layer_mm: 0.05,
        exposure_s: 2.5,
        exposures: Exposures::default(),
        support_exposure_s: None,
        bottom_exposure_s: 33.0,
        light_power: 1.0,
        bottom_light_power: 1.0,
        bottom_layers: 5,
        transition_layers: 4,
        bottom: moves(3.0, 5.0),
        normal: moves(6.0, 1.0),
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
            format: Format::Pwsz,
            ending: "pp1m".to_owned(),
        },
    }
}

#[test]
fn each_newer_anycubic_ending_names_its_machine() {
    let name = format!("vulcan-resin-{}-endings", std::process::id());
    let folder = std::env::temp_dir().join(name);
    fs::create_dir_all(&folder).unwrap();
    let runs = [(100, 0), (40, 255), (20, 119)].map(|(length, grey)| Run { length, grey });
    let drawn = LayerRuns::from_runs(SCREEN.pixels[0], SCREEN.pixels[1], runs);

    for ending in ["pp1m", "pp1", "pm4u", "pm7", "pm7m", "pwsz"] {
        let mut settings = settings();
        settings.file = FileKind {
            format: Format::Pwsz,
            ending: ending.to_owned(),
        };
        let sizes = picture_sizes(&settings.file);
        assert_eq!(sizes, [[224, 168], [336, 252]]);
        let pictures: Vec<Picture> = sizes
            .iter()
            .map(|&size| Picture {
                size,
                rgba: vec![255; (size[0] * size[1] * 4) as usize],
            })
            .collect();
        let mut layers = LayerFile::create(&folder.join(format!("{ending}.layers"))).unwrap();
        let packed = pack(&drawn, &[], &settings.exposures, &SCREEN, &settings.file);
        layers.add(packed).unwrap();
        let layers = layers.finish().unwrap();
        let target = folder.join(format!("print.{ending}"));
        write_print(&target, &settings, &layers, &pictures, &mut |_| true).unwrap();

        let mut zip = ZipArchive::new(File::open(&target).unwrap()).unwrap();
        let mut machine = String::new();
        zip.by_name("anycubic_photon_resins.pwsp")
            .unwrap()
            .read_to_string(&mut machine)
            .unwrap();
        let machine: Value = serde_json::from_str(&machine).unwrap();
        assert_eq!(machine["machine_type"]["key_suffix"], ending);
        for (index, size) in sizes.iter().enumerate() {
            let mut png = Vec::new();
            zip.by_name(&format!("preview_images/preview_{index}.png"))
                .unwrap()
                .read_to_end(&mut png)
                .unwrap();
            let reader = png::Decoder::new(std::io::Cursor::new(png))
                .read_info()
                .unwrap();
            assert_eq!([reader.info().width, reader.info().height], *size);
        }
        let mut read = PrintFile::open(&target).unwrap();
        assert_eq!(read.settings().file, settings.file);
        assert_eq!(read.settings().machine, settings.machine);
        assert_eq!(read.layer(0).unwrap(), drawn);
    }
    vulcan_io::recycle(&folder).unwrap();
}

#[test]
fn the_second_picture_reads_back() {
    let name = format!("vulcan-resin-{}-second-picture", std::process::id());
    let folder = std::env::temp_dir().join(name);
    fs::create_dir_all(&folder).unwrap();
    let picture = |runs: &[(u32, u8)]| {
        let runs = runs.iter().map(|&(length, grey)| Run { length, grey });
        LayerRuns::from_runs(SCREEN.pixels[0], SCREEN.pixels[1], runs)
    };
    let whole = picture(&[(100, 0), (60, 255)]);
    let supports = picture(&[(140, 0), (20, 255)]);
    let blank = picture(&[]);
    let settings = PrintSettings {
        exposure_s: 2.0,
        bottom_layers: 1,
        transition_layers: 1,
        exposures: Exposures {
            way: TimesWay::Second,
            added_s: vec![1.0],
            shades: Vec::new(),
        },
        ..settings()
    };
    let mut layers = LayerFile::create(&folder.join("print.layers")).unwrap();
    for index in 0..5 {
        let later = if index < 2 { &blank } else { &supports };
        let later = std::slice::from_ref(later);
        let packed = pack(&whole, later, &settings.exposures, &SCREEN, &settings.file);
        layers.add(packed).unwrap();
    }
    let layers = layers.finish().unwrap();
    let target = folder.join("print.pp1m");
    write_print(&target, &settings, &layers, &[], &mut |_| true).unwrap();

    let mut zip = ZipArchive::new(File::open(&target).unwrap()).unwrap();
    let images: Vec<String> = (0..zip.len())
        .map(|index| zip.by_index(index).unwrap().name().unwrap().into_owned())
        .filter(|name| name.contains("_images/layer_"))
        .collect();
    let expected: Vec<String> = (0..5)
        .flat_map(|index| {
            ["layer", "support"].map(|kind| format!("{kind}_images/layer_{index}.pw0Img"))
        })
        .collect();
    assert_eq!(images, expected);
    let mut machine = String::new();
    zip.by_name("anycubic_photon_resins.pwsp")
        .unwrap()
        .read_to_string(&mut machine)
        .unwrap();
    let machine: Value = serde_json::from_str(&machine).unwrap();
    for resins in ["factory_resins", "user_resins"] {
        let stated = &machine["machine_extern"][resins][0]["slice_extpara"];
        assert_eq!(stated["separate_support_img_enabled"], true);
        assert_eq!(stated["separate_support_exposure_delayed"], 1.0);
    }

    let mut read = PrintFile::open(&target).unwrap();
    assert_eq!(read.settings().exposures, settings.exposures);
    for index in 0..2 {
        let exposures = read.exposures(index).unwrap();
        assert_eq!(exposures.len(), 1);
        assert_eq!(exposures[0].1, whole);
        let mut coded = Vec::new();
        zip.by_name(&format!("support_images/layer_{index}.pw0Img"))
            .unwrap()
            .read_to_end(&mut coded)
            .unwrap();
        let runs = code::decode(&coded).unwrap();
        assert!(runs.iter().all(|run| run.grey == 0));
    }
    // Layer 2 is the first with a second picture.
    for index in [2, 3] {
        assert_eq!(
            read.exposures(index).unwrap(),
            [(2.0, whole.clone()), (1.0, supports.clone())]
        );
    }
    assert_eq!(read.layer(3).unwrap(), whole);
    drop((read, zip));
    vulcan_io::recycle(&folder).unwrap();
}
