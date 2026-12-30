// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! The supports as one mesh of overlapping closed shells, which the winding fill of slicing
//! unites.

use std::borrow::Cow;

use glam::Vec3;
use vulcan_geom::Mesh;
use vulcan_task::{Cancelled, TaskContext};

use crate::SUPPORT;
use crate::base::braces;
use crate::fins::{self, Fin, Wall};
use crate::placed::Placed;
use crate::profile::{Profiles, SIDES, SMALL_DIAMETER_MM, SMALL_LENGTH_MM, SupportProfile};
use crate::raft::raft;
use crate::set::{Raft, SupportSet};
use crate::tree::{Landing, SupportTree, TreeNode};

mod foot;
mod head;
mod sound;
mod tube;

pub(crate) use head::ground_normal;
pub(crate) use sound::{Fault, LEAST_AIR_MM, airy, faults, sound};

use foot::{FOOT_BITE, flare, foot, foot_tip, trunk_base_mm, trunk_bottom};
pub(crate) use foot::{foot_bevel_mm, footing_radius_mm};
use head::{apex_of, head};
use sound::bodies;
use tube::{
    RING_EPSILON_MM, Ring, Tube, along_to_level_mm, empty_tube, push, round_off, sweep,
    under_level_mm,
};

/// How many trees one worker meshes between two looks at whether the task is cancelled.
const TREES_AT_ONCE: usize = 32;

/// How many of its own diameters long a small pillar may run: a resin wire about 35 times as long
/// as it is wide starts to wave as it prints, and the peel pulls on it too.
const SLENDER: f32 = 30.0;

/// The longest run a small pillar is built thin over, mm: [`SMALL_LENGTH_MM`], held to
/// [`SLENDER`] of its diameters so a thin strut stays stiff enough to print.
pub(crate) fn longest_run_mm() -> f32 {
    SMALL_LENGTH_MM.min(SLENDER * SMALL_DIAMETER_MM)
}

/// Whether `tree` is built as a thin small pillar and not to the width of its own nodes: what it
/// can carry, and what it can stand on, go by that width.
pub(crate) fn is_small(tree: &SupportTree, profile: &SupportProfile) -> bool {
    Style::of(tree, profile).small
}

/// Which set of measurements a support is built from.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Style {
    /// The thin model-to-model strut rather than a regular support.
    small: bool,
    /// The deepest a tip may bite, mm: half the wall behind its contact, so a tip on a thin edge
    /// is not pushed out through the far side.
    bite_limit_mm: f32,
    /// The outward normal of the face a tip sits on, where it sits on one.
    face: Option<Vec3>,
}

impl Style {
    /// A support is small when it runs between two parts of the model and carries one tip; a trunk
    /// under several tips keeps its own width.
    fn of(tree: &SupportTree, profile: &SupportProfile) -> Self {
        Self {
            small: profile.size.small_pillars
                && tree.landing().on_model
                && !tree.landing().on_support
                && tree.tip_count() == 1
                && run_mm(tree) <= longest_run_mm(),
            bite_limit_mm: f32::INFINITY,
            face: None,
        }
    }

    /// How far the tip bites into the model, mm.
    fn bite_mm(self, profile: &SupportProfile) -> f32 {
        profile.size.tip_depth_mm.min(self.bite_limit_mm)
    }

    /// Width of the body, mm, given what the tree itself asked for.
    fn body_radius_mm(self, node_radius_mm: f32) -> f32 {
        if self.small {
            (SMALL_DIAMETER_MM / 2.0).min(node_radius_mm)
        } else {
            node_radius_mm
        }
    }
}

/// How far a one-tip tree runs from its contact to where it stands, along its struts,
/// millimetres.
pub(crate) fn run_mm(tree: &SupportTree) -> f32 {
    let nodes = tree.nodes();
    let struts: f32 = tree
        .struts()
        .map(|(child, parent)| nodes[child].position.distance(nodes[parent].position))
        .sum();
    struts + tree.root().position.distance(tree.landing().base)
}

