// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) Encrust contributors
//! Making all triangles of a shell wind the same way, and the shells face outwards.

use std::cmp::Reverse;

use vulcan_task::{Cancelled, TaskContext};

mod nesting;

use super::topology::{Components, EdgeUse, agree, edge_groups, edge_uses};
use crate::Mesh;

/// The shells of a mesh, the faces joined across shared edges, and which way each faces.
#[derive(Debug, Clone, PartialEq)]
pub struct Shells {
    /// For each face, the number of its shell, counted in the order of the shells' first faces.
    pub of_face: Vec<u32>,
    /// For each shell, whether no edge of it is used an odd number of times.
    pub closed: Vec<bool>,
    /// For each shell, six times its signed volume in mm³: negative for a closed shell that faces
    /// inwards.
    pub six_volume: Vec<f32>,
}

impl Shells {
    /// The shells of `mesh`, whose corners must be joined.
    pub fn of(mesh: &Mesh, task: &TaskContext) -> Result<Shells, Cancelled> {
        let uses = edge_uses(mesh, task)?;
        let (links, open) = links(mesh.faces.len(), &uses, task)?;
        let joins = links.iter().map(|link| link.faces);
        let (of_face, shells) = Components::joined(mesh.faces.len(), joins, task)?.labels();
        Ok(Shells {
            closed: closed_shells(&of_face, shells, &open),
            six_volume: six_volumes(mesh, &of_face, shells),
            of_face,
        })
    }

    /// For each shell, the smallest closed shell wholly around it, or `None`; an open shell
    /// neither holds nor is held. `mesh` is the mesh the shells are of.
    pub fn holders(&self, mesh: &Mesh, task: &TaskContext) -> Result<Vec<Option<u32>>, Cancelled> {
        nesting::holders(mesh, &self.of_face, &self.closed, &self.six_volume, task)
    }
}

/// Makes every face wind the same way and turns closed shells outwards, a cavity's inwards, and
/// returns how many shells were turned inside out as a whole. The corners of the mesh must be
/// joined. The winding spreads from face to face across shared edges, which needs no rays and
/// works on a shell that is still open; a shell's volume then tells which way it faces, and ray
/// crossing parity [O'Rourke, "Computational Geometry in C", 1998, section 7.5] which shells lie
/// inside which.
pub fn orient_outward(mesh: &mut Mesh, task: &TaskContext) -> Result<usize, Cancelled> {
    if mesh.faces.is_empty() {
        return Ok(0);
    }

    let uses = edge_uses(mesh, task)?;
    let (links, touches_open_edge) = links(mesh.faces.len(), &uses, task)?;
    let flip = settle(mesh.faces.len(), &links, task)?;
    let joins = links.iter().map(|link| link.faces);
    let (shell, shells) = Components::joined(mesh.faces.len(), joins, task)?.labels();
    let turned = |face: &mut [u32; 3], wanted: bool| {
        if wanted {
            face.swap(1, 2);
        }
    };
    for (face, wanted) in mesh.faces.iter_mut().zip(&flip) {
        turned(face, *wanted);
    }
    let invert = shells_to_invert(mesh, &shell, shells, &touches_open_edge, task)?.invert;
    for (face, shell) in mesh.faces.iter_mut().zip(&shell) {
        turned(face, invert[*shell as usize]);
    }
    Ok(invert.iter().filter(|wanted| **wanted).count())
}

/// For a mesh without open edges, whose edge uses are `uses`: how many shells [`orient_outward`]
/// would turn inside out as a whole, and how many cavities it would leave facing inwards. Such a
/// mesh already winds each shell one way.
pub(super) fn facing(
    mesh: &Mesh,
    uses: &[EdgeUse],
    task: &TaskContext,
) -> Result<(usize, usize), Cancelled> {
    let (links, open) = links(mesh.faces.len(), uses, task)?;
    let joins = links.iter().map(|link| link.faces);
    let (shell, shells) = Components::joined(mesh.faces.len(), joins, task)?.labels();
    let turning = shells_to_invert(mesh, &shell, shells, &open, task)?;
    let inward = turning.invert.iter().filter(|wanted| **wanted).count();
    Ok((inward, turning.cavities))
}

