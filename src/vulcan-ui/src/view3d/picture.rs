// SPDX-License-Identifier: AGPL-3.0-only
//! The drawn picture: the renderer, the mesh blocks built on the Render queue, and the texture
//! egui shows.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Weak};

use eframe::egui;
use eframe::egui_wgpu::{RenderState, wgpu};
use glam::{DAffine3, DVec3};
use vulcan_geom::Mesh;
use vulcan_graph::ObjectId;
use vulcan_render::screen::ScreenRect;
use vulcan_render::{
    Camera, Colours, CutPlane, GizmoDrawing, ItemKind, LayerColours, Light, Look,
    MESH_MEMORY_BYTES, MeshBlock, Palette, PickHit, Scene, SceneItem, UNPICKED, ViewRenderer,
    WireBlock, block_count, build_block, build_wire,
};
use vulcan_task::{Pool, Queue, Task, TaskEnd};

use super::scene::{Model, Parts};

#[cfg(test)]
mod tests;

/// How far the colour of the model under the pointer goes toward white, from 0 to 1.
const HOVER_LIFT: f32 = 0.35;

/// A small mesh drawn over the models: a highlight or a ghost.
pub(super) struct Extra {
    pub(super) mesh: Arc<Mesh>,
    pub(super) placement: DAffine3,
    pub(super) colour: [f32; 3],
    pub(super) kind: ItemKind,
}

/// What a pick saw at a pixel.
pub(super) struct Hit {
    /// The model, none on the sliced layers; whether the pixel shows its supports, and the point
    /// seen.
    pub(super) model: Option<ObjectId>,
    pub(super) support: bool,
    pub(super) point: DVec3,
}

/// What is drawn around the models.
pub(super) struct Surroundings<'a> {
    /// The number of the open project.
    pub(super) project: u64,
    pub(super) camera: &'a Camera,
    /// The size of the picture, in pixels.
    pub(super) size: [u32; 2],
    /// The plate's width, depth and height, in millimetres.
    pub(super) plate: DVec3,
    pub(super) handles: &'a GizmoDrawing,
    /// Where the models are cut open, if they are.
    pub(super) cut: Option<CutPlane>,
    /// The one model the cut opens; `None` opens every model.
    pub(super) cut_only: Option<ObjectId>,
    /// What is drawn over the models.
    pub(super) extras: &'a [Extra],
    /// What is drawn in place of the models, once its meshes are on the graphics card; empty
    /// where the models show.
    pub(super) body: &'a [Extra],
    pub(super) look: Look,
    pub(super) light: Light,
    pub(super) colours: Colours,
    /// The width of the lines of a wireframe, in pixels of the picture.
    pub(super) wire_px: f32,
    /// The colours of everything but the objects.
    pub(super) palette: Palette,
    /// The colour of a model that has none of its own.
    pub(super) model_colour: [f32; 3],
    /// The colour of the supports.
    pub(super) support_colour: [f32; 3],
}

/// The colours of the last drawn picture.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(super) struct Worn {
    pub(super) palette: Palette,
    /// The colour of each model that is drawn, without its supports.
    pub(super) models: Vec<(ObjectId, [f32; 3])>,
    /// Each part of a template that is drawn: its model, how it is drawn and its mesh.
    pub(super) templates: Vec<(ObjectId, ItemKind, Arc<Mesh>)>,
    /// The table of colours by layer the models are painted with.
    pub(super) layers: Option<Arc<LayerColours>>,
}

/// What a worker builds of one block of a mesh.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Part {
    /// The block itself.
    Block,
    /// The corners its edges are drawn from.
    Wire,
}

/// A `Part` as built.
enum Built {
    Block(MeshBlock),
    Wire(WireBlock),
}

/// One thing to build: the mesh's address, the block number and what of it.
type Key = (usize, usize, Part);

/// The renderer of one view and what it draws.
pub(super) struct Picture {
    state: RenderState,
    renderer: ViewRenderer,
    /// What is being built.
    building: HashMap<Key, (Arc<Mesh>, Task<Built>)>,
    /// What failed to build. It is not built again while its mesh lives.
    failed: HashMap<Key, Weak<Mesh>>,
    /// The number of the project that `ready` belongs to.
    project: u64,
    /// The newest parts of each model whose blocks are all on the graphics card or failed, and
    /// how many of them are not supports.
    ready: BTreeMap<ObjectId, (Parts, usize)>,
    /// The model of each object number of the last drawn picture.
    numbers: Vec<ObjectId>,
    /// The table of colours by layer last drawn with, so that an equal one is not sent anew.
    layers: Option<Arc<LayerColours>>,
    /// The models the last picture drew see-through.
    #[cfg(test)]
    pub(super) faint: Vec<ObjectId>,
    /// The colours of the last picture.
    #[cfg(test)]
    pub(super) worn: Worn,
    /// The texture egui shows and its size in pixels.
    texture: Option<(egui::TextureId, [u32; 2])>,
}

