// SPDX-License-Identifier: AGPL-3.0-only
//! Reading the supports of a model, and the spot a ray meets on it, for a caller outside the
//! window. Both are worked out on a worker.

use glam::{DAffine3, DVec3};
use vulcan_geom::Spot;
use vulcan_graph::{BodyRole, ObjectId, Supports};
use vulcan_ops::supports::volume_mm3;
use vulcan_support::{EditResult, Maker, RuleResult, Shape, SupportSet, SupportType};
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
    /// How many fins there are.
    pub fins: usize,
    /// Every fin, when the tips are asked for.
    pub fin_list: Option<Vec<FinInfo>>,
}

/// One fin.
#[derive(Debug, Clone, PartialEq)]
pub struct FinInfo {
    /// The spots that name the fin, in imported coordinates.
    pub ends: [Spot; 2],
    /// Where those ends are, world millimetres.
    pub at: [DVec3; 2],
    /// The name of its support type.
    pub type_name: String,
    /// The rule or the hand edit that made it.
    pub maker: Maker,
    /// How many tines it has; 0 where its edge joins the model.
    pub tines: usize,
    /// How much of its line has no wall, millimetres.
    pub missing_mm: f32,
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
                let hit = shown.hit(&bodies, from, direction, None, task).ok()?;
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
        // Takes imported coordinates to the world, without the lift of the supports.
        let frame = self.evaluator().bodies(model, step).map_err(text)?.frame;
        let meshes = std::sync::Arc::clone(&self.meshes);
        Ok(self
            .pool()
            .submit(Queue::Background, "engine.read_supports", move |_| {
                let mut mm3 = 0.0;
                for part in &parts {
                    if part.role == BodyRole::Support {
                        let mesh = mesh_of(&part.mesh, &meshes).ok()?;
                        mm3 += volume_mm3(&mesh, &part.placement);
                    }
                }
                Some(info(&supports, &frame, mm3, with_tips))
            }))
    }
}

/// The fins of `set`; `to_world` takes imported coordinates to the world.
fn fin_list(set: &SupportSet, to_world: &DAffine3) -> Vec<FinInfo> {
    set.fins
        .iter()
        .map(|fin| FinInfo {
            ends: fin.ends,
            at: fin.ends.map(|end| to_world.transform_point3(end.at)),
            type_name: set.groups[usize::from(fin.group)].size.name.clone(),
            maker: fin.maker,
            tines: fin.pieces.iter().map(|piece| piece.tines.len()).sum(),
            missing_mm: fin.missing_mm,
        })
        .collect()
}

/// What `supports` holds, its mesh enclosing `mm3`. `frame` takes imported coordinates to the
/// world but for the lift of the supports.
fn info(supports: &Supports, frame: &DAffine3, mm3: f64, with_tips: bool) -> SupportsInfo {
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
    let lift = DVec3::Z * f64::from(set.base.lift_mm);
    let to_world = DAffine3::from_translation(lift) * *frame;
    SupportsInfo {
        fins: set.fins.len(),
        fin_list: with_tips.then(|| fin_list(set, &to_world)),
        supports: set.tips.len(),
        trees: set.trees.len(),
        millilitres: mm3 / 1000.0,
        types: set.types.clone(),
        rules: set.rules.clone(),
        edits: set.edits.clone(),
        tips,
    }
}
