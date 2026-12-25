// SPDX-License-Identifier: AGPL-3.0-only
//! Reading the supports of a model, and the spot a ray meets on it, for a caller outside the
//! window. Both are worked out on a worker.

use glam::{DAffine3, DVec3};
use vulcan_geom::{Mesh, Spot};
use vulcan_graph::{BodyRole, ObjectId, Supports};
use vulcan_support::{EditResult, Maker, RuleResult, Shape, SupportType};
use vulcan_task::{Queue, Task};

use crate::engine::Engine;
use crate::slice::mesh_of;

#[cfg(test)]
mod tests;

/// The supports of a model after one of its steps.
#[derive(Debug, Clone, PartialEq)]
pub struct SupportsInfo {
    /// How many supports there are, one to a tip.
    pub supports: usize,
    /// How many trees carry them.
    pub trees: usize,
    /// The volume of their mesh, millilitres.
    pub millilitres: f64,
    /// The support types that come with the supports.
    pub types: Vec<SupportType>,
    /// What each rule of the step did; empty unless the step is a Supports step.
    pub rules: Vec<RuleResult>,
    /// How each hand edit of the step fared; empty unless the step is an Edit supports step.
    pub edits: Vec<EditResult>,
    /// Every tip, when they are asked for.
    pub tips: Option<Vec<TipInfo>>,
}

/// One tip and the support that carries it.
#[derive(Debug, Clone, PartialEq)]
pub struct TipInfo {
    /// The spot that names the support, in imported coordinates.
    pub spot: Spot,
    /// Where the tip is, world millimetres.
    pub at: DVec3,
    /// The name of the support type of its head.
    pub type_name: String,
    /// The way the support goes down.
    pub shape: Shape,
    /// The rule or the hand edit that made it.
    pub maker: Maker,
    /// Where its trunk rests, world millimetres.
    pub foot: DVec3,
    /// Whether it stands on the model.
    pub on_model: bool,
}

impl Engine {
    /// Starts to find the spot a ray in world millimetres meets first on the parts of `model`.
    /// The task gives `None` when a mesh cannot be read.
    pub(crate) fn find_spot(
        &self,
        model: ObjectId,
        from: DVec3,
        direction: DVec3,
    ) -> Result<Task<Option<Option<Spot>>>, String> {
        let shown = self
            .shown_model(model)
            .map_err(|why| self.session().registry().text(&why))?;
        Ok(self
            .pool()
            .submit(Queue::LivePreview, "engine.find_spot", move |task| {
                let bodies = shown.load()?;
                let hit = shown.hit(&bodies, from, direction, task).ok()?;
                Some(hit.map(|(_, spot)| spot))
            }))
    }

    /// Starts to read the supports of `model` after `step`, or after its last step. The task
    /// gives `None` when the support mesh cannot be read.
    pub(crate) fn read_supports(
        &self,
        model: ObjectId,
        step: Option<ObjectId>,
        with_tips: bool,
    ) -> Result<Task<Option<SupportsInfo>>, String> {
        let text = |why| self.session().registry().text(&why);
        let none = || format!("The model {model} has no supports.");
        let supports = self.evaluator().supports(model, step).map_err(text)?;
        let supports = supports.ok_or_else(none)?;
        let parts = self.evaluator().parts(model, step).map_err(text)?;
        let meshes = std::sync::Arc::clone(&self.meshes);
        Ok(self
            .pool()
            .submit(Queue::Background, "engine.read_supports", move |_| {
                let mut mm3 = 0.0;
                for (source, placement, role) in &parts {
                    if *role == BodyRole::Support {
                        let mesh = mesh_of(source, &meshes).ok()?;
                        mm3 += volume_mm3(&mesh, placement);
                    }
                }
                Some(info(&supports, mm3, with_tips))
            }))
    }
}

/// The volume `mesh` encloses where `placement` puts it, by the divergence theorem: the signed
/// volumes of the tetrahedra from the origin to each face.
fn volume_mm3(mesh: &Mesh, placement: &DAffine3) -> f64 {
    let signed: f64 = (0..mesh.faces.len())
        .map(|face| {
            let [a, b, c] = mesh.corners(face).map(|corner| corner.as_dvec3());
            a.dot(b.cross(c)) / 6.0
        })
        .sum();
    signed * placement.matrix3.determinant()
}

/// What `supports` holds, its mesh enclosing `mm3`.
fn info(supports: &Supports, mm3: f64, with_tips: bool) -> SupportsInfo {
    let set = &supports.set;
    let world = |at: glam::Vec3| supports.placement.transform_point3(at.as_dvec3());
    let tips = with_tips.then(|| {
        let mut tips: Vec<(usize, TipInfo)> = set
            .trees
            .iter()
            .flat_map(|tree| {
                let landing = tree.landing();
                let shape = set.groups[usize::from(tree.group())].shape;
                tree.nodes()
                    .iter()
                    .enumerate()
                    .filter_map(move |(node, joint)| {
                        let index = joint.point?;
                        let tip = set.tips[index];
                        let head = &set.groups[usize::from(tree.head_group(node))];
                        let info = TipInfo {
                            spot: tip.spot,
                            at: world(joint.position),
                            type_name: head.size.name.clone(),
                            shape,
                            maker: tip.maker,
                            foot: world(landing.base),
                            on_model: landing.on_model,
                        };
                        Some((index, info))
                    })
            })
            .collect();
        tips.sort_by_key(|&(index, _)| index);
        tips.into_iter().map(|(_, tip)| tip).collect()
    });
    SupportsInfo {
        supports: set.tips.len(),
        trees: set.trees.len(),
        millilitres: mm3 / 1000.0,
        types: set.types.clone(),
        rules: set.rules.clone(),
        edits: set.edits.clone(),
        tips,
    }
}