impl Picture {
    pub(super) fn new(state: &RenderState) -> Picture {
        Picture {
            renderer: ViewRenderer::new(&state.device, &state.queue, MESH_MEMORY_BYTES),
            state: state.clone(),
            building: HashMap::new(),
            failed: HashMap::new(),
            project: 0,
            ready: BTreeMap::new(),
            numbers: Vec::new(),
            layers: None,
            #[cfg(test)]
            faint: Vec::new(),
            #[cfg(test)]
            worn: Worn {
                palette: Palette::PRINT,
                models: Vec::new(),
                templates: Vec::new(),
                layers: None,
            },
            texture: None,
        }
    }

    /// Draws `models` and returns the texture, and whether a model still shows an older picture.
    pub(super) fn draw(
        &mut self,
        pool: &Pool,
        models: &[Model],
        hovered: Option<ObjectId>,
        scene: &Surroundings<'_>,
    ) -> (egui::TextureId, bool) {
        let size = scene.size;
        // Another project numbers its objects anew.
        if self.project != scene.project {
            self.project = scene.project;
            self.ready.clear();
        }
        for (key, (mesh, task)) in &mut self.building {
            match task.try_take() {
                Some(TaskEnd::Done(Built::Block(block))) => {
                    self.renderer.add_block(mesh, key.1, block);
                }
                Some(TaskEnd::Done(Built::Wire(wire))) => {
                    self.renderer.add_wire(mesh, key.1, wire);
                }
                Some(TaskEnd::Panicked(error)) => {
                    tracing::error!(%error, "building a mesh block failed");
                    self.failed.insert(*key, Arc::downgrade(mesh));
                }
                Some(TaskEnd::Cancelled) | None => {}
            }
        }
        let extras: Vec<SceneItem> = scene.extras.iter().map(extra_item).collect();
        let body: Vec<SceneItem> = scene.body.iter().map(extra_item).collect();
        // A mesh of one block is built here, so that a ghost that changes with the pointer does
        // not go out of the picture while a worker builds it.
        for (mesh, index) in self.renderer.missing_blocks(&extras) {
            if block_count(&mesh) == 1 {
                self.renderer
                    .add_block(&mesh, index, build_block(&mesh, index));
            }
        }
        let wanted: Vec<SceneItem> = models
            .iter()
            .flat_map(|model| items(&model.look, 0).chain(items(&model.templates, UNPICKED)))
            .chain(extras.iter().cloned())
            .chain(body.iter().cloned())
            .collect();
        let blocks = self.renderer.missing_blocks(&wanted);
        let wires = if scene.look == Look::Wire {
            self.renderer.missing_wires(&wanted)
        } else {
            Vec::new()
        };
        let as_part = |part| move |(mesh, index)| (mesh, index, part);
        let mut missing: Vec<(Arc<Mesh>, usize, Part)> = blocks
            .into_iter()
            .map(as_part(Part::Block))
            .chain(wires.into_iter().map(as_part(Part::Wire)))
            .collect();
        self.failed.retain(|_, mesh| mesh.strong_count() > 0);
        missing.retain(|(mesh, index, part)| {
            !self
                .failed
                .contains_key(&(Arc::as_ptr(mesh).addr(), *index, *part))
        });
        let keys: HashSet<Key> = missing
            .iter()
            .map(|(mesh, index, part)| (Arc::as_ptr(mesh).addr(), *index, *part))
            .collect();
        self.building.retain(|key, _| keys.contains(key));
        for (mesh, index, part) in missing {
            let key = (Arc::as_ptr(&mesh).addr(), index, part);
            self.building.entry(key).or_insert_with(|| {
                let held = Arc::clone(&mesh);
                let name = match part {
                    Part::Block => "view.block",
                    Part::Wire => "view.wire",
                };
                let task = pool.submit(Queue::Render, name, move |_| match part {
                    Part::Block => Built::Block(build_block(&held, index)),
                    Part::Wire => Built::Wire(build_wire(&held, index)),
                });
                (mesh, task)
            });
        }

        // Edges still being built leave their blocks solid, so no model waits for them.
        let mut behind = keys.iter().any(|(.., part)| *part == Part::Wire);
        self.ready
            .retain(|id, _| models.iter().any(|model| model.id == *id));
        for model in models {
            let complete = model.look.iter().all(|(mesh, _)| {
                let address = Arc::as_ptr(mesh).addr();
                !keys
                    .iter()
                    .any(|&(held, _, part)| held == address && part == Part::Block)
            });
            if complete {
                self.ready.insert(model.id, (model.look.clone(), model.own));
            } else {
                behind = true;
            }
            // A template that is still being built does not hold its model back.
            behind |= model.templates.iter().any(|(mesh, _)| {
                let address = Arc::as_ptr(mesh).addr();
                keys.iter().any(|&(held, ..)| held == address)
            });
        }

        self.numbers.clear();
        #[cfg(test)]
        self.faint.clear();
        #[cfg(test)]
        {
            self.worn.palette = scene.palette;
            self.worn.models.clear();
            self.worn.templates.clear();
        }
        // The models stay until all of what takes their place can be drawn.
        let coming = scene.body.iter().any(|extra| {
            let address = Arc::as_ptr(&extra.mesh).addr();
            keys.iter()
                .any(|&(held, _, part)| held == address && part == Part::Block)
        });
        behind |= coming;
        let replaced = !body.is_empty() && !coming;
        let mut drawn = if replaced { body } else { Vec::new() };
        for model in models.iter().filter(|_| !replaced) {
            let Some((parts, own)) = self.ready.get(&model.id) else {
                continue;
            };
            // A model has two numbers, the second for its supports, so that a pick tells them
            // apart.
            let number = 2 * self.numbers.len() as u32;
            self.numbers.push(model.id);
            let lift = if hovered == Some(model.id) {
                HOVER_LIFT
            } else {
                0.0
            };
            let lifted = |colour: [f32; 3]| colour.map(|part| part + (1.0 - part) * lift);
            let kind = if model.faint {
                #[cfg(test)]
                self.faint.push(model.id);
                ItemKind::Faint
            } else {
                ItemKind::Solid
            };
            let colour = lifted(model.colour.unwrap_or(scene.model_colour));
            #[cfg(test)]
            self.worn.models.push((model.id, colour));
            drawn.extend(items(&parts[..*own], number).map(|item| SceneItem {
                kind,
                colour,
                selected: model.selected,
                dimmed: !model.current,
                ..item
            }));
            drawn.extend(items(&parts[*own..], number + 1).map(|item| SceneItem {
                kind,
                colour: lifted(scene.support_colour),
                dimmed: !model.current,
                support: true,
                ..item
            }));
            #[cfg(test)]
            self.worn.templates.extend(
                model
                    .templates
                    .iter()
                    .map(|(mesh, _)| (model.id, ItemKind::Faint, Arc::clone(mesh))),
            );
            drawn.extend(items(&model.templates, UNPICKED).map(|item| SceneItem {
                kind: ItemKind::Faint,
                colour: model.colour.unwrap_or(scene.model_colour),
                ..item
            }));
        }
        drawn.extend(extras);
        let colours = match &scene.colours {
            Colours::Layers(wanted) => {
                let same = self.layers.as_ref().filter(|held| **held == *wanted);
                let table = Arc::clone(same.unwrap_or(wanted));
                self.layers = Some(Arc::clone(&table));
                #[cfg(test)]
                {
                    self.worn.layers = Some(Arc::clone(&table));
                }
                Colours::Layers(table)
            }
            other => other.clone(),
        };
        let only = scene.cut_only;
        let number = only.and_then(|model| self.numbers.iter().position(|&id| id == model));
        let cut = scene.cut.map(|cut| CutPlane {
            of: number.map(|at| 2 * at as u32),
            ..cut
        });
        let view = self.renderer.draw(
            scene.camera,
            size,
            &Scene {
                items: &drawn,
                plate: scene.plate,
                handles: scene.handles,
                cut,
                mark_outside: true,
                look: scene.look,
                light: scene.light,
                colours,
                wire_px: scene.wire_px,
                palette: scene.palette,
            },
        );
        let mut egui = self.state.renderer.write();
        let device = &self.state.device;
        let texture = match self.texture {
            Some((id, held)) => {
                if held != size {
                    egui.update_egui_texture_from_wgpu_texture(
                        device,
                        view,
                        wgpu::FilterMode::Linear,
                        id,
                    );
                }
                id
            }
            None => egui.register_native_texture(device, view, wgpu::FilterMode::Linear),
        };
        self.texture = Some((texture, size));
        // A mesh that went for lack of memory is asked for again once it is drawn in view.
        behind |= self
            .renderer
            .missing_blocks(&drawn)
            .iter()
            .any(|(mesh, index)| {
                !self
                    .failed
                    .contains_key(&(Arc::as_ptr(mesh).addr(), *index, Part::Block))
            });
        (texture, behind)
    }