/// The links between faces across shared edges, and for each face whether it has an edge an odd
/// number of faces use, which leaves its shell open. An edge two faces use links them. An edge
/// more faces use, four where two bodies touch, is split between the faces that belong together:
/// two faces of it that are joined across other edges are linked to each other. A face left over,
/// as where a surface runs twice over one triangle, is linked to one walking the edge the other
/// way, so that it stays part of a closed shell.
fn links(
    faces: usize,
    uses: &[EdgeUse],
    task: &TaskContext,
) -> Result<(Vec<Link>, Vec<bool>), Cancelled> {
    let mut links = Vec::new();
    let mut shared = Vec::new();
    let mut open = vec![false; faces];
    for group in edge_groups(uses) {
        if let [first, second] = group {
            links.push(Link::between(first, second));
            continue;
        }
        if group.len() % 2 == 1 {
            for edge_use in group {
                open[edge_use.face as usize] = true;
            }
        } else {
            shared.push(group);
        }
    }

    let joins = links.iter().map(|link| link.faces);
    let (body, _) = Components::joined(faces, joins, task)?.labels();
    for group in shared {
        task.check()?;
        let mut by_body: Vec<&EdgeUse> = group.iter().collect();
        by_body.sort_by_key(|one| body[one.face as usize]);
        let same_body = |a: &&EdgeUse, b: &&EdgeUse| body[a.face as usize] == body[b.face as usize];
        let mut left = Vec::new();
        for run in by_body.chunk_by(same_body) {
            match run {
                [first, second] if agree(first, second) => {
                    links.push(Link::between(first, second));
                }
                _ => left.extend_from_slice(run),
            }
        }
        let (forward, backward): (Vec<&EdgeUse>, Vec<&EdgeUse>) =
            left.into_iter().partition(|one| one.forward);
        let pairs = forward.len().min(backward.len());
        for (first, second) in forward.iter().zip(&backward) {
            links.push(Link::between(first, second));
        }
        // What is left walks the edge one way, so two of a body there are wound against each
        // other.
        for rest in [&forward[pairs..], &backward[pairs..]] {
            for run in rest.chunk_by(same_body) {
                if let [first, second] = run {
                    links.push(Link::between(first, second));
                }
            }
        }
    }
    Ok((links, open))
}

/// Two faces that continue each other across an edge, and whether they walk it in opposite
/// directions as they stand.
struct Link {
    faces: [u32; 2],
    agreed: bool,
}

impl Link {
    fn between(first: &EdgeUse, second: &EdgeUse) -> Link {
        Link {
            faces: [first.face, second.face],
            agreed: agree(first, second),
        }
    }
}

/// Agreeing faces form patches turned whole; bigger seams win; the file's winding stands unless
/// beaten.
fn settle(faces: usize, links: &[Link], task: &TaskContext) -> Result<Vec<bool>, Cancelled> {
    let agreed = links
        .iter()
        .filter(|link| link.agreed)
        .map(|link| link.faces);
    let (patch, count) = Components::joined(faces, agreed, task)?.labels();
    let seams = seams(&patch, links);

    let mut parity = Parity::new(count);
    for seam in &seams {
        parity.join(seam.patches[0], seam.patches[1]);
    }
    let turned = smaller_half(&patch, &mut parity);

    let found: usize = seams.iter().map(|seam| seam.edges).sum();
    let left: usize = seams
        .iter()
        .filter(|seam| turned[seam.patches[0] as usize] == turned[seam.patches[1] as usize])
        .map(|seam| seam.edges)
        .sum();
    if left >= found {
        return Ok(vec![false; faces]);
    }
    Ok(patch.iter().map(|p| turned[*p as usize]).collect())
}

/// Two patches meeting at edges both walk the same way: turning exactly one of them
/// mends all of those edges at once.
struct Seam {
    patches: [u32; 2],
    edges: usize,
}

/// Every seam between two patches, the one with the most edges first.
fn seams(patch: &[u32], links: &[Link]) -> Vec<Seam> {
    let mut pairs: Vec<[u32; 2]> = links
        .iter()
        .filter(|link| !link.agreed)
        .map(|link| link.faces.map(|face| patch[face as usize]))
        .filter(|[a, b]| a != b)
        .map(|[a, b]| [a.min(b), a.max(b)])
        .collect();
    pairs.sort_unstable();
    let mut seams: Vec<Seam> = pairs
        .chunk_by(|a, b| a == b)
        .map(|run| Seam {
            patches: run[0],
            edges: run.len(),
        })
        .collect();
    seams.sort_by_key(|seam| (Reverse(seam.edges), seam.patches));
    seams
}

