// SPDX-License-Identifier: AGPL-3.0-only
//! The machines that come with the program.

use std::collections::BTreeSet;

use vulcan_graph::{ParamName, Value};

use crate::built_in::P1_MAX_ENDING;
use crate::start_values::{
    ANYCUBIC_HIGH, ANYCUBIC_HIGH_QUICK, ANYCUBIC_LOW, CREALITY_LD_002H, CREALITY_LD_002R,
    CREALITY_LD_006, ELEGOO_MARS, ELEGOO_MARS_4, ELEGOO_SATURN, ELEGOO_SATURN_4, EPAX_E6_MONO,
    EPAX_E10_MONO, EPAX_X133_4K_MONO, OTHER_PRINTER, PEOPOLY_PHENOM, PEOPOLY_PHENOM_L,
    PEOPOLY_PHENOM_NOIR, PEOPOLY_PHENOM_XXL, PHOTON_S, PHOTON_ULTRA, PHROZEN_SHUFFLE_16,
    PHROZEN_SONIC_4K, PHROZEN_SONIC_MIGHTY_4K, PRUSA_SL1, PRUSA_SL1S_SPEED, QIDI_I_BOX_MONO,
    QIDI_S_BOX, QIDI_SHADOW, Start,
};
use crate::{Kind, MachineValues, Profile, photon_p1_max};

#[cfg(test)]
mod tests;

/// The smallest and largest layer height of the machines of the table, in millimetres.
pub(crate) const LAYER_MM: [f64; 2] = [0.01, 0.2];

/// The format of the files a machine reads.
#[derive(Clone, Copy)]
enum FileType {
    /// The newer Anycubic format.
    Pwsz,
    /// The older Anycubic format, of the version given.
    Anycubic(u32),
    /// The `.goo` format.
    Goo,
    /// The plain `.ctb` format.
    Ctb,
    /// The `.sl1` format.
    Sl1,
    /// Creality's `.cxdlp` format.
    Cxdlp,
    /// Creality's `.cxdlpv4` format.
    CxdlpV4,
}

use FileType::{Anycubic, Ctb, Cxdlp, CxdlpV4, Goo, Pwsz, Sl1};

/// One machine of the table.
struct Machine {
    maker: &'static str,
    /// The profile's name.
    name: &'static str,
    /// The machine's name as its print files write it.
    print_name: &'static str,
    /// The ending of its print files, without the point.
    ending: &'static str,
    file_type: FileType,
    /// The screen's pixels across and deep.
    pixels: [u32; 2],
    /// The width and depth of the screen and the height that can be printed, in millimetres.
    size_mm: [f64; 3],
    /// Whether the image is mirrored.
    mirrored: bool,
    /// What its resins start with.
    start: &'static Start,
}

impl Machine {
    /// The machine, its resins starting with `start`.
    const fn starting(self, start: &'static Start) -> Machine {
        Machine { start, ..self }
    }

    /// The machine, its image not mirrored.
    const fn unmirrored(self) -> Machine {
        Machine {
            mirrored: false,
            ..self
        }
    }
}

/// One line of the table: a machine that mirrors the image, without its own start of a resin.
const fn row(
    maker: &'static str,
    name: &'static str,
    print_name: &'static str,
    ending: &'static str,
    file_type: FileType,
    pixels: [u32; 2],
    size_mm: [f64; 3],
) -> Machine {
    Machine {
        maker,
        name,
        print_name,
        ending,
        file_type,
        pixels,
        size_mm,
        mirrored: true,
        start: &OTHER_PRINTER,
    }
}