    pub(super) fn request_pick(&mut self, pixels: ScreenRect) {
        self.renderer.request_pick(pixels);
    }

    /// What the last pick saw, nearest first.
    pub(super) fn take_pick(&mut self) -> Option<Vec<Hit>> {
        let hits = self.renderer.take_pick()?;
        let hit = |hit: PickHit| {
            let model = self.numbers.get(hit.object as usize / 2).copied();
            Hit {
                model,
                support: model.is_some() && hit.object % 2 == 1,
                point: hit.point,
            }
        };
        Some(hits.into_iter().map(hit).collect())
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        if let Some((id, _)) = self.texture {
            self.state.renderer.write().free_texture(&id);
        }
    }
}

fn extra_item(extra: &Extra) -> SceneItem {
    SceneItem {
        object: 0,
        mesh: Arc::downgrade(&extra.mesh),
        placement: extra.placement,
        colour: extra.colour,
        selected: false,
        dimmed: false,
        kind: extra.kind,
        support: false,
    }
}

fn items(parts: &[(Arc<Mesh>, DAffine3)], object: u32) -> impl Iterator<Item = SceneItem> {
    parts.iter().map(move |(mesh, placement)| SceneItem {
        object,
        mesh: Arc::downgrade(mesh),
        placement: *placement,
        colour: [0.0; 3],
        selected: false,
        dimmed: false,
        kind: ItemKind::Solid,
        support: false,
    })
}