/// The supports of `set` as one mesh in the set's coordinates: every tree, then every fin, then
/// the braces, then the raft. Sets [`SupportSet::tree_ends`] and [`SupportSet::fin_ends`].
/// `placed` stands beside the [walls](crate::fins::walls) of `set`, so that braces keep clear of
/// its fins.
pub fn mesh(
    set: &mut SupportSet,
    placed: &Placed<'_>,
    task: &TaskContext,
) -> Result<Mesh, Cancelled> {
    build(set, placed, true, task)
}

/// [`mesh`] with no raft under the supports, which stand as they would on it.
pub fn mesh_without_raft(
    set: &mut SupportSet,
    placed: &Placed<'_>,
    task: &TaskContext,
) -> Result<Mesh, Cancelled> {
    build(set, placed, false, task)
}

fn build(
    set: &mut SupportSet,
    placed: &Placed<'_>,
    with_raft: bool,
    task: &TaskContext,
) -> Result<Mesh, Cancelled> {
    vulcan_prof::scope!(SUPPORT, "mesh");
    let sizes: Vec<SupportProfile> = set
        .groups
        .iter()
        .map(|group| SupportProfile::of(group, &set.base))
        .collect();
    let mut mesh = Mesh::default();
    let profiles = Profiles::new(&sizes);
    let mut ends = Vec::with_capacity(set.trees.len());
    if let Some(profiles) = profiles {
        let chunks = task.map_chunks(&set.trees, TREES_AT_ONCE, |_, trees| {
            trees
                .iter()
                .map(|tree| mesh_tree(tree, profiles, placed))
                .collect::<Vec<_>>()
        })?;
        for tree in chunks.iter().flatten() {
            append(&mut mesh, tree);
            ends.push(mesh.faces.len() as u32);
        }
    }
    set.tree_ends = ends;
    let shells = task.map_chunks(&set.fins, 1, |_, fins| {
        let shells = |fin: &Fin| fins::shells(fin, &set.groups[usize::from(fin.group)], &set.base);
        fins.iter().map(shells).collect::<Vec<_>>()
    })?;
    let mut ends = Vec::with_capacity(set.fins.len());
    for fin in shells.iter().flatten() {
        append(&mut mesh, fin);
        ends.push(mesh.faces.len() as u32);
    }
    set.fin_ends = ends;
    if let Some(profiles) = profiles {
        for (from, to, radius_mm) in braces(set, placed, profiles, task)? {
            sweep(&mut mesh, &brace(from, to, radius_mm));
        }
    }
    if with_raft
        && let Some(slab) = raft(&set.trees, &strips(set), placed, profiles, &set.base, task)?
    {
        append(&mut mesh, &slab);
    }
    Ok(mesh)
}

/// The strips the fins of `set` stand on: under each wall one as wide as a foot.
fn strips(set: &SupportSet) -> Vec<Wall> {
    set.fins
        .iter()
        .flat_map(|fin| {
            let half_mm = set.groups[usize::from(fin.group)].size.foot_mm / 2.0;
            let walls = fins::footprint(fin).into_iter();
            walls.map(move |wall| Wall { half_mm, ..wall })
        })
        .collect()
}

/// One tree with its flare and foot.
fn mesh_tree(tree: &SupportTree, profiles: Profiles<'_>, placed: &Placed<'_>) -> Mesh {
    let mut mesh = Mesh::default();
    for body in bodies(tree, profiles, placed) {
        sweep(&mut mesh, &body.tube);
    }
    let profile = profiles.of(tree.group());
    stand_on(&mut mesh, &drawn(tree, profile), profile);
    // An end sunk into a model resting on the plate would pass under it: the plate stops it,
    // as it stops what prints.
    for vertex in &mut mesh.vertices {
        vertex.z = vertex.z.max(0.0);
    }
    mesh
}