/// The machines beside the Photon P1 Max, by maker, then name.
///
/// Sources: the printer definitions of PrusaSlicer that UVtools ships, `PrusaSlicer/printer/*.ini`,
/// for the screen, the height and, where they give one, the version of the file; UVtools' machine list,
/// `UVtools.Core/Printer/Machine.cs`, for the same machines; and the names UVtools gives the
/// older Anycubic machines, `MachineName` in `UVtools.Core/FileFormats/AnycubicFile.cs`, as the
/// names in their print files. The other names in print files are the maker and the model.
/// The two Prusa machines take their screen from PrusaSlicer's own presets,
/// `resources/presets/prusa-research-sla/PrusaResearchSLA/preset-sla-printer.yaml`, where x is
/// the wide side, as the `.sl1` files state it.
/// Neither list gives the version of the Photon Mono 4; it is taken to be that of the Mono 2. The
/// screen of the Mars 4 DLP is the one on the maker's specification page,
/// wiki.elegoo.com/mars/spec, not the one of UVtools.
/// Of Creality's `.cxdlp` and `.cxdlpv4` machines the name in print files is the one UVtools
/// writes for the machine's definition, as the `MachineName` setters of `CrealityCXDLPFile.cs`
/// and `CrealityCXDLPv4File.cs` cut it.
/// No value of this table has been tried on a printer.
#[rustfmt::skip]
const MACHINES: [Machine; 77] = [
    row("Anycubic", "Anycubic Photon D2", "Photon D2", "dl2p", Anycubic(517), [2560, 1440], [130.56, 73.44, 165.0]).starting(&ANYCUBIC_HIGH_QUICK),
    row("Anycubic", "Anycubic Photon M3", "Photon M3", "pm3", Anycubic(516), [4096, 2560], [163.84, 102.4, 180.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon M3 Max", "Photon M3 Max", "pm3m", Anycubic(516), [6480, 3600], [298.08, 165.6, 300.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon M3 Plus", "Photon M3 Plus", "pwmb", Anycubic(517), [5760, 3600], [198.15, 123.84, 245.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon M3 Premium", "Photon M3 Premium", "pm3r", Anycubic(517), [7680, 4320], [218.88, 123.12, 250.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon Mono", "Photon Mono", "pwmo", Anycubic(516), [1620, 2560], [82.62, 130.56, 165.0]).starting(&ANYCUBIC_LOW),
    row("Anycubic", "Anycubic Photon Mono 2", "Photon Mono 2", "pm3n", Anycubic(517), [4096, 2560], [143.36, 89.6, 165.0]).starting(&ANYCUBIC_LOW),
    row("Anycubic", "Anycubic Photon Mono 4", "Photon Mono 4", "pm4n", Anycubic(517), [9024, 5120], [153.408, 87.04, 165.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon Mono 4 Ultra", "Anycubic Photon Mono 4 Ultra", "pm4u", Pwsz, [9024, 5120], [153.408, 87.04, 165.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon Mono 4K", "Photon Mono 4K", "pwma", Anycubic(516), [3840, 2400], [134.4, 84.0, 165.0]).starting(&ANYCUBIC_LOW),
    row("Anycubic", "Anycubic Photon Mono M5", "Photon Mono M5", "pm5", Anycubic(517), [11520, 5120], [218.88, 122.88, 200.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon Mono M5s", "Photon Mono M5s", "pm5s", Anycubic(518), [11520, 5120], [218.88, 122.88, 200.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon Mono M5s Pro", "Photon Mono M5s Pro", "m5sp", Anycubic(518), [13312, 5120], [223.642, 126.976, 200.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon Mono M7", "Anycubic Photon Mono M7", "pm7", Pwsz, [13312, 5120], [223.642, 126.976, 230.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon Mono M7 Max", "Anycubic Photon Mono M7 Max", "pm7m", Pwsz, [6480, 3600], [298.08, 165.6, 300.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon Mono M7 Pro", "Anycubic Photon Mono M7 Pro", "pwsz", Pwsz, [13312, 5120], [223.642, 126.976, 230.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon Mono SE", "Photon Mono SE", "pwms", Anycubic(516), [1620, 2560], [82.62, 130.56, 160.0]).starting(&ANYCUBIC_LOW),
    row("Anycubic", "Anycubic Photon Mono SQ", "Photon Mono SQ", "pmsq", Anycubic(516), [2400, 2560], [120.0, 128.0, 200.0]).starting(&ANYCUBIC_HIGH_QUICK),
    row("Anycubic", "Anycubic Photon Mono X", "Photon Mono X", "pwmx", Anycubic(516), [3840, 2400], [192.0, 120.0, 245.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon Mono X 6K", "Photon Mono X 6K", "pwmb", Anycubic(516), [5760, 3600], [198.15, 123.84, 245.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon Mono X 6Ks", "Photon Mono X 6Ks", "px6s", Anycubic(517), [5760, 3600], [195.84, 122.4, 200.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon Mono X2", "Photon Mono X2", "pmx2", Anycubic(517), [4096, 2560], [196.61, 122.88, 200.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon P1", "Anycubic Photon P1", "pp1", Pwsz, [13312, 5120], [223.642, 126.976, 230.0]).starting(&ANYCUBIC_HIGH),
    row("Anycubic", "Anycubic Photon S", "Photon S", "pws", Anycubic(1), [1440, 2560], [68.04, 120.96, 165.0]).starting(&PHOTON_S),
    row("Anycubic", "Anycubic Photon Ultra", "Photon Ultra", "dlp", Anycubic(516), [1280, 720], [102.4, 57.6, 165.0]).starting(&PHOTON_ULTRA),
    row("Anycubic", "Anycubic Photon X", "Photon X", "pwx", Anycubic(1), [2560, 1600], [192.0, 120.0, 245.0]).starting(&ANYCUBIC_HIGH_QUICK),
    row("Anycubic", "Anycubic Photon Zero", "Photon Zero", "pw0", Anycubic(1), [480, 854], [55.4, 98.63, 150.0]).starting(&PHOTON_S),
    row("Creality", "Creality CT-005 Pro", "CT-005", "cxdlp", Cxdlp, [3840, 2400], [192.0, 120.0, 250.0]).unmirrored(),
    row("Creality", "Creality CT-133 Pro", "CT133", "cxdlp", Cxdlp, [3840, 2160], [293.76, 165.24, 300.0]).unmirrored(),
    row("Creality", "Creality Halot Lite", "CL-89L", "cxdlp", Cxdlp, [3840, 2400], [192.0, 120.0, 200.0]).unmirrored(),
    row("Creality", "Creality Halot Mage", "CL-103L", "cxdlpv4", CxdlpV4, [7680, 4320], [228.096, 128.304, 230.0]),
    row("Creality", "Creality Halot Mage Pro", "CL-103", "cxdlpv4", CxdlpV4, [7680, 4320], [228.096, 128.304, 230.0]),
    row("Creality", "Creality Halot Max", "CL-133", "cxdlp", Cxdlp, [3840, 2160], [293.76, 165.24, 300.0]).unmirrored(),
    row("Creality", "Creality Halot One", "CL-60", "cxdlp", Cxdlp, [1620, 2560], [81.0, 128.0, 160.0]).unmirrored(),
    row("Creality", "Creality Halot One Plus", "CL-79", "cxdlp", Cxdlp, [4320, 2560], [172.8, 102.4, 160.0]).unmirrored(),
    row("Creality", "Creality Halot One Pro", "CL-70", "cxdlp", Cxdlp, [2560, 2400], [130.56, 122.4, 160.0]).unmirrored(),
    row("Creality", "Creality Halot Ray", "CL925", "cxdlp", Cxdlp, [5760, 3600], [198.14, 123.84, 210.0]).unmirrored(),
    row("Creality", "Creality Halot Sky", "CL-89", "cxdlp", Cxdlp, [3840, 2400], [192.0, 120.0, 200.0]).unmirrored(),
    row("Creality", "Creality Halot Sky Plus", "CL-92", "cxdlp", Cxdlp, [5760, 3600], [198.14, 123.84, 210.0]).unmirrored(),
    row("Creality", "Creality Halot X1", "HALOT-X1", "cxdlpv4", CxdlpV4, [15120, 6230], [211.68, 118.37, 200.0]).unmirrored(),
    row("Creality", "Creality LD-002H", "Creality LD-002H", "ctb", Ctb, [1620, 2560], [82.62, 130.56, 160.0]).starting(&CREALITY_LD_002H),
    row("Creality", "Creality LD-002R", "Creality LD-002R", "ctb", Ctb, [1440, 2560], [68.04, 120.96, 160.0]).starting(&CREALITY_LD_002R),
    row("Creality", "Creality LD-006", "Creality LD-006", "ctb", Ctb, [3840, 2400], [192.0, 120.0, 245.0]).starting(&CREALITY_LD_006),
    row("Elegoo", "Elegoo Mars", "Elegoo Mars", "ctb", Ctb, [1440, 2560], [68.04, 120.96, 150.0]).starting(&ELEGOO_MARS),
    row("Elegoo", "Elegoo Mars 4", "Elegoo Mars 4", "goo", Goo, [8520, 4320], [153.36, 77.76, 175.0]).starting(&ELEGOO_MARS_4),
    row("Elegoo", "Elegoo Mars 4 DLP", "Elegoo Mars 4 DLP", "goo", Goo, [2560, 1440], [132.8, 74.7, 150.0]).starting(&ELEGOO_MARS_4),
    row("Elegoo", "Elegoo Mars 4 Max", "Elegoo Mars 4 Max", "goo", Goo, [5760, 3600], [195.84, 122.4, 150.0]).starting(&ELEGOO_MARS_4),
    row("Elegoo", "Elegoo Mars 4 Ultra", "Elegoo Mars 4 Ultra", "goo", Goo, [8520, 4320], [153.36, 77.76, 165.0]).starting(&ELEGOO_MARS_4),
    row("Elegoo", "Elegoo Mars 5", "Elegoo Mars 5", "goo", Goo, [4098, 2560], [143.43, 89.6, 150.0]).starting(&ELEGOO_MARS_4),
    row("Elegoo", "Elegoo Mars C", "Elegoo Mars C", "ctb", Ctb, [1440, 2560], [68.04, 120.96, 150.0]).starting(&ELEGOO_MARS),
    row("Elegoo", "Elegoo Saturn", "Elegoo Saturn", "ctb", Ctb, [3840, 2400], [192.0, 120.0, 200.0]).starting(&ELEGOO_SATURN),
    row("Elegoo", "Elegoo Saturn 3", "Elegoo Saturn 3", "goo", Goo, [11520, 5120], [218.88, 122.88, 250.0]).starting(&ELEGOO_SATURN),
    row("Elegoo", "Elegoo Saturn 3 Ultra", "Elegoo Saturn 3 Ultra", "goo", Goo, [11520, 5120], [218.88, 122.88, 260.0]).starting(&ELEGOO_SATURN),
    row("Elegoo", "Elegoo Saturn 4", "Elegoo Saturn 4", "goo", Goo, [11520, 5120], [218.88, 122.88, 220.0]).starting(&ELEGOO_SATURN_4),
    row("EPAX", "EPAX E10 Mono", "EPAX E10 Mono", "ctb", Ctb, [3840, 2400], [192.0, 120.0, 250.0]).starting(&EPAX_E10_MONO),
    row("EPAX", "EPAX E6 Mono", "EPAX E6 Mono", "ctb", Ctb, [1620, 2560], [81.0, 128.0, 155.0]).starting(&EPAX_E6_MONO),
    row("EPAX", "EPAX X1", "EPAX X1", "ctb", Ctb, [1440, 2560], [68.04, 120.96, 155.0]).starting(&EPAX_E6_MONO),
    row("EPAX", "EPAX X10", "EPAX X10", "ctb", Ctb, [1600, 2560], [135.36, 216.57, 250.0]).starting(&EPAX_E10_MONO),
    row("EPAX", "EPAX X10 4K Mono", "EPAX X10 4K Mono", "ctb", Ctb, [3840, 2400], [192.0, 120.0, 250.0]).starting(&EPAX_E10_MONO),
    row("EPAX", "EPAX X133 4K Mono", "EPAX X133 4K Mono", "ctb", Ctb, [3840, 2160], [293.76, 165.24, 400.0]).starting(&EPAX_X133_4K_MONO),
    row("EPAX", "EPAX X156 4K Color", "EPAX X156 4K Color", "ctb", Ctb, [3840, 2160], [345.6, 194.4, 400.0]).starting(&EPAX_X133_4K_MONO),
    row("EPAX", "EPAX X1K 2K Mono", "EPAX X1K 2K Mono", "ctb", Ctb, [1620, 2560], [82.62, 130.56, 155.0]).starting(&EPAX_E6_MONO),
    row("Peopoly", "Peopoly Phenom", "Peopoly Phenom", "ctb", Ctb, [3840, 2160], [276.48, 155.52, 400.0]).starting(&PEOPOLY_PHENOM),
    row("Peopoly", "Peopoly Phenom L", "Peopoly Phenom L", "ctb", Ctb, [3840, 2160], [345.6, 194.4, 400.0]).starting(&PEOPOLY_PHENOM_L),
    row("Peopoly", "Peopoly Phenom Noir", "Peopoly Phenom Noir", "ctb", Ctb, [3840, 2160], [293.76, 165.24, 400.0]).starting(&PEOPOLY_PHENOM_NOIR),
    row("Peopoly", "Peopoly Phenom XXL", "Peopoly Phenom XXL", "ctb", Ctb, [3840, 2160], [526.08, 295.92, 550.0]).starting(&PEOPOLY_PHENOM_XXL),
    row("Phrozen", "Phrozen Shuffle 16", "Phrozen Shuffle 16", "ctb", Ctb, [3840, 2160], [337.92, 190.08, 400.0]).starting(&PHROZEN_SHUFFLE_16),
    row("Phrozen", "Phrozen Sonic 4K", "Phrozen Sonic 4K", "ctb", Ctb, [3840, 2160], [134.4, 75.6, 200.0]).starting(&PHROZEN_SONIC_4K),
    row("Phrozen", "Phrozen Sonic Mighty 4K", "Phrozen Sonic Mighty 4K", "ctb", Ctb, [3840, 2400], [199.68, 124.8, 220.0]).starting(&PHROZEN_SONIC_MIGHTY_4K),
    row("Phrozen", "Phrozen Sonic Mini 4K", "Phrozen Sonic Mini 4K", "ctb", Ctb, [3840, 2160], [134.4, 75.6, 130.0]).starting(&PHROZEN_SONIC_4K),
    row("Phrozen", "Phrozen Sonic Mini 8K S", "Phrozen Sonic Mini 8K S", "prz", Goo, [7536, 3240], [165.792, 71.28, 170.0]).starting(&ELEGOO_MARS_4),
    row("Prusa", "Prusa SL1", "Prusa SL1", "sl1", Sl1, [2560, 1440], [120.96, 68.04, 150.0]).starting(&PRUSA_SL1),
    row("Prusa", "Prusa SL1S SPEED", "Prusa SL1S SPEED", "sl1s", Sl1, [2560, 1620], [128.0, 81.0, 150.0]).starting(&PRUSA_SL1S_SPEED),
    row("QIDI", "QIDI I-Box Mono", "QIDI I-Box Mono", "ctb", Ctb, [3840, 2400], [192.0, 120.0, 200.0]).starting(&QIDI_I_BOX_MONO),
    row("QIDI", "QIDI S-Box", "QIDI S-Box", "ctb", Ctb, [1600, 2560], [135.36, 216.576, 200.0]).starting(&QIDI_S_BOX),
    row("QIDI", "QIDI Shadow5.5", "QIDI Shadow5.5", "ctb", Ctb, [1440, 2560], [68.04, 120.96, 150.0]).starting(&QIDI_SHADOW),
    row("QIDI", "QIDI Shadow6.0 Pro", "QIDI Shadow6.0 Pro", "ctb", Ctb, [1440, 2560], [74.52, 132.48, 150.0]).starting(&QIDI_SHADOW),
];

/// The maker of `machine`, a machine that comes with the program: "Anycubic", "Elegoo" and so
/// on. None for any other name.
pub fn maker(machine: &str) -> Option<&'static str> {
    if machine == photon_p1_max().name {
        return Some("Anycubic");
    }
    MACHINES
        .iter()
        .find(|known| known.name == machine)
        .map(|known| known.maker)
}

/// What a resin starts with on the printer that print files call `print_name`, a name that a
/// changed copy of a built-in machine keeps.
pub(crate) fn start(print_name: &str) -> &'static Start {
    if print_name == MachineValues::of(&photon_p1_max()).print_name {
        return &ANYCUBIC_HIGH;
    }
    MACHINES
        .iter()
        .find(|known| known.print_name == print_name)
        .map_or(&OTHER_PRINTER, |known| known.start)
}

/// Each ending of the print files of the built-in machines, without the point, once, in
/// alphabetical order.
pub fn file_endings() -> Vec<&'static str> {
    let endings: BTreeSet<&str> = MACHINES
        .iter()
        .map(|machine| machine.ending)
        .chain([P1_MAX_ENDING])
        .collect();
    endings.into_iter().collect()
}

/// The built-in machines, by maker, then name: those of the table, with the Photon P1 Max at its
/// place among the Anycubic ones.
pub(crate) fn profiles() -> Vec<Profile> {
    let p1_max = photon_p1_max();
    // The table's Anycubic names carry the maker before the model.
    let called = format!("Anycubic {}", p1_max.name);
    let at = MACHINES.partition_point(|machine| *machine.name < *called);
    let mut all: Vec<Profile> = MACHINES.iter().map(profile).collect();
    all.insert(at, p1_max);
    all
}

/// The profile of one machine of the table. What the table does not give starts as on a new
/// machine.
fn profile(machine: &Machine) -> Profile {
    let text = |text: &str| Value::Text(text.to_owned());
    let choice = |id: &str| Value::Choice(id.to_owned());
    let (file_type, version) = match machine.file_type {
        Pwsz => ("pwsz", None),
        Anycubic(version) => ("anycubic", Some(version)),
        Goo => ("goo", None),
        Ctb => ("ctb", None),
        Sl1 => ("sl1", None),
        Cxdlp => ("cxdlp", None),
        CxdlpV4 => ("cxdlpv4", None),
    };
    let mut values = vec![
        ("print_name", text(machine.print_name)),
        ("size", Value::Point3(machine.size_mm.into())),
        ("pixels_x", Value::Int(machine.pixels[0].into())),
        ("pixels_y", Value::Int(machine.pixels[1].into())),
        ("mirrored", Value::Bool(machine.mirrored)),
        ("layer_min", Value::mm(LAYER_MM[0])),
        ("layer_max", Value::mm(LAYER_MM[1])),
        ("file_type", choice(file_type)),
        ("file_ending", text(machine.ending)),
    ];
    if let Some(version) = version {
        values.push(("file_version", choice(&version.to_string())));
    }
    let mut profile = Profile::new(Kind::Machine, machine.name);
    for (setting, value) in values {
        let setting = ParamName::new(setting).expect("a built-in name is valid");
        profile.values.insert(setting, value);
    }
    profile
}
