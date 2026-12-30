// SPDX-License-Identifier: AGPL-3.0-only
//! The sizes supports are built to.

use serde::{Deserialize, Serialize};

/// A named set of sizes of a support.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SupportType {
    /// The name the type is looked up by.
    pub name: String,
    /// Diameter of the tip where it touches the model, mm.
    pub tip_mm: f32,
    /// How far the tip reaches into the model, mm.
    pub tip_depth_mm: f32,
    /// Length of the head between the tip and the trunk, mm.
    pub head_mm: f32,
    /// Diameter of the trunk, mm.
    pub trunk_mm: f32,
    /// Diameter of the foot on the plate, mm.
    pub foot_mm: f32,
    /// Height of the foot, mm.
    pub foot_height_mm: f32,
    /// Diameter the trunk of a tree grows to at most, mm.
    pub widest_trunk_mm: f32,
    /// The most tips one trunk carries.
    pub most_tips: u32,
    /// The distance a support keeps from the model, mm.
    pub distance_mm: f32,
    /// The furthest a strut leans from the vertical, degrees.
    pub steepest_lean_deg: f32,
    /// Whether thin pillars stand where only the model lies below.
    pub small_pillars: bool,
    /// Whether a fin holds the model by tines, or its edge joins the model itself.
    pub tines: bool,
    /// How far the edge of a fin with tines stays under the model, mm.
    pub gap_mm: f32,
    /// How far apart the tines of a fin are at most, mm.
    pub tine_distance_mm: f32,
}

/// How a support gets from its tip down.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    /// A straight trunk under each tip.
    Vertical,
    /// A trunk that leans to reach the plate.
    Angled,
    /// Trunks that join on the way down.
    Tree,
    /// Upright walls that hold the model along lines.
    Fin,
}

/// What a tree is built to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    /// The sizes.
    pub size: SupportType,
    /// The way the supports go down.
    pub shape: Shape,
    /// How far an angled trunk leans from the vertical, degrees.
    pub lean_deg: f32,
    /// How far apart the tips are put, mm.
    pub spacing_mm: f32,
}