/// `tree` as it is drawn: a lone tip whose pillar is shorter than its head is one tube from the
/// contact to its foot or the plate, with no joint at its neck to bulge round it.
pub(crate) fn drawn<'a>(tree: &'a SupportTree, profile: &SupportProfile) -> Cow<'a, SupportTree> {
    let landing = tree.landing();
    let [tip, root] = match tree.nodes() {
        [a, b] if a.is_leaf() => [a, b],
        [a, b] if b.is_leaf() => [b, a],
        _ => return Cow::Borrowed(tree),
    };
    let pillar_mm = root.position.z - profile.pillar_bottom_z(&landing);
    if landing.on_model || landing.on_support || pillar_mm >= tip.position.distance(root.position) {
        return Cow::Borrowed(tree);
    }
    let alone = TreeNode {
        parent: None,
        ..*tip
    };
    let mut drawn = SupportTree::new(vec![alone], 0, landing);
    drawn.set_group(tree.group());
    Cow::Owned(drawn)
}

/// Adds `other` to `mesh` as a solid of its own, renumbering its faces.
pub(crate) fn append(mesh: &mut Mesh, other: &Mesh) {
    let offset = mesh.vertices.len() as u32;
    mesh.vertices.extend_from_slice(&other.vertices);
    mesh.faces.extend(
        other
            .faces
            .iter()
            .map(|[a, b, c]| [a + offset, b + offset, c + offset]),
    );
}

/// Whatever the tree stands on: the flare, then the foot; nothing on the model, and no foot on a
/// raft, which the flare stands on instead.
fn stand_on(mesh: &mut Mesh, tree: &SupportTree, profile: &SupportProfile) {
    if tree.landing().on_model || tree.landing().in_plate {
        return;
    }
    let style = Style::of(tree, profile);
    if let Some(tube) = flare(tree, profile, style) {
        let first = mesh.vertices.len();
        sweep(mesh, &tube);
        // Each ring stays level and follows the trunk's axis, so a leaning trunk keeps its
        // fillet round it rather than beside it.
        let base = tree.landing().base;
        for vertex in &mut mesh.vertices[first..] {
            let axis = trunk_axis_at(tree, profile, vertex.z);
            vertex.x += axis.x - base.x;
            vertex.y += axis.y - base.y;
        }
    }
    if profile.raft != Raft::None {
        return;
    }
    if let Some(tube) = foot(tree, profile, style) {
        let first = mesh.vertices.len();
        sweep(mesh, &tube);
        if let Some(cut) = tree.landing().pad_cut {
            let centre = tree.landing().pad_centre();
            for vertex in &mut mesh.vertices[first..] {
                *vertex = cut.pull_in(centre, *vertex);
            }
        }
    }
}

/// One brace of `radius_mm`, as a tube between two points on two trunks.
fn brace(from: Vec3, to: Vec3, radius_mm: f32) -> Tube {
    let offset = to - from;
    let length = offset.length();
    if length < RING_EPSILON_MM {
        return empty_tube(from);
    }

    let mut rings = Vec::with_capacity(2);
    push(&mut rings, 0.0, radius_mm);
    push(&mut rings, length, radius_mm);

    Tube {
        top: from,
        direction: offset / length,
        rings,
        sides: SIDES as usize,
        apex: None,
        tail: None,
        floor_z: None,
    }
}

/// The tube of one strut, from `child` down past `parent` into the joint below it.
fn strut(
    tree: &SupportTree,
    child: usize,
    parent: usize,
    profile: &SupportProfile,
    style: Style,
) -> Tube {
    let nodes = tree.nodes();
    let (from, to) = (nodes[child].position, nodes[parent].position);
    let offset = to - from;
    let length = offset.length();
    if length < RING_EPSILON_MM {
        return empty_tube(from);
    }
    let direction = offset / length;
    let body_mm = style.body_radius_mm(nodes[child].radius_mm);

    // One width down to the joint, under which the next, no narrower, tube starts: every end
    // is inside what it meets, so one buried in it ends flat.
    let mut rings = Vec::with_capacity(8);
    head(&mut rings, &nodes[child], direction, profile, style, length);
    let tail = if buried(tree, parent, body_mm, profile, style) {
        push(&mut rings, length, body_mm);
        to
    } else {
        round_off(&mut rings, length, body_mm);
        to + direction * body_mm
    };

    Tube {
        top: from,
        direction,
        rings,
        sides: SIDES as usize,
        apex: Some(apex_of(&nodes[child], direction, profile, style)),
        tail: Some(tail),
        floor_z: None,
    }
}

