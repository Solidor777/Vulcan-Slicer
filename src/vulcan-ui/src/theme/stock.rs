// SPDX-License-Identifier: AGPL-3.0-only
//! The colours of the two stock themes.

use egui::Color32;

use super::roles::{Base, Role};

/// The colour of `role` in the stock theme `base`.
pub(crate) fn stock(base: Base, role: Role) -> Color32 {
    // The dark colour and the light colour, each as red, green and blue.
    let [dark, light]: [[u8; 3]; 2] = match role {
        Role::Panel => [[27, 27, 27], [248, 248, 248]],
        Role::Field => [[10, 10, 10], [255, 255, 255]],
        Role::Button => [[60, 60, 60], [225, 225, 225]],
        Role::Chosen => [[0, 92, 128], [144, 209, 255]],
        Role::Text => [[215, 215, 215], [40, 40, 40]],
        Role::WeakText => [[160, 160, 160], [90, 90, 90]],
        Role::Focus => [[110, 170, 255], [0, 90, 200]],
        Role::Warning => [[255, 160, 40], [150, 80, 0]],
        Role::Error => [[255, 110, 110], [190, 20, 20]],
        Role::StepBar => [[30, 80, 160], [30, 80, 160]],
        Role::Canvas => [[35, 35, 35], [238, 238, 238]],
        Role::Node => [[74, 78, 86], [205, 209, 216]],
        Role::NodeText => [[240, 240, 240], [30, 30, 30]],
        Role::On => [[150, 220, 40], [50, 105, 0]],
        Role::Shown => [[100, 180, 255], [0, 85, 190]],
        Role::Template => [[205, 165, 255], [115, 50, 185]],
        Role::Allowed => [[110, 200, 80], [30, 120, 30]],
        Role::Port => [[160, 160, 160], [100, 100, 100]],
        Role::Background => [[41, 43, 48], [222, 226, 232]],
        Role::Grid => [[140, 140, 140], [110, 114, 120]],
        Role::Model => [[158, 168, 184], [150, 160, 176]],
        Role::Selected => [[242, 166, 51], [195, 100, 0]],
        Role::Support => [[87, 150, 200], [45, 105, 155]],
        Role::CutFace => [[204, 204, 153], [190, 185, 120]],
        Role::Handle => [[255, 217, 51], [150, 100, 0]],
        Role::AxisX => [[240, 85, 85], [200, 40, 40]],
        Role::AxisY => [[89, 204, 77], [20, 125, 30]],
        Role::AxisZ => [[95, 145, 255], [40, 85, 215]],
        Role::Measure => [[255, 90, 210], [185, 0, 140]],
        Role::Island => [[255, 230, 0], [120, 110, 0]],
        Role::Overhang => [[255, 105, 180], [200, 30, 120]],
        Role::Trap => [[200, 110, 70], [130, 60, 20]],
        Role::Cup => [[90, 190, 255], [0, 105, 180]],
        Role::Outside => [[255, 95, 95], [200, 30, 30]],
        Role::Empty => [[170, 170, 170], [95, 95, 95]],
        Role::New => [[90, 220, 110], [0, 125, 50]],
        Role::ChosenMark => [[255, 255, 255], [20, 20, 20]],
        Role::Lost => [[255, 90, 60], [190, 45, 10]],
        Role::Paint => [[190, 120, 255], [125, 50, 200]],
        Role::Erase => [[255, 120, 120], [180, 40, 60]],
        Role::Face => [[0, 200, 200], [0, 115, 135]],
        Role::Stable => [[90, 220, 110], [0, 125, 50]],
        Role::Unstable => [[255, 95, 95], [200, 30, 30]],
        Role::Failed => [[255, 95, 95], [200, 30, 30]],
        Role::PeelLow => [[85, 130, 255], [35, 90, 225]],
        Role::PeelMiddle => [[25, 220, 70], [0, 130, 50]],
        Role::PeelHigh => [[255, 190, 0], [165, 105, 0]],
        Role::PeelTop => [[255, 85, 50], [205, 35, 0]],
        Role::PeelGrowth => [[255, 80, 160], [200, 0, 90]],
        Role::Mild => [[255, 220, 0], [140, 110, 0]],
        Role::Steep => [[255, 80, 50], [205, 35, 0]],
        Role::Bottom => [[90, 140, 255], [40, 90, 215]],
        Role::Transition => [[150, 200, 255], [20, 115, 175]],
        Role::Contact => [[60, 220, 120], [0, 125, 50]],
        Role::LowUnderside => [[245, 90, 60], [190, 35, 20]],
        Role::Below => [[95, 150, 255], [35, 90, 225]],
        Role::Above => [[255, 150, 50], [180, 80, 0]],
        Role::Shared => [[60, 200, 90], [0, 130, 50]],
        Role::Removed => [[240, 85, 85], [200, 30, 30]],
        Role::Added => [[60, 200, 90], [0, 130, 50]],
        Role::Longer => [[180, 100, 255], [140, 40, 210]],
    };
    let [red, green, blue] = match base {
        Base::Dark => dark,
        Base::Light => light,
    };
    Color32::from_rgb(red, green, blue)
}
