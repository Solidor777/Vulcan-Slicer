// SPDX-License-Identifier: AGPL-3.0-only
//! The machine that comes with the program.

use vulcan_graph::Value;

use crate::{Kind, Profile};

/// The name of the built-in machine.
pub(crate) const NAME: &str = "Photon P1 Max";

/// The built-in machine, the Anycubic Photon P1 Max. Its values are the starting values of a machine, apart from the
/// maker.
///
/// Sources:
/// - 11520 x 8640 pixels and the mirrored image: the machine list of UVtools and the PrusaSlicer
///   printer definition that UVtools ships.
/// - 285.5 x 214 x 300 mm: the size Anycubic states.
/// - Layers of 0.02 to 0.15 mm: Anycubic's support wiki.
/// - 16 grey levels and `.pp1m`: the files Anycubic's slicer writes for this machine.
pub fn photon_p1_max() -> Profile {
    let mut machine = Profile::new(Kind::Machine, NAME);
    for (name, value) in &mut machine.values {
        if name.as_str() == "maker" {
            *value = Value::Text("Anycubic".to_owned());
        }
    }
    machine
}