/// Whether each patch is turned. Within a group of patches the seams tie together only
/// the two opposite assignments matter, so the one turning fewer faces wins: the repair
/// is minimal, and the outward test afterwards decides which way the shell faces.
fn smaller_half(patch: &[u32], parity: &mut Parity) -> Vec<bool> {
    let count = parity.parent.len();
    let resolved: Vec<(u32, bool)> = (0..count as u32).map(|p| parity.find(p)).collect();
    let mut faces = vec![(0usize, 0usize); count];
    for p in patch {
        let (root, turned) = resolved[*p as usize];
        let tally = &mut faces[root as usize];
        tally.0 += usize::from(turned);
        tally.1 += 1;
    }
    resolved
        .iter()
        .map(|&(root, turned)| {
            let (flipped, total) = faces[root as usize];
            turned != (flipped * 2 > total)
        })
        .collect()
}

/// Union-find that also keeps whether each element is turned relative to its root.
struct Parity {
    parent: Vec<u32>,
    turned: Vec<bool>,
}

impl Parity {
    fn new(len: usize) -> Self {
        Self {
            parent: (0..len as u32).collect(),
            turned: vec![false; len],
        }
    }

    fn find(&mut self, node: u32) -> (u32, bool) {
        let (mut root, mut turned) = (node, false);
        while self.parent[root as usize] != root {
            turned ^= self.turned[root as usize];
            root = self.parent[root as usize];
        }
        let (mut at, mut below) = (node, turned);
        while self.parent[at as usize] != at {
            let next = self.parent[at as usize];
            let own = self.turned[at as usize];
            self.parent[at as usize] = root;
            self.turned[at as usize] = below;
            below ^= own;
            at = next;
        }
        (root, turned)
    }

    /// Ties `a` and `b` to opposite turnings, unless they are tied already.
    fn join(&mut self, a: u32, b: u32) {
        let (root_a, turned_a) = self.find(a);
        let (root_b, turned_b) = self.find(b);
        if root_a != root_b {
            self.parent[root_b as usize] = root_a;
            self.turned[root_b as usize] = !(turned_a ^ turned_b);
        }
    }
}

/// Which shells face the wrong way, and how many face inwards as they should.
struct Turning {
    invert: Vec<bool>,
    /// The closed shells inside another that face inwards and stay so.
    cavities: usize,
}

/// Closed shells to turn inside out: one with nothing around it when it is wound inwards,
/// one inside another whenever that one is turned, so a cavity stays a cavity.
fn shells_to_invert(
    mesh: &Mesh,
    shell: &[u32],
    shells: usize,
    touches_open_edge: &[bool],
    task: &TaskContext,
) -> Result<Turning, Cancelled> {
    let volume = six_volumes(mesh, shell, shells);

    let closed = closed_shells(shell, shells, touches_open_edge);
    // With every closed shell wound outwards, nesting turns none of them.
    if !(0..shells).any(|s| closed[s] && volume[s] < 0.0) {
        return Ok(Turning {
            invert: vec![false; shells],
            cavities: 0,
        });
    }
    let holder = nesting::holders(mesh, shell, &closed, &volume, task)?;
    // A holder encloses more than what it holds, so it is decided first.
    let mut order: Vec<usize> = (0..shells).filter(|&s| closed[s]).collect();
    order.sort_by(|a, b| volume[*b].abs().total_cmp(&volume[*a].abs()));
    let mut invert = vec![false; shells];
    let mut cavities = 0;
    for s in order {
        invert[s] = match holder[s] {
            Some(around) => invert[around as usize],
            None => volume[s] < 0.0,
        };
        cavities += usize::from(holder[s].is_some() && volume[s] < 0.0 && !invert[s]);
    }
    Ok(Turning { invert, cavities })
}

/// For each shell, whether none of its faces is marked in `touches_open_edge`.
fn closed_shells(shell: &[u32], shells: usize, touches_open_edge: &[bool]) -> Vec<bool> {
    let mut closed = vec![true; shells];
    for (face, is_open) in touches_open_edge.iter().enumerate() {
        if *is_open {
            closed[shell[face] as usize] = false;
        }
    }
    closed
}

/// Six times each shell's signed volume, by the divergence theorem. In f64 about a corner of the
/// shell: f32 terms far from the origin cancel to noise, which outweighs a small shell's volume
/// and reads it as inside out.
fn six_volumes(mesh: &Mesh, shell: &[u32], shells: usize) -> Vec<f32> {
    let mut origin = vec![None; shells];
    let mut sum = vec![0.0_f64; shells];
    for (index, &s) in shell.iter().enumerate() {
        let corners = mesh.corners(index).map(|corner| corner.as_dvec3());
        let from = *origin[s as usize].get_or_insert(corners[0]);
        let [a, b, c] = corners.map(|corner| corner - from);
        sum[s as usize] += a.dot(b.cross(c));
    }
    sum.into_iter().map(|sum| sum as f32).collect()
}