/// The head of the tip `node` run whole towards `plate`, where it meets the plate, and cut off
/// level there: what a part lower than a pad stands on.
fn into_plate(node: &TreeNode, plate: Vec3, profile: &SupportProfile, style: Style) -> Tube {
    let offset = plate - node.position;
    let length = offset.length();
    if length < RING_EPSILON_MM {
        return empty_tube(node.position);
    }
    let direction = offset / length;
    let whole_mm = length.max(profile.size.head_mm);
    let mut rings = Vec::with_capacity(8);
    head(&mut rings, node, direction, profile, style, whole_mm);
    // Run on by the widest ring's rise, so whatever ring the cut lands on is all under the plate.
    let widest_mm = rings.iter().map(|ring| ring.radius_mm).fold(0.0, f32::max);
    let end_mm = length + under_level_mm(direction, widest_mm);
    let cut_mm = radius_at(&rings, end_mm);
    rings.retain(|ring| ring.along_mm < end_mm - RING_EPSILON_MM);
    push(&mut rings, end_mm, cut_mm);
    Tube {
        top: node.position,
        direction,
        rings,
        sides: SIDES as usize,
        apex: Some(apex_of(node, direction, profile, style)),
        tail: None,
        floor_z: Some(plate.z),
    }
}

/// The radius of the tube `rings` draw at `along_mm`, straight between rings.
fn radius_at(rings: &[Ring], along_mm: f32) -> f32 {
    let below = rings.iter().rposition(|ring| ring.along_mm <= along_mm);
    match below {
        None => rings.first().map_or(0.0, |ring| ring.radius_mm),
        Some(index) => match rings.get(index + 1) {
            None => rings[index].radius_mm,
            Some(next) => {
                let ring = rings[index];
                let span = next.along_mm - ring.along_mm;
                if span < RING_EPSILON_MM {
                    ring.radius_mm.max(next.radius_mm)
                } else {
                    let share = (along_mm - ring.along_mm) / span;
                    ring.radius_mm + (next.radius_mm - ring.radius_mm) * share
                }
            }
        },
    }
}

/// Whether a strut of radius `body_mm` ending at node `joint` ends inside the tube leaving it:
/// that tube starts in a dome no narrower and runs on twice the strut's width.
fn buried(
    tree: &SupportTree,
    joint: usize,
    body_mm: f32,
    profile: &SupportProfile,
    style: Style,
) -> bool {
    let nodes = tree.nodes();
    let node = &nodes[joint];
    let below = match node.parent {
        Some(parent) => node.position.distance(nodes[parent].position),
        None => node.position.distance(trunk_bottom(tree, profile)),
    };
    style.body_radius_mm(node.radius_mm) >= body_mm && below >= 4.0 * body_mm
}

