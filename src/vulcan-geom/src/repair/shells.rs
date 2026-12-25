// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Dropping loose scraps: open shells too small to be part of a model.

use vulcan_task::{Cancelled, TaskContext};

use super::cross;
use super::topology::{Components, edge_groups, edge_uses};
use crate::Mesh;

/// The area under which a shell that encloses nothing is a scrap, mm².
const SMALLEST_SHELL_MM2: f32 = 1.0;

/// Drops every shell, the faces joined across shared edges, that has an edge used an odd number
/// of times and whose area is under [`SMALLEST_SHELL_MM2`], and returns how many went. A closed
/// shell stays however small: it may be a real pin.
pub(super) fn drop_small_shells(mesh: &mut Mesh, task: &TaskContext) -> Result<usize, Cancelled> {
    let uses = edge_uses(mesh, task)?;
    let joins = edge_groups(&uses)
        .flat_map(|group| group[1..].iter().map(|other| [group[0].face, other.face]));
    let (labels, count) = Components::joined(mesh.faces.len(), joins, task)?.labels();

    let mut closed = vec![true; count];
    for group in edge_groups(&uses).filter(|group| group.len() % 2 == 1) {
        for one in group {
            closed[labels[one.face as usize] as usize] = false;
        }
    }
    let mut area = vec![0.0_f32; count];
    for (face, &label) in labels.iter().enumerate() {
        area[label as usize] += cross(mesh.corners(face)).length() / 2.0;
    }
    let scrap: Vec<bool> = (0..count)
        .map(|shell| !closed[shell] && area[shell] < SMALLEST_SHELL_MM2)
        .collect();

    let mut at = 0;
    mesh.faces.retain(|_| {
        let keep = !scrap[labels[at] as usize];
        at += 1;
        keep
    });
    Ok(scrap.iter().filter(|scrap| **scrap).count())
}
