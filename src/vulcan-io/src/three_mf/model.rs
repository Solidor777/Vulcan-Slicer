// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! One model part of a 3MF package, kept to what the walk into models reads.

use std::collections::HashMap;

use glam::{DAffine3, DVec3};

use crate::NotRead;

/// The objects, build and colour groups of one model part.
pub(super) struct Model {
    /// Millimetres per unit of the part's coordinates.
    pub mm_per_unit: f64,
    pub objects: HashMap<u32, Object>,
    pub build: Vec<Placed>,
    /// The colour of each entry of the base material and colour groups.
    pub colours: HashMap<u32, Colours>,
    /// What the part holds and is not read.
    pub not_read: Vec<NotRead>,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            mm_per_unit: 1.0,
            objects: HashMap::new(),
            build: Vec::new(),
            colours: HashMap::new(),
            not_read: Vec::new(),
        }
    }
}

/// A property group that gives colours, each entry `None` when it has no readable colour.
pub(super) enum Colours {
    /// `basematerials`, a colour for each material.
    Materials(Vec<Option<[u8; 3]>>),
    /// `colorgroup`, colours for corners of triangles.
    Corners(Vec<Option<[u8; 3]>>),
}

impl Colours {
    pub(super) fn at(&self, index: u32) -> Option<[u8; 3]> {
        let (Colours::Materials(all) | Colours::Corners(all)) = self;
        all.get(index as usize).copied().flatten()
    }

    pub(super) fn push(&mut self, colour: Option<[u8; 3]>) {
        let (Colours::Materials(all) | Colours::Corners(all)) = self;
        all.push(colour);
    }
}

/// An object resource and the property its triangles default to.
#[derive(Default)]
pub(super) struct Object {
    pub name: String,
    /// Whether the object's type says it is a support.
    pub support: bool,
    pub pid: Option<u32>,
    pub pindex: Option<u32>,
    pub shape: Shape,
}

/// What an object is made of.
#[derive(Default)]
pub(super) enum Shape {
    #[default]
    Empty,
    Mesh(MeshPart),
    Components(Vec<Placed>),
    /// A kind the walk refuses rather than drops.
    Unsupported(&'static str),
}

#[derive(Default)]
pub(super) struct MeshPart {
    pub vertices: Vec<DVec3>,
    pub triangles: Vec<Triangle>,
}

pub(super) struct Triangle {
    pub vertices: [u32; 3],
    pub pid: Option<u32>,
    /// `p1`, `p2` and `p3`: indices into the property group, each optional.
    pub properties: [Option<u32>; 3],
}

/// A build item or a component: the object it places, where, and the part holding it.
pub(super) struct Placed {
    pub objectid: u32,
    pub transform: DAffine3,
    /// The production extension's `p:path`, the part name of another model part.
    pub path: Option<String>,
}