/// The tube under the root: a cone from the joint's own width out to the base its height
/// and load ask for, run on down through whatever foot there is so the two overlap.
fn trunk(tree: &SupportTree, profile: &SupportProfile, style: Style) -> Tube {
    let root = tree.root();
    let landing = tree.landing();
    let top = root.position;
    let base_mm = trunk_base_mm(tree, profile, style);

    // Aimed at the foot rather than straight down: a foot dragged out from under its tip
    // leans the trunk: it is then not under its tip.
    let offset = trunk_bottom(tree, profile) - top;
    let length = offset.length();
    let direction = if length < RING_EPSILON_MM {
        -Vec3::Z
    } else {
        offset / length
    };

    let mut rings = Vec::with_capacity(8);
    if landing.in_plate {
        return if root.is_leaf() {
            into_plate(root, trunk_bottom(tree, profile), profile, style)
        } else {
            empty_tube(top)
        };
    }
    head(&mut rings, root, direction, profile, style, length);
    let floor_z = floor_z(landing, profile);
    let end = TrunkEnd {
        length,
        base_mm,
        level_mm: floor_z.map_or(length, |floor_z| along_to_level_mm(top, direction, floor_z)),
        direction,
    };
    let tail_mm = end.close(&mut rings, landing, profile, style);
    Tube {
        top,
        direction,
        rings,
        sides: SIDES as usize,
        apex: Some(apex_of(root, direction, profile, style)),
        tail: tail_mm.map(|along| top + direction * along),
        floor_z,
    }
}

/// The level a trunk on the plate is cut on, mm: into its foot or raft far enough to overlap
/// it and no further, since one run to the plate shows through the pad's bottom.
fn floor_z(landing: Landing, profile: &SupportProfile) -> Option<f32> {
    (!landing.on_model)
        .then(|| profile.pillar_bottom_z(&landing) - profile.footing_height_mm() * FOOT_BITE)
}

/// Where a trunk ends, millimetres along it: its length, its base's radius, where its axis
/// meets the level it is cut on, and which way it runs.
struct TrunkEnd {
    length: f32,
    base_mm: f32,
    level_mm: f32,
    direction: Vec3,
}

impl TrunkEnd {
    /// Ends the trunk's rings, and answers how far along its tail pole is, where it has one.
    fn close(
        &self,
        rings: &mut Vec<Ring>,
        landing: Landing,
        profile: &SupportProfile,
        style: Style,
    ) -> Option<f32> {
        let on_part = landing.on_model && !landing.on_support;
        if on_part && !style.small {
            foot_tip(rings, self.length, self.base_mm, profile);
            return None;
        }
        if on_part {
            // A flat end of its own width, sunk as deep as its upper end is.
            push(rings, self.length + profile.size.tip_depth_mm, self.base_mm);
            return None;
        }
        push(rings, self.length, self.base_mm);
        // A trunk run into another support ends plain, inside the trunk it joins.
        let end_mm = if landing.on_support {
            self.length
        } else {
            self.level_end_mm()
        };
        push(rings, end_mm, self.base_mm);
        None
    }

    /// How far along a trunk on a foot ends: where all of its last ring is under the level it
    /// is cut on, so a leaning one meets it all round.
    fn level_end_mm(&self) -> f32 {
        self.level_mm + under_level_mm(self.direction, self.base_mm)
    }
}

/// Radius of `tree`'s trunk at height `z_mm` as it is meshed, millimetres: its joint's
/// width at the root, its base's at the bottom, and straight between.
pub(crate) fn trunk_radius_at_mm(tree: &SupportTree, profile: &SupportProfile, z_mm: f32) -> f32 {
    let style = Style::of(tree, profile);
    let (top, bottom) = (tree.root().position.z, trunk_bottom(tree, profile).z);
    let upper = style.body_radius_mm(tree.root().radius_mm);
    let lower = trunk_base_mm(tree, profile, style);
    let along = ((top - z_mm) / (top - bottom).max(RING_EPSILON_MM)).clamp(0.0, 1.0);
    upper + (lower - upper) * along
}

/// Where the axis of `tree`'s trunk is at height `z_mm`: under the root for a trunk that
/// stands straight, and along the lean of one whose foot or root a hand has carried.
pub(crate) fn trunk_axis_at(tree: &SupportTree, profile: &SupportProfile, z_mm: f32) -> Vec3 {
    let (top, bottom) = (tree.root().position, trunk_bottom(tree, profile));
    let along = ((top.z - z_mm) / (top.z - bottom.z).max(RING_EPSILON_MM)).clamp(0.0, 1.0);
    top.lerp(bottom, along)
}

#[cfg(test)]
mod tests;
