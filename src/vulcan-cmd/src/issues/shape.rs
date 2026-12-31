// SPDX-License-Identifier: AGPL-3.0-only
//! The shape of one issue: the outer faces of the cells that its finding reaches into.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DAffine3, DVec2, DVec3};
use vulcan_geom::Mesh;
use vulcan_resin::checks::{CellRun, Extent};

/// Where one finding of a check is, as a mesh and as cells.
#[derive(Debug, Clone, PartialEq)]
pub struct IssueShape {
    /// The outer faces of the cells, in the model's imported coordinates.
    pub mesh: Arc<Mesh>,
    /// Takes the mesh to where the model now stands, in world millimetres.
    pub to_world: DAffine3,
    extent: Arc<Extent>,
    /// The size of a pixel of the screen the cells were found on, mm along x and y.
    pixel_mm: [f64; 2],
    /// Takes the cells' own coordinates, as [`mesh_of`] reads them, to imported ones.
    to_imported: DAffine3,
}

impl IssueShape {
    /// The shape of `extent`, found in layers of `layer_mm` millimetres on pixels of `pixel_mm`
    /// millimetres, for a model that stands as it was checked.
    pub(crate) fn new(
        extent: Extent,
        pixel_mm: [f64; 2],
        layer_mm: f64,
        to_imported: DAffine3,
    ) -> IssueShape {
        IssueShape {
            mesh: Arc::new(mesh_of(&extent, pixel_mm, layer_mm, to_imported)),
            to_world: DAffine3::IDENTITY,
            extent: Arc::new(extent),
            pixel_mm,
            to_imported,
        }
    }

    /// Whether the place `at_mm` on the plate, mm, is in a cell of `layer`.
    pub(crate) fn holds(&self, layer: u32, at_mm: DVec2) -> bool {
        // The model has only moved level since its check, so the height does not matter.
        let back = (self.to_world * self.to_imported).inverse();
        let cell = back.transform_point3(at_mm.extend(0.0));
        let [x, row] = [cell.x / self.pixel_mm[0], -cell.y / self.pixel_mm[1]];
        x >= 0.0 && row >= 0.0 && self.extent.holds(layer, x as u32, row as u32)
    }
}

/// The corners of each face of a cell, seen from outside against the clock, as steps along x, y
/// and z from its lowest corner, after the step to the cell beyond that face. Rows run down, so
/// the next row lies towards negative y.
const FACES: [([i64; 3], [[i64; 3]; 4]); 6] = [
    ([-1, 0, 0], [[0, 0, 0], [0, 0, 1], [0, 1, 1], [0, 1, 0]]),
    ([1, 0, 0], [[1, 0, 0], [1, 1, 0], [1, 1, 1], [1, 0, 1]]),
    ([0, -1, 0], [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]]),
    ([0, 1, 0], [[0, 1, 0], [0, 1, 1], [1, 1, 1], [1, 1, 0]]),
    ([0, 0, -1], [[0, 0, 0], [0, 1, 0], [1, 1, 0], [1, 0, 0]]),
    ([0, 0, 1], [[0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]]),
];

/// The outer faces of the cells of `extent` as one closed mesh. The cells are laid out from the
/// top left corner of the screen: x to the right, y up and so negative, z from the lowest layer,
/// all millimetres, with pixels of `pixel_mm` millimetres and layers of `layer_mm`. The mesh is
/// put through `to_imported`.
pub(crate) fn mesh_of(
    extent: &Extent,
    pixel_mm: [f64; 2],
    layer_mm: f64,
    to_imported: DAffine3,
) -> Mesh {
    let cells = extent.cells;
    let size = DVec3::new(
        f64::from(cells.px[0]) * pixel_mm[0],
        f64::from(cells.px[1]) * pixel_mm[1],
        f64::from(cells.layers) * layer_mm,
    );
    let runs = &extent.runs;
    let taken = |x: i64, row: i64, step: i64| {
        let past = runs.partition_point(|run| {
            (i64::from(run.step), i64::from(run.row), i64::from(run.x0)) <= (step, row, x)
        });
        runs[..past].last().is_some_and(|run: &CellRun| {
            (i64::from(run.step), i64::from(run.row)) == (step, row) && x < i64::from(run.x1)
        })
    };
    // Looked up only: the corners are numbered in the order of the runs.
    let mut numbers = HashMap::new();
    let mut vertices = Vec::new();
    let mut faces = Vec::new();
    for run in runs {
        let (row, step) = (i64::from(run.row), i64::from(run.step));
        for x in i64::from(run.x0)..i64::from(run.x1) {
            // The lowest corner of the cell, counted in cells.
            let low = [x, -row - 1, step];
            for (beyond, corners) in FACES {
                if taken(x + beyond[0], row - beyond[1], step + beyond[2]) {
                    continue;
                }
                let [a, b, c, d] = corners.map(|corner| {
                    let at: [i64; 3] = std::array::from_fn(|axis| low[axis] + corner[axis]);
                    *numbers.entry(at).or_insert_with(|| {
                        let point = DVec3::from_array(at.map(|index| index as f64)) * size;
                        vertices.push(to_imported.transform_point3(point).as_vec3());
                        vertices.len() as u32 - 1
                    })
                });
                faces.extend([[a, b, c], [a, c, d]]);
            }
        }
    }
    Mesh::new(vertices, faces)
}
