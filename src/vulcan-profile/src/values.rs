// SPDX-License-Identifier: AGPL-3.0-only
//! A machine profile's values as plain numbers.

use glam::DVec3;
use vulcan_graph::Value;

use crate::Profile;

/// The ending of a file's name as `typed` names it: without spaces round it and points in front,
/// in lower case. Empty when it names none.
pub(crate) fn file_ending(typed: &str) -> String {
    let bare = typed.trim().trim_start_matches('.');
    bare.trim().to_lowercase()
}

/// The values of a machine profile.
#[derive(Debug, Clone, PartialEq)]
pub struct MachineValues {
    /// The profile's name.
    pub name: String,
    /// The machine's name as its print files write it.
    pub print_name: String,
    /// The width, depth and height that can be printed, in millimetres.
    pub size_mm: DVec3,
    /// The screen's pixels across and deep.
    pub pixels: [u32; 2],
    /// Whether a layer is flipped left to right for the screen.
    pub mirrored: bool,
    /// The smallest and largest layer height, in millimetres.
    pub layer_mm: [f64; 2],
    /// The format of the print files: `pwsz`, `anycubic`, `goo`, `ctb` or `sl1`.
    pub file_type: String,
    /// The ending of the print files, lower case, without the point; empty when not filled in.
    pub file_ending: String,
    /// The version of the file, which only the file type `anycubic` has.
    pub file_version: u32,
    /// How parts of a layer get different times: `automatic`, `one`, `again`, `second` or `grey`.
    pub times_in_layer: String,
}

impl MachineValues {
    /// The values of `profile`, a machine profile.
    ///
    /// # Panics
    ///
    /// When `profile` lacks a machine setting or holds one of another type.
    pub fn of(profile: &Profile) -> MachineValues {
        let value = |name| {
            profile
                .value(name)
                .expect("a machine profile holds every machine setting")
        };
        let text = |name| match value(name) {
            Value::Text(text) | Value::Choice(text) => text.clone(),
            _ => panic!("{name} is a text"),
        };
        let whole = |name| match value(name) {
            Value::Int(int) => u32::try_from(*int).expect("the limits keep it in range"),
            _ => panic!("{name} is a whole number"),
        };
        let number = |name| match value(name) {
            Value::Number { value, .. } => *value,
            _ => panic!("{name} is a number"),
        };
        MachineValues {
            name: profile.name.clone(),
            print_name: text("print_name"),
            size_mm: match value("size") {
                Value::Point3(size) => *size,
                _ => panic!("size is a point"),
            },
            pixels: [whole("pixels_x"), whole("pixels_y")],
            mirrored: matches!(value("mirrored"), Value::Bool(true)),
            layer_mm: [number("layer_min"), number("layer_max")],
            file_type: text("file_type"),
            file_ending: file_ending(&text("file_ending")),
            file_version: text("file_version")
                .parse()
                .expect("every choice of a version is a number"),
            times_in_layer: text("times_in_layer"),
        }
    }

    /// The width and depth of one pixel, in millimetres.
    pub fn pixel_mm(&self) -> [f64; 2] {
        [
            self.size_mm.x / f64::from(self.pixels[0]),
            self.size_mm.y / f64::from(self.pixels[1]),
        ]
    }
}
